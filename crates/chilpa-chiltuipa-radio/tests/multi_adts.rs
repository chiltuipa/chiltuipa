//! Integration tests for ADTS AAC packets carrying 2 to 4 raw data blocks
//! (`number_of_raw_data_blocks_in_frame` > 0), both unprotected and CRC-protected,
//! over direct HTTP and HLS MPEG-TS.

use chilpa_chiltuipa_radio::PlayRelay;
use rusty_aac::{adts_raw_blocks, parse_adts};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()))
}

fn pack_multi_adts(single_adts: &[u8], blocks_per_packet: usize, with_crc: bool) -> Vec<u8> {
    assert!((2..=4).contains(&blocks_per_packet));
    let mut frames = Vec::new();
    let mut pos = 0usize;
    while pos + 7 <= single_adts.len() {
        let hdr = parse_adts(&single_adts[pos..]).unwrap();
        let end = pos + hdr.frame_length;
        let raw = &single_adts[pos + hdr.header_len..end];
        frames.push((single_adts[pos..pos + 7].to_vec(), raw.to_vec()));
        pos = end;
    }

    let mut out = Vec::new();
    for chunk in frames.chunks_exact(blocks_per_packet) {
        let base_hdr = &chunk[0].0;
        let num_blocks = (blocks_per_packet - 1) as u8;
        let body_len: usize = chunk.iter().map(|(_, r)| r.len() + if with_crc { 2 } else { 0 }).sum();
        let hdr_len = if with_crc { 9 + 2 * (blocks_per_packet - 1) } else { 7 };
        let frame_len = hdr_len + body_len;

        let mut hdr = [0u8; 7];
        hdr.copy_from_slice(base_hdr);
        if with_crc {
            hdr[1] &= !0x01; // protection_absent = 0
        } else {
            hdr[1] |= 0x01; // protection_absent = 1
        }
        hdr[3] = (hdr[3] & 0xFC) | ((frame_len >> 11) as u8 & 0x03);
        hdr[4] = ((frame_len >> 3) & 0xFF) as u8;
        hdr[5] = (hdr[5] & 0x1F) | (((frame_len & 0x07) as u8) << 5);
        hdr[6] = (hdr[6] & 0xFC) | (num_blocks & 0x03);
        out.extend_from_slice(&hdr);

        if with_crc {
            // ISO 14496-3 §1.A.2.2.2: raw_data_block_position[1..=num_blocks] + header crc_check (2B) + per-block 2B CRC.
            let mut offset = hdr_len + chunk[0].1.len() + 2;
            for (_, raw) in chunk.iter().take(blocks_per_packet).skip(1) {
                out.extend_from_slice(&(offset as u16).to_be_bytes());
                offset += raw.len() + 2;
            }
            out.extend_from_slice(&[0u8; 2]); // header crc_check
            for (_, raw) in chunk {
                out.extend_from_slice(raw);
                out.extend_from_slice(&[0u8; 2]); // block CRC slot
            }
        } else {
            for (_, raw) in chunk {
                out.extend_from_slice(raw);
            }
        }
    }
    out
}

fn serve_once(content_type: &'static str, body: Vec<u8>) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        if let Ok((mut s, _)) = listener.accept() {
            let _ = s.set_nonblocking(false);
            let mut req = [0u8; 2048];
            let _ = s.read(&mut req);
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(hdr.as_bytes());
            let _ = s.write_all(&body);
            let _ = s.flush();
        }
    });
    (format!("http://127.0.0.1:{port}/stream.aac"), handle)
}

fn read_relay(local_url: &str) -> (String, Vec<u8>) {
    let rest = local_url.strip_prefix("http://").unwrap();
    let (addr, path) = rest.split_once('/').unwrap();
    let mut s = TcpStream::connect(addr).unwrap();
    let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
    write!(s, "GET /{path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").unwrap();
    let mut raw = Vec::new();
    let mut buf = [0u8; 8192];
    while let Ok(n) = s.read(&mut buf) {
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
    }
    let sep = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    (String::from_utf8_lossy(&raw[..sep]).into_owned(), raw[sep + 4..].to_vec())
}

#[test]
fn multi_block_adts_aac_lc_and_he_aac_unprotected_and_crc_decode_via_relay() {
    for (name, file, blocks, with_crc, expected_rate) in [
        ("lc-2blk-nocrc", "lc_44k.aac", 2, false, 44_100),
        ("lc-3blk-crc", "lc_44k.aac", 3, true, 44_100),
        ("hev1-2blk-nocrc", "tones_hev1.aac", 2, false, 48_000),
        ("hev1-4blk-crc", "tones_hev1.aac", 4, true, 48_000),
    ] {
        let single = fixture(file);
        let multi = pack_multi_adts(&single, blocks, with_crc);
        assert_eq!(adts_raw_blocks(&multi) as usize, blocks - 1, "{name}");

        let (url, srv) = serve_once("audio/aac", multi);
        let relay = PlayRelay::start(&url, &url, true).unwrap();
        let (head, flac) = read_relay(relay.local_url());
        let err = relay.last_error();
        drop(relay);
        srv.join().unwrap();

        assert_eq!(err, None, "{name}");
        assert!(head.to_ascii_lowercase().contains("content-type: audio/flac"), "{name}: {head}");
        let (info, planar) = rusty_flac::decode(&flac).unwrap();
        assert_eq!((info.sample_rate, info.channels, info.bits_per_sample), (expected_rate, 2, 16), "{name}");
        assert!(planar[0].len() > 20_000, "{name}: {}", planar[0].len());
    }
}

#[test]
fn hls_packed_multi_block_adts_decodes_cleanly() {
    let single = fixture("lc_44k.aac");
    let multi = pack_multi_adts(&single, 3, true);
    let m3u8 = b"#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-ENDLIST\n#EXTINF:2,\nseg0.aac\n".to_vec();

    let mut routes = BTreeMap::new();
    routes.insert("/list.m3u8", ("application/vnd.apple.mpegurl", m3u8));
    routes.insert("/seg0.aac", ("audio/aac", multi));

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = stop.clone();
    let srv = thread::spawn(move || {
        let end = Instant::now() + Duration::from_secs(15);
        while !stop_bg.load(Ordering::Acquire) && Instant::now() < end {
            let Ok((mut s, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(5));
                continue;
            };
            let _ = s.set_nonblocking(false);
            let mut req = [0u8; 2048];
            let n = s.read(&mut req).unwrap_or(0);
            let path = String::from_utf8_lossy(&req[..n])
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("/")
                .to_string();
            if let Some((ct, body)) = routes.get(path.as_str()) {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(hdr.as_bytes());
                let _ = s.write_all(body);
            }
            let _ = s.flush();
        }
    });

    let url = format!("http://127.0.0.1:{port}/list.m3u8");
    let relay = PlayRelay::start(&url, &url, true).unwrap();
    let (head, flac) = read_relay(relay.local_url());
    let err = relay.last_error();
    drop(relay);
    stop.store(true, Ordering::Release);
    srv.join().unwrap();

    assert_eq!(err, None);
    assert!(head.to_ascii_lowercase().contains("content-type: audio/flac"), "{head}");
    let (info, planar) = rusty_flac::decode(&flac).unwrap();
    assert_eq!((info.sample_rate, info.channels, info.bits_per_sample), (44_100, 2, 16));
    assert!(planar[0].len() > 20_000);
}
