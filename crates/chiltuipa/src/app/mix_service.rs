//! Song Swarm from a song of a streaming service (#325): the library is asked, a service never is.

use super::found::candidate;
use super::{App, Item};
use chilpa_chiltuipa_rank::{recording, Candidate, Kind};

/// What the library has of a service's song.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Seed {
    /// The same song (artist and title, without what stands in brackets).
    Song(i64),
    /// Not the song, but a song of its artist.
    Artist(i64),
    Neither,
}

/// The song of the library that is the same recording as the service's, else any song of its artist.
pub(super) fn resolve(title: &str, by: &str, library: &[(i64, String, String)]) -> Seed {
    let key = |title: &str, by: &str| recording(&Candidate { kind: Kind::Song, title: title.into(), by: by.into(), ..Default::default() });
    let wanted = key(title, by);
    if let Some((id, ..)) = library.iter().find(|(_, t, b)| key(t, b) == wanted) {
        return Seed::Song(*id);
    }
    let artist = chilpa_chiltuipa_rank::words(by);
    match library.iter().find(|(_, _, b)| !artist.is_empty() && chilpa_chiltuipa_rank::words(b) == artist) {
        Some((id, ..)) => Seed::Artist(*id),
        None => Seed::Neither,
    }
}

/// The words of a title before what stands in brackets or after a dash.
fn plain(title: &str) -> &str {
    let end = [title.find('('), title.find('['), title.find(" - ")].into_iter().flatten().min().unwrap_or(title.len());
    title[..end].trim()
}

impl App {
    /// The song of a service under the cursor: its title and artist.
    pub(super) fn service_song_under_cursor(&mut self) -> Option<(String, String)> {
        let cursor = self.page().cursor;
        let item = self.item(cursor)?;
        if !matches!(item, Item::Hit { .. } | Item::Source { .. }) {
            return None;
        }
        candidate(&item, false).filter(|c| c.kind == Kind::Song).map(|c| (c.title, c.by))
    }

    /// The seed for a song the library may not have, and what to say when it is not the song itself. Only the
    /// library is read.
    pub(super) fn seed_for_service_song(&mut self, title: &str, by: &str) -> Result<(i64, Option<String>), String> {
        let mut library: Vec<(i64, String, String)> = Vec::new();
        let Some(reader) = self.api.reader() else { return Err(self.api.t("The library has neither this song nor its artist, so a Song Swarm has nothing to start from")) };
        for text in [format!("{by} {}", plain(title)), plain(title).to_string(), by.to_string()] {
            for row in reader.find(&text, 100).tracks {
                if row.id > 0 && !library.iter().any(|(id, ..)| *id == row.id) {
                    library.push((row.id, row.title, row.artist));
                }
            }
        }
        match resolve(title, by, &library) {
            Seed::Song(id) => Ok((id, None)),
            Seed::Artist(id) => Ok((id, Some(self.api.tf("The library does not have this song; the list starts from songs of {}", "The library does not have this song; the list starts from songs of {}", 1, &[by])))),
            Seed::Neither => Err(self.api.t("The library has neither this song nor its artist, so a Song Swarm has nothing to start from")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> Vec<(i64, String, String)> {
        vec![(1, "Out The Door I Went".into(), "John Lee Hooker".into()), (2, "Boom Boom".into(), "John Lee Hooker".into()), (3, "Boom Boom".into(), "Other Band".into())]
    }

    #[test]
    fn the_same_song_wins_then_a_song_of_the_artist_then_neither() {
        assert_eq!(resolve("Boom Boom (Album Version)", "John Lee Hooker", &library()), Seed::Song(2));
        assert_eq!(resolve("Boom Boom [Remastered]", "other band", &library()), Seed::Song(3));
        assert_eq!(resolve("Hobo Blues", "John Lee Hooker", &library()), Seed::Artist(1));
        assert_eq!(resolve("Hobo Blues", "Lightnin' Hopkins", &library()), Seed::Neither);
        assert_eq!(resolve("Boom Boom", "", &library()), Seed::Neither);
    }
}
