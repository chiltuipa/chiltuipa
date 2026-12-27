//! Finding speakers: the SSDP search Sonos answers, and the reading of an answer. A reply is only trusted as far as the address it came
//! from: a device names itself, so the location it gives must be on the address that sent the reply, and anything else is dropped.
use crate::{text::identifier, Error, Result};
use std::{collections::HashMap, net::{IpAddr, SocketAddr, UdpSocket}, sync::atomic::{AtomicBool, Ordering}, time::{Duration, Instant}};

/// The device type every Sonos speaker answers to.
pub const TARGET: &str = "urn:schemas-upnp-org:device:ZonePlayer:1";
/// The SSDP group and port.
pub const MULTICAST: SocketAddr = SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::new(239, 255, 255, 250)), 1900);
/// A reply longer than this is not one a speaker sends (they are about 400 bytes) and is dropped.
pub const MAX_DATAGRAM: usize = 2048;
/// The most speakers one search reports.
pub const MAX_SPEAKERS: usize = 128;

/// What a speaker says about itself in a reply or an announcement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Announcement {
    /// The identity, `RINCON_` and the hardware address, without `uuid:`.
    pub uuid: String,
    /// Where the speaker answers: always the address the reply came from.
    pub address: SocketAddr,
    /// The path of its device description on that address.
    pub path: String,
    /// The household it belongs to, when it says.
    pub household: Option<String>,
}
impl Announcement {
    pub fn location(&self) -> String {
        match self.address { SocketAddr::V4(a) => format!("http://{a}{}", self.path), SocketAddr::V6(a) => format!("http://[{}]:{}{}", a.ip(), a.port(), self.path) }
    }
}

/// The datagram that asks every speaker to answer. `mx` is the longest a speaker may wait before answering, in seconds.
pub fn search_request(mx: u8) -> String {
    format!("M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: {}\r\nST: {TARGET}\r\n\r\n", mx.clamp(1, 5))
}

/// A path as a speaker gives it: absolute, printable ASCII, short, no query or fragment games.
pub fn path_ok(path: &str) -> bool { path.len() <= 256 && path.starts_with('/') && !path.starts_with("//") && path.bytes().all(|b| (0x21..0x7f).contains(&b) && b != b'#') }

/// A location `http://<ip>:<port>/<path>` as `(address, path)`. A name instead of an address, another scheme, user information and a
/// port of 0 are all refused.
pub fn parse_location(location: &str) -> Option<(SocketAddr, String)> {
    let rest = location.strip_prefix("http://")?;
    let (authority, path) = {
        let i = rest.find('/')?;
        (&rest[..i], &rest[i..])
    };
    let address: SocketAddr = authority.parse().ok().or_else(|| authority.parse::<IpAddr>().ok().map(|ip| SocketAddr::new(ip, 80)))?;
    (address.port() != 0 && path_ok(path)).then(|| (address, path.to_string()))
}

/// One datagram as an announcement, if it is a Sonos speaker at `peer` saying where it is. Replies to a search and `ssdp:alive`
/// notifications are accepted; everything else (byebye, other devices, another address in the location) is not.
pub fn parse_reply(datagram: &[u8], peer: IpAddr) -> Option<Announcement> {
    if datagram.len() > MAX_DATAGRAM || peer.is_multicast() || peer.is_unspecified() { return None; }
    let text = std::str::from_utf8(datagram).ok()?;
    let mut lines = text.split("\r\n");
    let first = lines.next()?;
    let notify = match first { "HTTP/1.1 200 OK" => false, "NOTIFY * HTTP/1.1" => true, _ => return None };
    let (mut kind, mut usn, mut location, mut household, mut alive) = (None, None, None, None, !notify);
    for line in lines {
        let Some((name, value)) = line.split_once(':') else { continue };
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "st" | "nt" => kind = Some(value),
            "usn" => usn = Some(value),
            "location" => location = Some(value),
            "x-rincon-household" => household = identifier(value),
            "nts" => alive = value.eq_ignore_ascii_case("ssdp:alive"),
            _ => {}
        }
    }
    if !alive || !kind?.eq_ignore_ascii_case(TARGET) { return None; }
    let uuid = identifier(usn?.strip_prefix("uuid:")?.split("::").next()?)?;
    let (address, path) = parse_location(location?)?;
    (address.ip() == peer).then(|| Announcement { uuid: uuid.to_string(), address, path, household: household.map(str::to_string) })
}

/// A search: where to send it, how long to listen and how many speakers are enough.
#[derive(Clone, Debug)]
pub struct Search { pub send_to: SocketAddr, pub window: Duration, pub limit: usize }
impl Search {
    /// The search a player runs on the home network. Tests never use this one: they search a socket on the loopback address.
    pub fn multicast(window: Duration) -> Self { Self { send_to: MULTICAST, window, limit: MAX_SPEAKERS } }
    pub fn at(send_to: SocketAddr, window: Duration) -> Self { Self { send_to, window, limit: MAX_SPEAKERS } }
}

/// Sends the search and collects the announcements that arrive within the window, one per speaker (the last one wins when a speaker
/// moves), until `running` clears or the limit is reached. The socket is closed when the call returns.
pub fn search(search: &Search, running: &AtomicBool) -> Result<Vec<Announcement>> {
    let bind: SocketAddr = if search.send_to.is_ipv4() { ([0, 0, 0, 0], 0).into() } else { ([0u16; 8], 0).into() };
    let socket = UdpSocket::bind(bind).map_err(|_| Error::Network)?;
    socket.set_read_timeout(Some(Duration::from_millis(100))).map_err(|_| Error::Network)?;
    let request = search_request(2);
    // Twice, as UDP drops datagrams.
    for _ in 0..2 { socket.send_to(request.as_bytes(), search.send_to).map_err(|_| Error::Network)?; }
    let until = Instant::now() + search.window;
    let mut found: HashMap<String, Announcement> = HashMap::new();
    let mut order = Vec::new();
    let mut buf = [0u8; MAX_DATAGRAM + 1];
    while running.load(Ordering::Acquire) && Instant::now() < until && order.len() < search.limit.min(MAX_SPEAKERS) {
        let Ok((n, peer)) = socket.recv_from(&mut buf) else { continue };
        if let Some(a) = parse_reply(&buf[..n], peer.ip()) {
            if found.insert(a.uuid.clone(), a.clone()).is_none() { order.push(a.uuid); }
        }
    }
    Ok(order.into_iter().filter_map(|u| found.remove(&u)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    const PEER: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 20));
    fn reply(extra: &str) -> String {
        format!("HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age = 1800\r\nEXT:\r\nLOCATION: http://192.168.1.20:1400/xml/device_description.xml\r\nSERVER: Linux UPnP/1.0 Sonos/70.3-88200 (ZPS9)\r\nST: {TARGET}\r\nUSN: uuid:RINCON_000E58A1B2C301400::{TARGET}\r\nX-RINCON-HOUSEHOLD: Sonos_abc123\r\n{extra}\r\n")
    }
    #[test]
    fn a_reply_is_read() {
        let a = parse_reply(reply("").as_bytes(), PEER).unwrap();
        assert_eq!(a.uuid, "RINCON_000E58A1B2C301400");
        assert_eq!(a.address, "192.168.1.20:1400".parse().unwrap());
        assert_eq!(a.household.as_deref(), Some("Sonos_abc123"));
        assert_eq!(a.location(), "http://192.168.1.20:1400/xml/device_description.xml");
    }
    #[test]
    fn the_location_must_be_the_sender() {
        assert!(parse_reply(reply("").as_bytes(), "192.168.1.21".parse().unwrap()).is_none());
        let elsewhere = reply("").replace("192.168.1.20:1400", "10.0.0.1:1400");
        assert!(parse_reply(elsewhere.as_bytes(), PEER).is_none());
        let named = reply("").replace("192.168.1.20:1400", "evil.example:1400");
        assert!(parse_reply(named.as_bytes(), PEER).is_none());
        let user = reply("").replace("http://192", "http://a@192");
        assert!(parse_reply(user.as_bytes(), PEER).is_none());
    }
    #[test]
    fn other_things_are_not_speakers() {
        assert!(parse_reply(reply("").replace("ZonePlayer", "MediaRenderer").as_bytes(), PEER).is_none());
        let bye = reply("").replace("HTTP/1.1 200 OK", "NOTIFY * HTTP/1.1").replace("ST:", "NT:");
        assert!(parse_reply(bye.replace("EXT:", "NTS: ssdp:byebye").as_bytes(), PEER).is_none());
        assert!(parse_reply(bye.replace("EXT:", "NTS: ssdp:alive").as_bytes(), PEER).is_some());
        assert!(parse_reply(&[0xff; 100], PEER).is_none());
        assert!(parse_reply(&vec![b'a'; MAX_DATAGRAM + 1], PEER).is_none());
        assert!(parse_reply(reply("").as_bytes(), "224.0.0.1".parse().unwrap()).is_none());
    }
    #[test]
    fn locations() {
        assert!(parse_location("http://[fe80::1]:1400/a").is_some());
        assert!(parse_location("http://1.2.3.4/a").is_some_and(|(a, _)| a.port() == 80));
        for bad in ["https://1.2.3.4:1400/a", "http://1.2.3.4:0/a", "http://1.2.3.4:1400", "http://1.2.3.4:1400//x", "http://1.2.3.4:1400/a b", "ftp://1.2.3.4/a", "http://1.2.3.4:1400/a#x", ""] {
            assert!(parse_location(bad).is_none(), "{bad}");
        }
    }
    #[test]
    fn request_has_the_target() {
        let r = search_request(9);
        assert!(r.contains("MX: 5\r\n") && r.contains(TARGET) && r.ends_with("\r\n\r\n"));
    }
}
