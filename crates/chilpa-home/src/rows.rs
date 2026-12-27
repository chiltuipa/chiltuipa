//! The rows of a section as plain data, and what hides a section.
//!
//! `chilpa-api` returns albums and tracks as its own types and recent
//! playlists as JSON text. The terminal part copies the albums and tracks
//! field by field into the cards below (it is the one that links
//! `chilpa-api`); the playlists text is read here.

use crate::choice::{Request, Section};
use serde_json::Value;

/// An album as a shelf draws it (`chilpa_api::Album`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AlbumCard {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub year: Option<i32>,
    pub track_count: usize,
    /// The cover on disk, empty if there is none.
    pub artwork_path: String,
    pub play_count: usize,
}

/// A track of "most played" (`chilpa_api::TrackRow`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackCard {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub plays: usize,
    pub duration_ms: u64,
    pub artwork_path: String,
    /// It can be played now.
    pub available: bool,
}

/// A recently played playlist, from `Chilpa::recently_listened_playlists`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaylistCard {
    /// A number for the library's own, text for a source's, as the facade gives it.
    pub id: String,
    pub name: String,
    /// The plugin or server it came from; empty for one of ours.
    pub provider: String,
    pub artwork_path: String,
    pub last_played_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rows {
    Albums(Vec<AlbumCard>),
    Tracks(Vec<TrackCard>),
    Playlists(Vec<PlaylistCard>),
}

impl Rows {
    pub fn len(&self) -> usize {
        match self {
            Rows::Albums(r) => r.len(),
            Rows::Tracks(r) => r.len(),
            Rows::Playlists(r) => r.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The text `Chilpa::recently_listened_playlists` returns, read. Text that is
/// not a list gives none; a row without a name or an id is left out; the
/// order of the text (newest first) is kept.
pub fn playlists(text: &str) -> Vec<PlaylistCard> {
    let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let text_of = |row: &Value, key: &str| {
        row.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    rows.iter()
        .filter_map(|row| {
            let id = match row.get("id")? {
                Value::Number(n) => n.to_string(),
                Value::String(s) if !s.is_empty() => s.clone(),
                _ => return None,
            };
            let name = text_of(row, "name");
            (!name.is_empty()).then(|| PlaylistCard {
                id,
                name,
                provider: text_of(row, "provider"),
                artwork_path: text_of(row, "artwork_path"),
                last_played_at: row
                    .get("last_played_at")
                    .and_then(Value::as_i64)
                    .unwrap_or(0),
            })
        })
        .collect()
}

/// One of the four lists of the week as the home page shows it (`Reader::weekly_lists`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WeeklyCard {
    /// Chilpa's own id, below zero.
    pub id: i64,
    pub name: String,
    pub count: usize,
    /// The first cover of the list, empty if none.
    pub artwork_path: String,
}

/// The lists of the week from the text `Reader::weekly_lists` gives: a row without a name or with an id of zero
/// or above is left out, the order of the text is kept.
pub fn weekly(text: &str) -> Vec<WeeklyCard> {
    let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let id = row.get("id")?.as_i64().filter(|id| *id < 0)?;
            let name = row
                .get("name")?
                .as_str()
                .filter(|n| !n.is_empty())?
                .to_string();
            Some(WeeklyCard {
                id,
                name,
                count: row
                    .get("count")
                    .and_then(Value::as_u64)
                    .map_or(0, |n| usize::try_from(n).unwrap_or(0)),
                artwork_path: row
                    .get("covers")
                    .and_then(Value::as_array)
                    .and_then(|c| c.first())
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            })
        })
        .collect()
}

/// One section of the page with its rows (what one shelf shows).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionRows {
    pub section: Section,
    pub rows: Rows,
}

/// The shelves to draw: the sections in the order chosen, those turned off
/// and those with no rows left out (Chilpa draws no empty shelf). `rows`
/// answers for one request, and `None` when the section's rows have not
/// arrived: such a section is left out for now, and asked again by the caller.
pub fn compose(
    sections: &[Section],
    default_rows: usize,
    mut rows: impl FnMut(&Request) -> Option<Rows>,
) -> Vec<SectionRows> {
    sections
        .iter()
        .filter(|s| s.enabled)
        .filter_map(|section| {
            let rows = rows(&section.request(default_rows)).filter(|r| !r.is_empty())?;
            Some(SectionRows {
                section: section.clone(),
                rows,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::choice::{order, Choice};

    #[test]
    fn playlists_are_read_as_the_facade_writes_them() {
        let text = r#"[
            {"id":12,"name":"Evening","provider":"","source":"","artwork_path":"/c/12.jpg","covers":[],"mixed":true,"last_played_at":1700000300},
            {"id":"pl:abc","name":"Mix","provider":"Qobuz","source":"qobuz","artwork_path":"","covers":[],"mixed":false,"last_played_at":1700000200},
            {"id":"","name":"No id"},
            {"id":3,"name":""},
            {"name":"No id at all"},
            7
        ]"#;
        let got = playlists(text);
        assert_eq!(got.len(), 2);
        assert_eq!(
            (
                got[0].id.as_str(),
                got[0].name.as_str(),
                got[0].last_played_at
            ),
            ("12", "Evening", 1_700_000_300)
        );
        assert_eq!(
            (got[1].id.as_str(), got[1].provider.as_str()),
            ("pl:abc", "Qobuz")
        );
        for bad in ["", "[]", "{}", "null", "[{", "\"x\""] {
            assert!(playlists(bad).is_empty(), "{bad}");
        }
    }

    fn album(id: i64) -> AlbumCard {
        AlbumCard {
            id,
            title: format!("A{id}"),
            ..AlbumCard::default()
        }
    }

    #[test]
    fn compose_leaves_out_what_is_off_empty_or_not_there_yet() {
        let kept = vec![
            Choice {
                id: "library.recentlyAdded".into(),
                enabled: true,
                size: 3,
            },
            Choice {
                id: "library.mostPlayed".into(),
                enabled: false,
                size: 0,
            },
        ];
        let sections = order(&kept);
        let mut asked = Vec::new();
        let shelves = compose(&sections, 12, |request| {
            asked.push(request.clone());
            match request {
                Request::Albums {
                    kind: "recentlyAdded",
                    ..
                } => Some(Rows::Albums(vec![album(1), album(2)])),
                Request::Albums {
                    kind: "recentlyPlayed",
                    ..
                } => Some(Rows::Albums(Vec::new())),
                Request::Playlists {
                    all_sources: true, ..
                } => None,
                Request::Weekly => None,
                Request::Playlists { .. } => Some(Rows::Playlists(vec![PlaylistCard {
                    id: "1".into(),
                    name: "P".into(),
                    ..PlaylistCard::default()
                }])),
                _ => Some(Rows::Albums(vec![album(9)])),
            }
        });
        let names: Vec<&str> = shelves.iter().map(|s| s.section.spec.id).collect();
        assert_eq!(
            names,
            [
                "library.recentlyAdded",
                "everywhere.recentlyPlayed",
                "library.recentPlaylists"
            ]
        );
        assert_eq!(
            asked[0],
            Request::Albums {
                kind: "recentlyAdded",
                limit: 3
            },
            "the size chosen is asked for"
        );
        assert!(
            !asked.iter().any(|r| matches!(r, Request::Tracks { .. })),
            "a section that is off is not asked for"
        );
        assert_eq!(asked.len(), 6);
    }

    #[test]
    fn nothing_at_all_is_an_empty_page() {
        assert!(compose(&order(&[]), 12, |_| None).is_empty());
        assert!(compose(&[], 12, |_| unreachable!()).is_empty());
    }

    #[test]
    fn the_lists_of_the_week_are_read_as_chilpa_writes_them() {
        let text = r#"[{"id":-1,"name":"Never played","count":12,"covers":["/a.jpg","/b.jpg"]},{"id":-2,"name":"","count":3,"covers":[]},{"id":4,"name":"x","count":1,"covers":[]},{"id":-3,"name":"Most played","count":5,"covers":[]}]"#;
        let cards = weekly(text);
        assert_eq!(
            cards
                .iter()
                .map(|c| (c.id, c.name.as_str(), c.count, c.artwork_path.as_str()))
                .collect::<Vec<_>>(),
            [
                (-1, "Never played", 12, "/a.jpg"),
                (-3, "Most played", 5, "")
            ]
        );
        assert!(weekly("nonsense").is_empty() && weekly("{}").is_empty());
    }
}
