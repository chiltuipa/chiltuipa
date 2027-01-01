//! Who sounds like the artist of a Song Swarm, from what Chilpa knows for its artist pages.
//!
//! Chilpa asks the music server that has the artist and keeps the answers. Last.fm, which it asks next, goes through
//! Chilpa's own online service, and this program keeps away from that (`services`); what a desktop Chilpa kept with
//! that service on stands under another key in its notes and is not found from here.
//! Invariants: without the switch (`:swarm similar on`, off at first) only kept answers are read, by a
//! call that asks nobody; with it Chilpa is asked for the seed's artist and for up to five of those
//! named, only such as the library has; a page waits for them for a few seconds at most, and a list that
//! is shown never changes by itself.

use super::App;
use chilpa_chiltuipa_mix::Alike;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Kept with this program's own settings.
const SWITCH: &str = "ui.swarm.similar";
/// So many of the artists named are asked about themselves, or looked up in what is kept.
const ASKED: usize = 5;
pub(super) const KEPT: usize = 12;
/// How long a page waits for answers, and how often it looks.
const PATIENCE: Duration = Duration::from_secs(8);
const LOOK: Duration = Duration::from_millis(250);

/// The artists being asked about: since when, and when it was looked last.
pub(super) type Asked = HashMap<String, (Instant, Instant)>;

/// The names in Chilpa's page of an artist (`shelves`) or in its answer about one (`similar`).
pub(crate) fn names_in(text: &str) -> (Vec<String>, bool) {
    let page: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    let named = |list: &serde_json::Value, key: Option<&str>| -> Vec<String> {
        let one = |v: &serde_json::Value| key.map_or(v.as_str(), |k| v[k].as_str()).map(str::to_string);
        list.as_array().into_iter().flatten().filter_map(one).collect()
    };
    let shelf = page["shelves"].as_array().into_iter().flatten().find(|s| s["id"] == "similar");
    match shelf {
        Some(shelf) => (named(&shelf["items"], Some("title")), false),
        None => (named(&page["similar"], None), page["loading"] == true),
    }
}

/// How far the question who sounds alike has come.
pub(super) enum Answer {
    There(Vec<Alike>),
    /// Chilpa is still asked.
    Waiting,
    /// The library has to be asked first whether it has these artists.
    Unknown(Vec<String>),
}

impl App {
    fn similar_on(&self) -> bool {
        self.api.preference(SWITCH).as_deref() == Some("true")
    }

    /// `:swarm similar on` and `off`; without a word it says how it stands.
    pub(super) fn mix_similar(&mut self, word: &str) -> Result<(), String> {
        match word {
            "on" | "off" => self.api.remember_preference_checked(SWITCH, if word == "on" { "true" } else { "false" })?,
            "" => {}
            _ => return Err(self.api.t("Use :swarm similar on or :swarm similar off")),
        }
        self.notice = if !self.similar_on() {
            self.api.t("Similar artists are not asked for; what Chilpa keeps from its artist pages is used")
        } else if self.api.artist_network_allowed() {
            self.api.t("Similar artists are asked for: the names of the song's artist and of up to five like it go to your music server and MusicBrainz")
        } else {
            self.api.t("Similar artists are switched on, but Chilpa's settings let nobody be asked")
        };
        Ok(())
    }

    /// Whether switching it on could help the list that is open.
    pub(super) fn similar_could_help(&self) -> bool {
        !self.similar_on()
            && self.api.artist_network_allowed()
            && !matches!(&self.playback, super::Playback::Remote(r) if r.similar_unsupported)
    }

    fn names_like(&mut self, artist: &str, ask: bool) -> (Vec<String>, bool) {
        if ask {
            if let super::Playback::Remote(r) = &mut self.playback {
                if r.similar_unsupported {
                    return names_in(&self.api.artist_document(artist));
                }
                if let Some(cached) = r.similar_cache.get(artist) {
                    return (cached.clone(), false);
                }
                if let Some(&req) = r.similar_in_flight.get(artist) {
                    return match r.player.take_page(req) {
                        None => (Vec::new(), true),
                        Some(Err(chilpa_chiltuipa_remote::Code::Unsupported)) => {
                            r.similar_unsupported = true;
                            r.similar_in_flight.clear();
                            r.similar_cache.clear();
                            names_in(&self.api.artist_document(artist))
                        }
                        Some(Err(_)) => {
                            r.similar_in_flight.remove(artist);
                            (Vec::new(), false)
                        }
                        Some(Ok((loading, raw_names))) => {
                            r.similar_in_flight.remove(artist);
                            let names: Vec<String> = raw_names.into_iter().map(|n| super::remote::clean(&n)).filter(|n| !n.is_empty()).collect();
                            if loading {
                                if let Ok(next_req) = r.player.send_query(chilpa_chiltuipa_remote::Cmd::SimilarArtists { artist: artist.to_string() }) {
                                    r.similar_in_flight.insert(artist.to_string(), next_req);
                                }
                            } else {
                                if r.similar_cache.len() >= 64 {
                                    r.similar_cache.clear();
                                }
                                r.similar_cache.insert(artist.to_string(), names.clone());
                            }
                            (names, loading)
                        }
                    };
                }
                if artist.trim().is_empty() {
                    return (Vec::new(), false);
                }
                return match r.player.send_query(chilpa_chiltuipa_remote::Cmd::SimilarArtists { artist: artist.to_string() }) {
                    Ok(req) => {
                        r.similar_in_flight.insert(artist.to_string(), req);
                        (Vec::new(), true)
                    }
                    Err(_) => (Vec::new(), false),
                };
            }
        }
        let text = if ask { self.api.artist_network(artist) } else { self.api.artist_document(artist) };
        names_in(&text)
    }

    /// The answers for a list from a song of `artist`; `has` holds whether the library has an artist, for those looked up.
    pub(super) fn mix_alike(&mut self, artist: &str, has: &HashMap<String, bool>) -> Answer {
        if artist.is_empty() {
            return Answer::There(Vec::new());
        }
        let ask = self.similar_on() && self.api.artist_network_allowed();
        let now = Instant::now();
        let since = match self.mix_asked.get(artist) {
            Some((_, looked)) if now - *looked < LOOK => return Answer::Waiting,
            Some((since, _)) => *since,
            None => now,
        };
        let source = self.api.t("your music server");
        let (names, mut waiting) = self.names_like(artist, ask);
        let unknown: Vec<String> = names.iter().filter(|n| !has.contains_key(*n)).cloned().collect();
        if !unknown.is_empty() {
            return Answer::Unknown(unknown);
        }
        let next: Vec<String> = names.iter().filter(|n| has.get(*n) == Some(&true)).take(if ask { ASKED } else { KEPT }).cloned().collect();
        let mut alike = vec![Alike { artist: artist.to_string(), names, source: source.clone() }];
        for artist in next {
            let (names, on_its_way) = self.names_like(&artist, ask);
            waiting |= on_its_way;
            alike.push(Alike { artist, names, source: source.clone() });
        }
        if waiting && now - since < PATIENCE {
            self.mix_asked.insert(artist.to_string(), (since, now));
            return Answer::Waiting;
        }
        self.mix_asked.remove(artist);
        if let super::Playback::Remote(r) = &mut self.playback {
            r.similar_in_flight.clear();
            r.similar_cache.clear();
        }
        Answer::There(alike)
    }
}

#[cfg(test)]
mod tests {
    use super::names_in;

    #[test]
    fn both_of_chilpas_answers_are_read_and_junk_is_nothing() {
        let page = r#"{"shelves":[{"id":"album","items":[{"ref":1}]},{"id":"similar","items":[{"kind":"artist","title":"One","local":true},{"title":"Two"}]}]}"#;
        assert_eq!(names_in(page), (vec!["One".to_string(), "Two".to_string()], false));
        assert_eq!(names_in(r#"{"loading":true,"similar":[]}"#), (vec![], true));
        assert_eq!(names_in(r#"{"loading":false,"similar":["One",7]}"#), (vec!["One".to_string()], false));
        assert_eq!(names_in("no"), (vec![], false));
    }
}
