//! A name for a song whose title tag is there but says nothing.
//!
//! Chilpa names a song without a title tag after its file. A tag that is empty, or holds only spaces, counts as a
//! title there, and the song would be a row without a name: nothing to read, nothing for a screen reader to say.
//! Here such a song has the name of its file too. No tag is written and nothing is kept.

use crate::app::Item;
use std::path::Path;

/// Whether nothing of `title` can be seen: empty, or only spaces, control characters and characters that draw nothing.
pub fn is_blank(title: &str) -> bool {
    title.chars().all(|c| c.is_whitespace() || c.is_control() || crate::ui::is_format(c))
}

/// The name for the song at `path` when `title` is blank: its file without the ending. `None` when the title says
/// something, and for a song that is no file of this computer (a server's or a plugin's), whose path is no name.
pub fn instead(title: &str, path: &str) -> Option<String> {
    let file = Path::new(path);
    if !is_blank(title) || !file.is_absolute() {
        return None;
    }
    file.file_stem().map(|name| name.to_string_lossy().into_owned()).filter(|name| !is_blank(name))
}

/// The same row, with a name.
pub fn named(mut item: Item) -> Item {
    if let Item::Track { row, .. } | Item::Pick { row, .. } = &mut item {
        if let Some(name) = instead(&row.title, &row.path) {
            row.title = name;
        }
    }
    item
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A path of this computer: Windows wants a drive in it.
    fn here(name: &str) -> String {
        std::env::temp_dir().join(name).to_string_lossy().into_owned()
    }

    #[test]
    fn a_blank_title_gives_way_to_the_name_of_the_file() {
        for title in ["", "   ", "\u{a0}\t", "\u{7}", "\u{202e}\u{200b}"] {
            assert_eq!(instead(title, &here("Late Train.flac")).as_deref(), Some("Late Train"), "{title:?}");
        }
    }

    #[test]
    fn a_title_that_says_something_stays() {
        for title in ["Dew", " Dew ", "?", "...", "夜", "\u{202e}abc"] {
            assert_eq!(instead(title, &here("Late Train.flac")), None, "{title:?}");
        }
    }

    #[test]
    fn a_song_that_is_no_file_here_gets_no_name_from_its_path() {
        for path in ["", "remote:12:ab/cd", "player:7", "https://example.org/a.flac", "a.flac"] {
            assert_eq!(instead("", path), None, "{path:?}");
        }
        assert_eq!(instead("", &here(" .flac")), None, "a file without a name helps nobody");
    }
}
