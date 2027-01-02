//! Signs for the pages, the Discover heading, the Song Swarm menu entry, and
//! the player bar (#333).
//!
//! One table holds every sign so none of them enters a translated text. Every
//! sign is two cells wide by itself and needs no variation selector, so nothing
//! shifts in terminals that count width by Unicode rules.

use chilpa_api::navigation::Screen;
use unicode_width::UnicodeWidthStr;

/// A page or place that carries a sign when icons are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageIcon {
    Home,
    Albums,
    Artists,
    Tracks,
    Playlists,
    Radio,
    Search,
    SongSwarm,
    Discover,
    Lyrics,
    Outputs,
    Servers,
    Plugins,
    Blacklist,
    Dj,
}

/// The single table of signs. Every entry is two cells wide and has no variation selector.
pub const TABLE: [(PageIcon, &str); 15] = [
    (PageIcon::Home, "\u{1F3E0}"),      // house
    (PageIcon::Albums, "\u{1F4BF}"),    // optical disc
    (PageIcon::Artists, "\u{1F3A4}"),   // microphone
    (PageIcon::Tracks, "\u{1F3B5}"),    // musical note
    (PageIcon::Playlists, "\u{1F4CB}"), // clipboard
    (PageIcon::Radio, "\u{1F4FB}"),     // radio
    (PageIcon::Search, "\u{1F50D}"),    // magnifying glass
    (PageIcon::SongSwarm, "\u{1F41D}"), // honeybee
    (PageIcon::Discover, "\u{1F9ED}"),  // compass
    (PageIcon::Lyrics, "\u{1F4DD}"),    // memo
    (PageIcon::Outputs, "\u{1F50A}"),   // speaker high volume
    (PageIcon::Servers, "\u{1F4E1}"),   // satellite antenna
    (PageIcon::Plugins, "\u{1F9E9}"),   // puzzle piece
    (PageIcon::Blacklist, "\u{1F6AB}"), // prohibited
    (PageIcon::Dj, "\u{1F3A7}"),        // headphone
];

/// The sign for `page`.
pub fn sign(page: PageIcon) -> &'static str {
    TABLE.iter().find(|(p, _)| *p == page).map_or("", |(_, s)| *s)
}

/// The page icon for a tab route's screen, or `None` for pages without one.
pub fn for_screen(screen: Screen, is_mix: bool) -> Option<PageIcon> {
    if is_mix {
        return Some(PageIcon::SongSwarm);
    }
    match screen {
        Screen::Home => Some(PageIcon::Home),
        Screen::Albums => Some(PageIcon::Albums),
        Screen::Artists => Some(PageIcon::Artists),
        Screen::Tracks => Some(PageIcon::Tracks),
        Screen::PlaylistManager | Screen::Playlist | Screen::SmartPlaylist => Some(PageIcon::Playlists),
        Screen::Search => Some(PageIcon::Search),
        _ => None,
    }
}

/// Returns `"{sign} {name}"` when `shown` is true and it fits in `room` columns,
/// otherwise `name` unchanged so the sign disappears before a word is cut.
pub fn prefix_if_fits(page: PageIcon, shown: bool, name: &str, room: usize) -> String {
    if !shown {
        return name.to_string();
    }
    let s = sign(page);
    if !s.is_empty() && s.width() + 1 + name.width() <= room {
        format!("{s} {name}")
    } else {
        name.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_sign_is_two_cells_wide_unique_and_has_no_variation_selector() {
        let mut seen = HashSet::new();
        for (page, s) in TABLE {
            assert_eq!(s.width(), 2, "{page:?} ({s:?}) is not two cells wide");
            assert!(!s.contains('\u{FE0F}') && !s.contains('\u{FE0E}'), "{page:?} ({s:?}) has a variation selector");
            assert_eq!(s.chars().count(), 1, "{page:?} ({s:?}) should be a single code point");
            assert!(seen.insert(s), "duplicate sign for {page:?}");
        }
    }

    #[test]
    fn prefix_drops_the_sign_when_off_or_too_narrow() {
        assert_eq!(prefix_if_fits(PageIcon::Home, false, "Home", 20), "Home");
        assert_eq!(prefix_if_fits(PageIcon::Home, true, "Home", 7), "\u{1F3E0} Home");
        assert_eq!(prefix_if_fits(PageIcon::Home, true, "Home", 6), "Home");
        assert_eq!(prefix_if_fits(PageIcon::Discover, true, "Discover", 11), "\u{1F9ED} Discover");
        assert_eq!(prefix_if_fits(PageIcon::Discover, true, "Discover", 10), "Discover");
    }

    #[test]
    fn screen_mapping_covers_tabs_and_song_swarm() {
        assert_eq!(for_screen(Screen::Home, false), Some(PageIcon::Home));
        assert_eq!(for_screen(Screen::Albums, false), Some(PageIcon::Albums));
        assert_eq!(for_screen(Screen::Artists, false), Some(PageIcon::Artists));
        assert_eq!(for_screen(Screen::Tracks, false), Some(PageIcon::Tracks));
        assert_eq!(for_screen(Screen::PlaylistManager, false), Some(PageIcon::Playlists));
        assert_eq!(for_screen(Screen::Playlist, false), Some(PageIcon::Playlists));
        assert_eq!(for_screen(Screen::SmartPlaylist, false), Some(PageIcon::Playlists));
        assert_eq!(for_screen(Screen::Search, false), Some(PageIcon::Search));
        assert_eq!(for_screen(Screen::Source, true), Some(PageIcon::SongSwarm));
        assert_eq!(for_screen(Screen::Album, false), None);
        assert_eq!(for_screen(Screen::Artist, false), None);
    }
}
