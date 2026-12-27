//! Which sign says where music comes from (#244), for every page and every terminal. The choice is made in
//! ONE place, [`Signs::of`]: the source's own picture where the terminal draws pictures, and under it, for a
//! terminal that does not or a picture that is broken, an emoji for what everybody knows (library, radio,
//! podcasts) or a badge: a letter
//! on the service's colour (two where a letter is taken). A picture of one colour is drawn in the same colour,
//! so a service looks alike everywhere. A symbol font would be one more case there.
//!
//! Invariants: a sign is exactly two cells; a source keeps its sign as long as the program runs, on every
//! page; no two sources have the same text, so none is told by its colour alone; the letters of a badge have
//! at least the asked contrast to its colour.

use crate::ui::theme::{contrast, luminance};
use std::collections::HashMap;
use unicode_width::UnicodeWidthStr;

type Rgb = [u8; 3];

/// Where something comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The listener's own files.
    Library,
    /// A service, a server, a station list: its name, the id of its plugin or
    /// provider, and the address of its picture or nothing.
    Named { name: String, id: String, icon: String },
}

/// What the terminal can show.
#[derive(Clone, Copy, Debug)]
pub struct Can {
    pub emoji: bool,
    /// Only the 6x6x6 colours of a 256-colour terminal.
    pub cube: bool,
    /// The least contrast of a badge's letters.
    pub contrast: f64,
    /// About what the page's background is.
    pub back: Rgb,
}

/// What is drawn: `text` is two cells wide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sign {
    pub text: String,
    /// The letters' colour and the badge's; none for an emoji.
    pub badge: Option<(Rgb, Rgb)>,
    /// The picture that goes over the text where the terminal draws pictures, or nothing.
    pub picture: String,
    /// What a picture of one colour is drawn in; none for the library, which has the text's.
    pub colour: Option<Rgb>,
}

const LIBRARY: &str = "\u{1F3E0}";
const LIBRARY_PLAIN: &str = "L ";
const RADIO: &str = "\u{1F4FB}";
/// Headphones: the microphone U+1F399 is one cell wide in terminals, this is two.
const PODCASTS: &str = "\u{1F3A7}";

/// Colours for a source nobody listed here; the name decides which.
const TONES: [Rgb; 8] = [[0, 95, 175], [135, 0, 95], [0, 95, 95], [175, 0, 0], [95, 0, 175], [135, 95, 0], [0, 95, 0], [95, 95, 95]];

/// The services people know by a colour: how a plugin names itself (a word of its name or its id), the name
/// its letter is taken from, and the colour.
const SERVICES: [(&str, &str, Rgb); 16] = [
    ("spotify", "Spotify", [30, 215, 96]),
    ("qobuz", "Qobuz", [46, 134, 255]),
    ("qbz", "Qobuz", [46, 134, 255]),
    // White on dark and black on light.
    ("tidal", "Tidal", [255, 255, 255]),
    ("navidrome", "Navidrome", [0, 160, 200]),
    ("subsonic", "Subsonic", [240, 180, 0]),
    ("opensubsonic", "Subsonic", [240, 180, 0]),
    ("jellyfin", "Jellyfin", [170, 92, 195]),
    ("plex", "Plex", [229, 160, 13]),
    ("emby", "Emby", [82, 181, 75]),
    ("deezer", "Deezer", [162, 56, 255]),
    ("soundcloud", "SoundCloud", [255, 85, 0]),
    ("youtube", "YouTube", [255, 0, 0]),
    ("ytmusic", "YouTube", [255, 0, 0]),
    ("bandcamp", "Bandcamp", [29, 160, 195]),
    ("applemusic", "Apple Music", [250, 36, 60]),
];

/// The service behind a plugin or server, by a word of its name or its id: people call it "Qobuz", "qbz" or
/// "com.example.myqobuz".
pub fn service(name: &str, id: &str) -> Option<(&'static str, Rgb)> {
    [name, id].into_iter().find_map(|said| {
        let said = said.to_lowercase();
        said.split(|c: char| !c.is_alphanumeric()).find_map(|word| {
            SERVICES.iter().find(|(key, ..)| word == *key || (key.len() > 4 && (word.starts_with(key) || word.ends_with(key)))).map(|(_, name, colour)| (*name, *colour))
        })
    })
}

/// An icon that is a word ("navidrome") and not an address: Chilpa makes the icon of a server from its product.
fn icon_word(icon: &str) -> Option<&str> {
    (!icon.is_empty() && icon.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then_some(icon)
}

/// The service of a source: what its icon word says (the product of a server) before what its name or id say,
/// so a Navidrome server is not just "subsonic".
pub fn service_of(name: &str, id: &str, icon: &str) -> Option<(&'static str, Rgb)> {
    icon_word(icon).and_then(|word| service(word, "")).filter(|(called, _)| *called != "Subsonic").or_else(|| service(name, id))
}

/// A server as the sign needs it.
#[derive(Clone, Debug)]
pub struct Srv { pub enabled: bool, pub id: i64, pub provider: String, pub name: String, pub icon: String, pub product: String, pub address: String }

/// A name that is an address: a host ("nas.example"), a host and port, an IP number or a URL. A name the listener
/// gave has blanks in it or no dot.
pub fn looks_like_address(name: &str) -> bool {
    let name = name.trim();
    if name.is_empty() || name.chars().any(char::is_whitespace) { return false; }
    let host = name.split("://").last().unwrap_or(name);
    let host = host.split('/').next().unwrap_or(host);
    let (bare, port) = host.rsplit_once(':').map_or((host, ""), |(h, p)| (h, p));
    let port_ok = port.is_empty() || port.chars().all(|c| c.is_ascii_digit());
    let dotted = bare.contains('.') && bare.rsplit('.').next().is_some_and(|tld| !tld.is_empty() && tld.chars().all(|c| c.is_ascii_alphanumeric()));
    name.contains("//") || (port_ok && (dotted || (!port.is_empty() && !bare.is_empty())) )
}

/// What a server is called: the name its listener gave it; without one (empty, or only its address) its product
/// ("Navidrome"), else its kind of server. Never the address, which is for the settings alone.
fn called(s: &Srv) -> String {
    let host = |a: &str| a.split("//").last().unwrap_or(a).split('/').next().unwrap_or_default().to_lowercase();
    let address = !s.address.is_empty() && host(&s.address) == host(&s.name);
    if !s.name.trim().is_empty() && !address && !looks_like_address(&s.name) { return s.name.clone(); }
    if let Some((product, _)) = service(&s.product, "") { return product.to_string(); }
    if let Some(first) = s.product.split_whitespace().next().filter(|w| w.chars().all(char::is_alphanumeric)) { return first.to_string(); }
    let mut kind = s.provider.chars();
    kind.next().map(|c| c.to_uppercase().chain(kind).collect()).unwrap_or_default()
}

/// One server, one origin, whichever way it came in: a search row and an album page know it by its source key
/// ("subsonic:3") and a label, the player bar by the name it was given, a playlist by its provider alone.
/// All become its own name, its key and what its product is, so it has one sign everywhere; two servers
/// of one product keep two names and so two signs. What is no server is left as it is.
pub fn canonical(servers: &[Srv], from: Origin) -> Origin {
    let Origin::Named { name, id, icon } = &from else { return from };
    let by_provider = |word: &str| { let mut of = servers.iter().filter(|s| s.provider.eq_ignore_ascii_case(word)); of.next().filter(|_| of.next().is_none()) };
    let found = servers.iter().find(|s| *id == format!("{}:{}", s.provider, s.id))
        .or_else(|| servers.iter().find(|s| !name.is_empty() && s.name == *name))
        .or_else(|| by_provider(id))
        .or_else(|| by_provider(name));
    let Some(s) = found else {
        // No server of the list: an address is still no name; the product its icon says is.
        return match service_of("", id, icon).filter(|_| looks_like_address(name)) {
            Some((product, _)) => Origin::Named { name: product.to_string(), id: id.clone(), icon: icon.clone() },
            None => from,
        };
    };
    let icon = service(&s.product, "").filter(|(called, _)| *called != "Subsonic").map(|(called, _)| called.to_lowercase())
        .or_else(|| icon_word(&s.icon).map(String::from)).unwrap_or_else(|| icon.clone());
    Origin::Named { name: shown_name(servers, s), id: format!("{}:{}", s.provider, s.id), icon }
}

/// The name a server is shown by; two servers that come out alike are numbered in the order of their ids.
fn shown_name(servers: &[Srv], s: &Srv) -> String {
    let own = called(s);
    let mut alike: Vec<i64> = servers.iter().filter(|o| called(o) == own).map(|o| o.id).collect();
    alike.sort_unstable();
    match alike.iter().position(|id| *id == s.id) { Some(n) if n > 0 => format!("{own} {}", n + 1), _ => own }
}

/// `colour` made darker or lighter until it stands out from `back` by `need`; a grey is black or white.
pub fn against(colour: Rgb, back: Rgb, need: f64) -> Rgb {
    let to: Rgb = if luminance(back) > 0.18 { [0, 0, 0] } else { [255, 255, 255] };
    let grey = colour.iter().max().unwrap_or(&0) - colour.iter().min().unwrap_or(&0) < 26;
    if grey { return to; }
    let mixed = |part: u32| -> Rgb { std::array::from_fn(|i| ((u32::from(colour[i]) * (100 - part) + u32::from(to[i]) * part) / 100) as u8) };
    (0..=100).step_by(5).map(mixed).find(|c| contrast(*c, back) >= need).unwrap_or(to)
}

#[derive(Default)]
pub struct Signs {
    /// The text each source was given: a plugin by its id, a server by the name the listener gave it.
    given: HashMap<String, String>,
    /// The colour of each picture, once it was looked at.
    tones: HashMap<String, Option<Rgb>>,
    /// The servers, read a moment ago.
    pub servers: Option<(std::time::Instant, Vec<Srv>)>,
}

impl Signs {
    /// The one place that chooses a sign.
    pub fn of(&mut self, from: &Origin, can: Can) -> Sign {
        let (name, id, icon) = match from {
            Origin::Library => {
                let picture = crate::source_icon::LIBRARY.to_string();
                let (text, badge) = if can.emoji { (LIBRARY, None) } else { (LIBRARY_PLAIN, Some(badge([95, 95, 95], can))) };
                return Sign { text: text.into(), badge, picture, colour: None };
            }
            Origin::Named { name, id, icon } => (name, id, icon),
        };
        let word = icon.as_str();
        let text = self.text(name, id, word, can.emoji);
        // A word is no picture.
        let icon = &if icon_word(icon).is_some() { String::new() } else { icon.clone() };
        // The service's colour, else that of its picture, else one the name decides.
        let colour = service_of(name, id, word).map(|(_, colour)| colour)
            .or_else(|| *self.tones.entry(icon.clone()).or_insert_with(|| crate::source_icon::tone(icon)))
            .unwrap_or_else(|| TONES[name.bytes().fold(7usize, |sum, b| sum.wrapping_mul(31).wrapping_add(b.into())) % TONES.len()]);
        let badge = (text != RADIO && text != PODCASTS).then(|| badge(against(colour, can.back, 1.5), can));
        // An emoji hangs low or is cut in some terminals; where pictures can be drawn, ours stands for it.
        let own = if !icon.is_empty() { None } else if text == RADIO { Some(crate::source_icon::RADIO) } else if text == PODCASTS { Some(crate::source_icon::PODCASTS) } else { None };
        Sign { text, badge, picture: own.map_or_else(|| icon.clone(), String::from), colour: own.is_none().then_some(colour) }
    }

    /// Names that are known beforehand (the installed sources), so that what they get does not hang on which
    /// of them a search happens to find first.
    pub fn know(&mut self, mut sources: Vec<(String, String)>, can: Can) {
        // The services everybody knows choose first.
        sources.sort_by_key(|(name, id)| (service(name, id).is_none(), name.clone()));
        for (name, id) in sources { self.text(&name, &id, "", can.emoji); }
    }

    fn text(&mut self, name: &str, id: &str, icon: &str, emoji: bool) -> String {
        let key = if id.contains('.') { id } else { name };
        if let Some(given) = self.given.get(key) { return given.clone(); }
        let free = |text: &String| text != LIBRARY_PLAIN && !self.given.values().any(|t| t == text);
        let lower = name.to_lowercase();
        let known = [("radio", RADIO), ("podcast", PODCASTS)].into_iter().filter(|(word, _)| emoji && lower.contains(word)).map(|(_, sign)| sign.to_string());
        // A Subsonic server of no known product is called by the name its listener gave it.
        let called = service_of(name, id, icon).map_or(name, |(called, _)| if called == "Subsonic" { name } else { called });
        let text = known.chain(monograms(called, emoji)).find(free).unwrap_or_else(|| "??".into());
        // Before the plugins are read a source is only an id: its letter waits for the name.
        if name != id || service_of(name, id, icon).is_some() { self.given.insert(key.to_string(), text.clone()); }
        text
    }
}

/// The two-cell texts a name may have, best first: its first letter, the first with each later one, the
/// first with a digit, any two digits. One letter is written in its wide form (U+FF21), which stands in the
/// middle of the two cells, where the terminal can be expected to have it. A Japanese character is wide itself.
fn monograms(name: &str, wide_letters: bool) -> impl Iterator<Item = String> {
    let letters: Vec<char> = name.chars().filter(|c| c.is_alphanumeric()).take(40).collect();
    let first = letters.first().map(|c| c.to_uppercase().collect::<String>()).filter(|c| c.width() <= 2 && c.width() > 0).unwrap_or_else(|| "?".into());
    let wide = first.width() == 2;
    let alone = if wide { Some(first.clone()) } else { None };
    let single = (!wide).then(|| match first.chars().next() {
        Some(c @ '0'..='Z') if wide_letters && c.is_ascii_alphanumeric() => char::from_u32(c as u32 + 0xFEE0).map(String::from).unwrap_or_default(),
        _ => format!("{first} "),
    });
    let pairs: Vec<String> = letters.iter().skip(1).flat_map(|c| c.to_lowercase()).map(|c| format!("{first}{c}")).collect();
    let numbered: Vec<String> = (1..10).map(|n| format!("{first}{n}")).collect();
    alone.into_iter().chain(single).chain(pairs).chain(numbered).chain((10..100).map(|n| n.to_string())).filter(|text| text.width() == 2)
}

/// The letters' colour and the badge's for a source of the colour `tone`: a bright one keeps its colour under
/// dark letters, any other is darkened until white letters stand out.
fn badge(tone: Rgb, can: Can) -> (Rgb, Rgb) {
    let shown = |c: Rgb| if can.cube { c.map(|v| [0, 95, 135, 175, 215, 255][usize::from(crate::ui::cube(v))]) } else { c };
    let bright = shown(tone);
    if luminance(bright) > 0.4 && contrast([0, 0, 0], bright) >= can.contrast { return ([0, 0, 0], bright); }
    let mut part = 100u32;
    loop {
        let back = shown(tone.map(|v| (u32::from(v) * part / 100) as u8));
        if contrast([255, 255, 255], back) >= can.contrast || part == 0 { return ([255, 255, 255], back); }
        part -= 5;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAN: Can = Can { emoji: true, cube: false, contrast: 4.5, back: [0, 0, 0] };

    fn named(name: &str) -> Origin { Origin::Named { name: name.into(), id: String::new(), icon: String::new() } }

    #[test]
    fn signs_are_two_cells_never_alike_and_stay() {
        for emoji in [true, false] {
            let can = Can { emoji, ..CAN };
            let mut signs = Signs::default();
            let mut names: Vec<String> = ["Qobuz", "Quiver", "Q", "Qo", "QBZ (Qobuz client)", "Spotify", "Spot", "Library", "L", "Internet Radio", "Radio Two", "Podcasts", "日本語ソース", "日本", "🎵", "...", "ßa", ""].iter().map(|s| s.to_string()).collect();
            names.extend((0..60).map(|n| format!("Alpha {n}")));
            let first: Vec<Sign> = names.iter().map(|n| signs.of(&named(n), can)).collect();
            let mut texts: Vec<String> = first.iter().map(|s| s.text.clone()).collect();
            texts.push(signs.of(&Origin::Library, can).text);
            assert!(texts.iter().all(|t| t.width() == 2), "{texts:?}");
            let distinct: std::collections::HashSet<_> = texts.iter().collect();
            assert_eq!(distinct.len(), texts.len(), "{texts:?}");
            for (name, sign) in names.iter().rev().zip(first.iter().rev()) { assert_eq!(signs.of(&named(name), can), *sign); }
        }
    }

    #[test]
    fn what_is_installed_decides_and_not_what_was_found_first() {
        let (mut a, mut b) = (Signs::default(), Signs::default());
        for signs in [&mut a, &mut b] { signs.know(vec![("Spot".into(), String::new()), ("Spotify".into(), String::new())], CAN); }
        assert_eq!(a.of(&named("Spotify"), CAN).text, "\u{FF33}", "the service everybody knows has the letter");
        assert_eq!(a.of(&named("Spotify"), CAN), { b.of(&named("Spot"), CAN); b.of(&named("Spotify"), CAN) });
    }

    #[test]
    fn letters_stand_out_on_every_colour() {
        for cube in [false, true] {
            for need in [4.5, 7.0] {
                for r in (0..=255).step_by(51) { for g in (0..=255).step_by(51) { for b in (0..=255).step_by(51) {
                    let (ink, back) = badge([r as u8, g as u8, b as u8], Can { emoji: true, cube, contrast: need, back: [0, 0, 0] });
                    assert!(contrast(ink, back) >= need, "{r} {g} {b}: {ink:?} on {back:?}");
                }}}
            }
        }
    }

    #[test]
    fn a_service_is_known_by_what_people_call_its_plugin() {
        for (name, id) in [("Qobuz", ""), ("QBZ (Qobuz client)", "io.example.qbz"), ("Hi-res", "com.example.myqobuz"), ("qbz", "")] {
            assert_eq!(service(name, id).map(|s| s.0), Some("Qobuz"), "{name} {id}");
        }
        assert_eq!(service("Spotify", "").map(|s| s.1), Some([30, 215, 96]));
        assert_eq!(service("At home", "navidrome").map(|s| s.0), Some("Navidrome"));
        for other in ["Complexity", "Tide", "Embyo", "", "Quiver"] { assert_eq!(service(other, "com.example.x"), None, "{other}"); }
    }

    #[test]
    fn a_colour_stands_out_on_dark_and_light_and_stays_what_it_is_where_it_can() {
        for (_, _, colour) in SERVICES {
            for back in [[0, 0, 0], [30, 30, 30], [255, 255, 255], [224, 224, 224], [95, 175, 255], [0, 95, 175], [255, 255, 0]] {
                assert!(contrast(against(colour, back, 3.0), back) >= 3.0, "{colour:?} on {back:?}");
            }
        }
        assert_eq!(against([30, 215, 96], [0, 0, 0], 3.0), [30, 215, 96]);
        assert_eq!(against([255, 255, 255], [255, 255, 255], 3.0), [0, 0, 0], "Tidal is black on light");
    }

    #[test]
    fn a_plugin_has_one_sign_before_and_after_its_name_is_known() {
        let mut signs = Signs::default();
        let one = |name: &str, id: &str| Origin::Named { name: name.into(), id: id.into(), icon: String::new() };
        let early = signs.of(&one("com.example.navidrome", "com.example.navidrome"), CAN).text;
        assert_eq!(early, signs.of(&one("Navidrome", "com.example.navidrome"), CAN).text);
        signs.of(&one("com.example.wave", "com.example.wave"), CAN);
        assert_eq!(signs.of(&one("Wave", "com.example.wave"), CAN).text, "\u{FF37}", "the letter of its name and not of its id");
        // Two servers of one kind are two sources.
        assert_ne!(signs.of(&one("Home", "navidrome"), CAN).text, signs.of(&one("Holiday", "navidrome"), CAN).text);
    }

    /// Chilpa calls the kind of every such server "subsonic" and the product is in its icon: "Su" was wrong.
    #[test]
    fn a_server_is_known_by_its_product_and_else_by_its_name() {
        let mut signs = Signs::default();
        let server = |name: &str, icon: &str| Origin::Named { name: name.into(), id: "subsonic".into(), icon: icon.into() };
        for (name, icon, text, colour) in [("At home", "navidrome", "\u{FF2E}", [0, 160, 200]), ("Movies", "jellyfin", "\u{FF2A}", [170, 92, 195]), ("Shelf", "plex", "\u{FF30}", [229, 160, 13]), ("Gonic one", "gonic", "\u{FF27}", [240, 180, 0]), ("Zeta", "", "\u{FF3A}", [240, 180, 0])] {
            let sign = signs.of(&server(name, icon), CAN);
            assert_eq!((sign.text.as_str(), sign.colour), (text, Some(colour)), "{name}");
            assert!(sign.picture.is_empty(), "the word {icon} is not a picture");
        }
        assert_eq!(service_of("x", "subsonic", "/usr/share/navidrome.svg").map(|s| s.0), Some("Subsonic"), "an address is no word");
    }

    /// Navidrome seen four ways is one server and has one sign.
    #[test]
    fn one_server_has_one_sign_on_every_page_and_two_servers_have_two() {
        let srv = |id, name: &str, product: &str| Srv { enabled: true, id, provider: "subsonic".into(), name: name.into(), icon: "server".into(), product: product.into(), address: String::new() };
        let servers = [srv(3, "Home", "Navidrome 0.66.0"), srv(4, "Holiday", "Navidrome 0.66.0"), srv(5, "Shelf", "")];
        let from = |name: &str, id: &str, icon: &str| Origin::Named { name: name.into(), id: id.into(), icon: icon.into() };
        let mut signs = Signs::default();
        let mut sign = |o: Origin| { let o = canonical(&servers, o); signs.of(&o, CAN).text };
        let ways = [
            from("nas.example", "subsonic:3", "navidrome"), // a search row: the label, the source key
            from("nas.example", "subsonic:3", ""),          // an album page
            from("Home", "subsonic", ""),                   // the player bar: the name, the provider
            from("subsonic", "subsonic", ""),               // a playlist: the provider alone (here two others share it)
        ];
        let signs_of: Vec<String> = ways.iter().cloned().map(&mut sign).collect();
        assert_eq!(signs_of[0], signs_of[1]);
        assert_eq!(signs_of[0], "\u{FF2E}", "Navidrome has its N");
        assert_eq!(signs_of[2], "\u{FF2E}", "by the name it was given");
        assert_eq!(sign(from("Holiday", "subsonic", "")).chars().count(), 2, "a second Navidrome keeps a sign of its own");
        assert_ne!(sign(from("Holiday", "subsonic", "")), signs_of[0]);
        assert_ne!(sign(from("Shelf", "subsonic:5", "")), signs_of[0]);
        // The address of a server is no name: the listener's name, else the product, never the host.
        let named = [Srv { address: "https://nas.example:4533".into(), ..srv(7, "nas.example", "Navidrome 0.66.0") }, Srv { address: "http://10.1.2.3:4040".into(), ..srv(8, "10.1.2.3:4040", "Navidrome 0.66.0") }, srv(9, "Garage", "Navidrome 0.66.0"), srv(10, "", "Gonic 0.16"), srv(11, "files.example.org", "")];
        let shown = |id: &str| match canonical(&named, from("x", id, "")) { Origin::Named { name, .. } => name, o => panic!("{o:?}") };
        assert_eq!([shown("subsonic:7"), shown("subsonic:8"), shown("subsonic:9"), shown("subsonic:10"), shown("subsonic:11")], ["Navidrome", "Navidrome 2", "Garage", "Gonic", "Subsonic"]);
        for name in ["nas.example", "10.1.2.3", "10.1.2.3:4040", "https://nas.example/music", "localhost:4533", "files.example.org"] { assert!(looks_like_address(name), "{name}"); }
        for name in ["Home", "My Navidrome", "Mr. Smith's music", "Music.", "Navidrome"] { assert!(!looks_like_address(name), "{name}"); }
        // A row whose server is not in the list: the product its icon says, not the address.
        assert_eq!(canonical(&[], from("nas.example", "subsonic:3", "navidrome")), from("Navidrome", "subsonic:3", "navidrome"));
        assert_eq!(canonical(&[], from("Home", "subsonic:3", "navidrome")), from("Home", "subsonic:3", "navidrome"));
        // Alone with its provider, a playlist finds its server.
        let alone = [srv(3, "Home", "Navidrome 0.66.0")];
        assert_eq!(canonical(&alone, from("subsonic", "subsonic", "")), canonical(&alone, from("nas.example", "subsonic:3", "")));
    }
}
