//! What chiltuipa remembers of the radio across restarts, in `chiltuipa/last-radio.json`.
//!
//! Chilpa keeps a queue entry's address only, so a station played from the search would lose its name; and the
//! station itself is played through a relay whose address ends with the program, so it never stays in the queue
//! Chilpa saves. This file keeps the names of recent stations and which station was on. Nothing of it is written
//! into Chilpa's own files or tables.
//!
//! Every address read back is checked with [`is_station_url`], every text field is stripped of control and invisible
//! characters and bounded with [`MAX_TEXT`], and writes are atomic and private.

use crate::{check_station_url, is_relay_address, write_private, Result, RadioError, Station, Stations, MAX_TEXT};
use chilpa_chiltuipa_open::plain;
use std::path::Path;

/// Largest `last-radio.json` file read (bytes).
pub const MAX_LAST_BYTES: u64 = 64 * 1024;
/// Most recent stations remembered for restoring names across restarts.
pub const MAX_RECENT: usize = 20;
/// Current `last-radio.json` format version.
const LAST_VERSION: u64 = 1;

/// Remembered station names, and the station that was on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LastRadio {
    /// The address of the station that was the source when the program was last there; `None` after other music.
    pub on: Option<String>,
    pub recent: Vec<Station>,
}

/// True when `path` is a valid radio station address (`http://` or `https://`),
/// not a loopback relay address and not a refused Chilpa service.
pub fn is_station_url(path: &str) -> bool {
    !is_relay_address(path)
        && (path.starts_with("http://") || path.starts_with("https://"))
        && check_station_url(path).is_ok()
}

fn parse_station(entry: &serde_json::Value) -> Option<Station> {
    let raw_url = entry.get("url").and_then(serde_json::Value::as_str)?;
    if !is_station_url(raw_url) {
        return None;
    }
    let name = entry.get("name").and_then(serde_json::Value::as_str).unwrap_or_default();
    let country = entry.get("country").and_then(serde_json::Value::as_str).unwrap_or_default();
    let genre = entry.get("genre").and_then(serde_json::Value::as_str).unwrap_or_default();
    let logo = entry.get("logo").and_then(serde_json::Value::as_str).unwrap_or_default();
    let public = entry.get("public").and_then(serde_json::Value::as_bool).unwrap_or_default();
    Station::with_logo(name, raw_url, country, genre, raw_url, logo).ok().map(|s| Station { public, ..s })
}

fn station_json(s: &Station) -> serde_json::Value {
    let mut obj = serde_json::json!({
        "name": s.name,
        "url": s.url,
        "country": s.country,
        "genre": s.genre,
    });
    if !s.logo.is_empty() {
        obj["logo"] = serde_json::Value::String(s.logo.clone());
    }
    if s.public {
        obj["public"] = serde_json::Value::Bool(true);
    }
    obj
}

fn merge_station(target: &mut Station, incoming: &Station) {
    if !incoming.name.is_empty() {
        target.name = incoming.name.clone();
    }
    if !incoming.country.is_empty() {
        target.country = incoming.country.clone();
    }
    if !incoming.genre.is_empty() {
        target.genre = incoming.genre.clone();
    }
    if !incoming.logo.is_empty() {
        target.logo = incoming.logo.clone();
    }
    // Where the address came from the last time it was played.
    target.public = incoming.public;
}

impl LastRadio {
    /// Reads `last-radio.json` at `path`, returning an empty record if missing or unreadable.
    pub fn load_from(path: &Path) -> LastRadio {
        use std::io::Read;
        let Ok(file) = std::fs::File::open(path) else { return LastRadio::default() };
        let mut text = String::new();
        match file.take(MAX_LAST_BYTES + 1).read_to_string(&mut text) {
            Ok(n) if n as u64 <= MAX_LAST_BYTES => Self::parse(&text),
            _ => LastRadio::default(),
        }
    }

    /// Parses `last-radio.json`, ignoring invalid or unsafe entries.
    pub fn parse(text: &str) -> LastRadio {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
            return LastRadio::default();
        };
        let on = value.get("on").and_then(serde_json::Value::as_str).filter(|url| is_station_url(url)).map(str::to_owned);
        let mut recent = Vec::new();
        if let Some(list) = value.get("recent").and_then(serde_json::Value::as_array) {
            for entry in list {
                if recent.len() >= MAX_RECENT {
                    break;
                }
                if let Some(s) = parse_station(entry) {
                    if !recent.iter().any(|existing: &Station| existing.url == s.url) {
                        recent.push(s);
                    }
                }
            }
        }
        LastRadio { on, recent }
    }

    pub fn to_json(&self) -> String {
        let doc = serde_json::json!({
            "version": LAST_VERSION,
            "on": self.on,
            "recent": self.recent.iter().map(station_json).collect::<Vec<_>>(),
        });
        let mut out = serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{\"version\":1,\"on\":null,\"recent\":[]}".into());
        out.push('\n');
        out
    }

    /// Writes atomically to a file beside `last-radio.json` and renames it into place.
    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|_| RadioError::SaveFailed)?;
        }
        let part = path.with_extension("json.part");
        let mut fits = self.clone();
        let mut bytes = fits.to_json();
        // What is larger than the limit would not be read again: the oldest stations go first.
        while bytes.len() as u64 > MAX_LAST_BYTES && fits.recent.pop().is_some() {
            bytes = fits.to_json();
        }
        let write = write_private(&part, bytes.as_bytes()).and_then(|()| std::fs::rename(&part, path));
        if write.is_err() {
            let _ = std::fs::remove_file(&part);
            return Err(RadioError::SaveFailed);
        }
        Ok(())
    }

    /// Remembers a station that was started (keeping any previously known name/details if the new one lacks them).
    pub fn remember_station(&mut self, station: &Station) {
        let Ok(url) = check_station_url(&station.url) else { return };
        if !is_station_url(&url) {
            return;
        }
        let mut entry = Station {
            name: plain(station.name.trim(), MAX_TEXT),
            url: url.clone(),
            country: plain(station.country.trim(), MAX_TEXT),
            genre: plain(station.genre.trim(), MAX_TEXT),
            logo: crate::check_logo_url(&url, &station.logo).unwrap_or_default(),
            public: station.public,
        };
        if let Some(pos) = self.recent.iter().position(|s| s.url == url) {
            let mut prev = self.recent.remove(pos);
            merge_station(&mut prev, &entry);
            entry = prev;
        }
        self.recent.insert(0, entry);
        self.recent.truncate(MAX_RECENT);
    }

    /// Finds a remembered station by exact URL.
    pub fn find(&self, url: &str) -> Option<&Station> {
        self.recent.iter().find(|s| s.url == url)
    }
}

/// Resolves metadata for a restored radio station URL: saved stations first,
/// then remembered stations from `last-radio.json`, else an unnamed station
/// whose [`Station::display_name`] is its host (never the path tail).
pub fn station_for(url: &str, saved: &Stations, last: &LastRadio) -> Station {
    let from_saved = saved.items.iter().find(|s| s.url == url);
    let from_last = last.find(url);
    match (from_saved, from_last) {
        (Some(s), _) if !s.name.is_empty() => s.clone(),
        (Some(s), Some(l)) => {
            let mut merged = s.clone();
            if merged.name.is_empty() && !l.name.is_empty() {
                merged.name = l.name.clone();
            }
            if merged.country.is_empty() && !l.country.is_empty() {
                merged.country = l.country.clone();
            }
            if merged.genre.is_empty() && !l.genre.is_empty() {
                merged.genre = l.genre.clone();
            }
            if merged.logo.is_empty() && !l.logo.is_empty() {
                merged.logo = l.logo.clone();
            }
            merged
        }
        (Some(s), None) => s.clone(),
        (None, Some(l)) => l.clone(),
        (None, None) => Station {
            name: String::new(),
            url: url.to_string(),
            country: String::new(),
            genre: String::new(),
            logo: String::new(),
            public: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_station_wins_over_remembered_and_unknown_falls_back_to_host() {
        let url = "https://stream.zeno.fm/hkrivfrongdvv";
        let mut saved = Stations::default();
        let mut last = LastRadio::default();

        // Unknown address: host only, never path tail.
        let s = station_for(url, &saved, &last);
        assert_eq!(s.display_name(), "stream.zeno.fm");

        // Remembered from search (not saved).
        last.remember_station(&Station::new("Kpop Rewind", url, "Korea", "kpop").unwrap());
        assert_eq!(station_for(url, &saved, &last).display_name(), "Kpop Rewind");

        // Re-starting with an empty name does not erase the remembered name.
        last.remember_station(&Station::new("", url, "", "").unwrap());
        assert_eq!(station_for(url, &saved, &last).display_name(), "Kpop Rewind");

        // Saved station wins over remembered.
        saved.add(Station::new("My Kpop", url, "KR", "pop").unwrap()).unwrap();
        assert_eq!(station_for(url, &saved, &last).display_name(), "My Kpop");
    }

    #[test]
    fn a_station_from_the_search_keeps_its_mark_across_a_restart() {
        let url = "https://one.example/live";
        let typed = Station::new("One", url, "", "").unwrap();
        let found = Station { public: true, ..typed.clone() };
        let mut last = LastRadio::default();
        last.remember_station(&found);
        last.on = Some(url.into());
        assert!(station_for(url, &Stations::default(), &LastRadio::parse(&last.to_json())).public);
        // The saved list goes first: there the listener may have made the address their own.
        let mut saved = Stations::default();
        saved.add(typed.clone()).unwrap();
        assert!(!station_for(url, &saved, &last).public);
        // Not saved: it is as it was played last.
        last.remember_station(&typed);
        assert!(!last.find(url).unwrap().public);
        last.remember_station(&found);
        assert!(last.find(url).unwrap().public);
    }

    #[test]
    fn the_station_that_was_on_round_trips_and_bad_entries_are_dropped() {
        let url = "https://stream.zeno.fm/hkrivfrongdvv";
        let mut last = LastRadio::default();
        last.remember_station(&Station::new("Kpop\u{1b}[31m Rewind", url, "Korea", "kpop").unwrap());
        last.on = Some(url.into());
        let parsed = LastRadio::parse(&last.to_json());
        assert_eq!(parsed.on.as_deref(), Some(url));
        assert_eq!(parsed.find(url).map(|s| s.name.as_str()), Some("Kpop[31m Rewind"));

        // Addresses with credentials, of Chilpa's services, of a relay or of a file are dropped.
        for bad in ["https://a:b@radio.example/live", "https://api.chilpa.app/live", "http://127.0.0.1:41711/e0337314c51cb1e5dfb126732780e330", "file:///etc/passwd"] {
            let text = serde_json::json!({"version": 1, "on": bad,
                "recent": [{"name": "Bad", "url": bad}, {"name": "Ok", "url": "https://ok.example/live"}]}).to_string();
            let parsed = LastRadio::parse(&text);
            assert_eq!(parsed.on, None, "{bad}");
            assert_eq!(parsed.recent.iter().map(|s| s.url.as_str()).collect::<Vec<_>>(), ["https://ok.example/live"], "{bad}");
        }
    }

    #[test]
    fn recent_is_bounded_and_file_round_trips_privately() {
        let folder = std::env::temp_dir().join(format!("chilpa-radio-last-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let path = folder.join("last-radio.json");
        let mut last = LastRadio::default();
        for i in 0..MAX_RECENT + 5 {
            let s = Station::new(&format!("S{i}"), &format!("https://s{i}.example/live"), "", "").unwrap();
            last.remember_station(&s);
        }
        assert_eq!(last.recent.len(), MAX_RECENT);
        assert_eq!(last.recent[0].name, format!("S{}", MAX_RECENT + 4));
        last.save_to(&path).unwrap();
        let loaded = LastRadio::load_from(&path);
        assert_eq!(loaded, last);

        // Longest addresses and texts: the newest stay, and the file can be read again.
        for i in 0..MAX_RECENT {
            let text = "\u{1D11E}".repeat(MAX_TEXT);
            let url = format!("https://s{i}.example/{}", "a".repeat(8000));
            last.remember_station(&Station { name: text.clone(), url, country: text.clone(), genre: text, logo: String::new(), public: false });
        }
        last.save_to(&path).unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() <= MAX_LAST_BYTES);
        let loaded = LastRadio::load_from(&path);
        assert!(!loaded.recent.is_empty() && loaded.recent[..] == last.recent[..loaded.recent.len()]);
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(LastRadio::load_from(&path), LastRadio::default());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn is_station_url_distinguishes_stations_relays_and_files() {
        assert!(is_station_url("https://stream.zeno.fm/hkrivfrongdvv"));
        assert!(is_station_url("http://127.0.0.1:8000/live.mp3"));
        assert!(!is_station_url("http://127.0.0.1:41711/e0337314c51cb1e5dfb126732780e330"));
        assert!(!is_station_url("/music/1 Dew.flac"));
        assert!(!is_station_url("remote:plugin/radio/123"));
        assert!(!is_station_url("https://api.chilpa.app/live"));
        assert!(!is_station_url("https://user:pass@radio.example/live"));
        assert!(!is_station_url("file:///music/a.flac"));
    }
}
