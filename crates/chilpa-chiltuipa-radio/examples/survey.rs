//! Manual format survey example for `chilpa-chiltuipa-radio`.
//!
//! Fetches public station lists from Radio Browser (or reads URLs from a file
//! passed as `--file PATH`), resolves and opens each station through `PlayRelay`,
//! reads the response headers and initial relayed audio bytes, and prints a
//! summary table by relayed container/codec and error kind.
//!
//! Run manually only (`cargo run --locked -p chilpa-chiltuipa-radio --example survey`);
//! never invoked in CI so CI never dials third-party radio stations.

use chilpa_chiltuipa_radio::{
    redact_url, resolve_address, search_directory, DirectoryQuery, PlayRelay,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

fn sniff_relayed_bytes(data: &[u8]) -> &'static str {
    if data.starts_with(b"fLaC") {
        "FLAC"
    } else if data.starts_with(b"OggS") {
        "Ogg"
    } else if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WAVE" {
        "WAV"
    } else if data.len() >= 2 && data[0] == 0xFF && (data[1] & 0xF6) == 0xF0 {
        "ADTS-AAC"
    } else if data.len() >= 2 && data[0] == 0xFF && (data[1] & 0xE0) == 0xE0 {
        "MP3"
    } else if data.is_empty() {
        "empty"
    } else {
        "other"
    }
}

fn probe_relay_once(station_url: &str, name: &str) -> Result<(&'static str, String), String> {
    let resolved = resolve_address(station_url, name).map_err(|e| format!("{e:?}"))?;
    let relay = PlayRelay::start(&resolved.url, &resolved.url, resolved.private)
        .map_err(|e| format!("{e:?}"))?;
    let rest = relay
        .local_url()
        .strip_prefix("http://")
        .ok_or_else(|| "bad local url".to_string())?;
    let (addr, path) = rest
        .split_once('/')
        .ok_or_else(|| "bad local path".to_string())?;
    let mut s = TcpStream::connect(addr).map_err(|e| e.to_string())?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(8)));
    write!(
        s,
        "GET /{path} HTTP/1.1\r\nHost: 127.0.0.1\r\nIcy-MetaData: 1\r\nConnection: close\r\n\r\n"
    )
    .map_err(|e| e.to_string())?;

    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    while raw.len() < 32 * 1024 {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if let Some(sep) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    if raw.len() >= sep + 4 + 256 {
                        break;
                    }
                }
            }
            Err(e) => return Err(format!("{:?}: {e}", relay.last_error())),
        }
    }
    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| format!("incomplete HTTP headers ({:?})", relay.last_error()))?;
    let head = String::from_utf8_lossy(&raw[..sep]);
    let ct = head
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case("content-type")
                .then(|| v.trim().to_ascii_lowercase())
        })
        .unwrap_or_else(|| "missing".to_string());
    let body = &raw[sep + 4..];
    if !head.starts_with("HTTP/1.1 200") {
        let status = head.lines().next().unwrap_or("error");
        return Err(format!("{status} ({:?})", relay.last_error()));
    }
    Ok((sniff_relayed_bytes(body), ct))
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut file_path: Option<String> = None;
    let mut genres = vec![
        "pop".to_string(),
        "rock".to_string(),
        "jazz".to_string(),
        "classical".to_string(),
        "news".to_string(),
    ];
    let mut max_stations = 60usize;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--file" => file_path = args.next(),
            "--genre" => {
                if let Some(g) = args.next() {
                    genres = vec![g];
                }
            }
            "--limit" => {
                if let Some(v) = args.next().and_then(|s| s.parse().ok()) {
                    max_stations = v;
                }
            }
            _ => {}
        }
    }

    let mut targets: Vec<(String, String, String)> = Vec::new();
    let mut seen = BTreeSet::new();

    if let Some(path) = file_path {
        let text = std::fs::read_to_string(&path).expect("failed to read station list file");
        for line in text.lines() {
            let u = line.trim();
            if u.is_empty() || u.starts_with('#') || !seen.insert(u.to_string()) {
                continue;
            }
            targets.push((u.to_string(), u.to_string(), "file".to_string()));
        }
    } else {
        for g in genres {
            if targets.len() >= max_stations {
                break;
            }
            let q = DirectoryQuery {
                genre: g,
                ..DirectoryQuery::default()
            };
            match search_directory(&q) {
                Ok(list) => {
                    for st in list {
                        if targets.len() >= max_stations {
                            break;
                        }
                        if seen.insert(st.url.clone()) {
                            targets.push((st.url, st.name, st.genre));
                        }
                    }
                }
                Err(e) => eprintln!("directory search failed: {e:?}"),
            }
        }
    }

    let mut ok_counts: BTreeMap<(&'static str, String), usize> = BTreeMap::new();
    let mut err_counts: BTreeMap<String, usize> = BTreeMap::new();

    for (url, name, _) in &targets {
        match probe_relay_once(url, name) {
            Ok((magic, ct)) => {
                *ok_counts.entry((magic, ct)).or_insert(0) += 1;
            }
            Err(err) => {
                eprintln!("ERR {} -> {err}", redact_url(url));
                *err_counts.entry(err).or_insert(0) += 1;
            }
        }
    }

    println!("Surveyed {} unique stations:", targets.len());
    println!("Playable outcomes:");
    for ((magic, ct), n) in &ok_counts {
        println!("  {n:4}  bytes={magic:<10} relayed_ct={ct}");
    }
    println!("Failures / skipped:");
    for (err, n) in &err_counts {
        println!("  {n:4}  {err}");
    }
}
