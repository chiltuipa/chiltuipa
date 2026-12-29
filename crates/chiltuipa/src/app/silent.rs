//! The fold of silent filler tracks on a record's page (see `chilpa_chiltuipa_silent`):
//! built when the page is read, opened in place by Enter, and left out of
//! playback only when the setting says so. One rule decides all of it:
//! `chilpa_chiltuipa_silent::runs`.

use super::{App, Item, Rows};
use crate::config::Config;
use chilpa_api::navigation::Screen;
use chilpa_api::TrackRow;
use std::collections::HashSet;

/// The title and length of each item as the rule reads them; anything that
/// is not a plain track (a heading, a keyed row) ends a run.
fn songs(items: &[Item]) -> Vec<(&str, u64)> {
    items.iter().map(|item| match item {
        Item::Track { row, key } if key.is_empty() => (row.title.as_str(), row.duration_ms),
        _ => ("", u64::MAX),
    }).collect()
}

/// The items with each run of filler tracks as one `Item::Silent`.
pub(super) fn fold(items: Vec<Item>) -> Vec<Item> {
    let runs = chilpa_chiltuipa_silent::runs(&songs(&items));
    if runs.is_empty() {
        return items;
    }
    let mut out = Vec::with_capacity(items.len());
    let mut rest = items.into_iter().enumerate().peekable();
    while let Some((at, item)) = rest.next() {
        let Some(run) = runs.iter().find(|run| run.start == at) else {
            out.push(item);
            continue;
        };
        let mut rows = Vec::with_capacity(run.len());
        rows.extend(match item { Item::Track { row, .. } => Some(row), _ => None });
        while rows.len() < run.len() {
            if let Some((_, Item::Track { row, .. })) = rest.next() {
                rows.push(row);
            }
        }
        out.push(Item::Silent(rows));
    }
    out
}

/// The fold at `at` replaced by its tracks, in order.
pub(super) fn unfold(items: &mut Vec<Item>, at: usize) {
    if !matches!(items.get(at), Some(Item::Silent(_))) {
        return;
    }
    let Item::Silent(rows) = items.remove(at) else { return };
    items.splice(at..at, rows.into_iter().map(|row| Item::Track { row, key: String::new() }));
}

/// The songs a record's page queues, and where the track at `cursor` is among
/// them. The fold plays like the tracks it holds. With `skip` the tracks of a
/// run of filler are left out, except the one the listener chose.
pub(super) fn queue(items: &[Item], cursor: usize, skip: bool) -> (Vec<TrackRow>, Option<usize>) {
    let mut flat: Vec<Option<(usize, &TrackRow)>> = Vec::new();
    for (at, item) in items.iter().enumerate() {
        match item {
            Item::Track { row, .. } => flat.push(Some((at, row))),
            Item::Silent(rows) => flat.extend(rows.iter().map(|row| Some((at, row)))),
            _ => flat.push(None),
        }
    }
    let lengths: Vec<(&str, u64)> = flat.iter().map(|entry| entry.map_or(("", u64::MAX), |(_, row)| (row.title.as_str(), row.duration_ms))).collect();
    let left_out: HashSet<usize> = if skip { chilpa_chiltuipa_silent::runs(&lengths).into_iter().flatten().collect() } else { HashSet::new() };
    let mut songs: Vec<TrackRow> = Vec::new();
    let mut start = None;
    for (index, entry) in flat.iter().enumerate() {
        let Some((at, row)) = entry else { continue };
        if left_out.contains(&index) && !(*at == cursor && !matches!(items[*at], Item::Silent(_))) {
            continue;
        }
        if *at == cursor && start.is_none() {
            start = Some(songs.len());
        }
        songs.push((*row).clone());
    }
    (songs, start)
}

/// Whether a start on this screen leaves filler runs out: only on a record's page, where they are folded;
/// the joined page of a compilation (key `comp`) shows every track and so plays every track.
pub(super) fn skips_here(setting: bool, screen: Screen, key: &str) -> bool {
    setting && screen == Screen::Album && key != "comp"
}

/// `:skipsilent` applied to the settings; the caller saves them.
pub(super) fn set_skip(config: &mut Config, rest: &str) -> Result<(), String> {
    config.skip_silent = skip_word(rest)?;
    Ok(())
}

/// What `:skipsilent` was given.
fn skip_word(rest: &str) -> Result<bool, String> {
    match rest {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err("skipsilent on or skipsilent off".into()),
    }
}

impl App {
    /// Enter on the fold: its tracks take its place, the cursor on the first.
    pub(super) fn open_silent(&mut self) {
        let page = self.page();
        let cursor = page.cursor;
        if let Rows::Mixed(items) = &mut page.rows {
            unfold(items, cursor);
        }
    }

    /// `:skipsilent`, saved, with the answer said.
    pub(super) fn skip_command(&mut self, rest: &str) -> Result<(), String> {
        set_skip(&mut self.config, rest)?;
        self.config.save()?;
        self.notice = if self.config.skip_silent { self.api.t("Runs of silent tracks are left out of playback") } else { self.api.t("Silent tracks are played like all others") };
        Ok(())
    }

    /// The text of the fold: "84 silent tracks".
    pub fn silent_label(&self, rows: &[TrackRow]) -> String {
        let n = rows.len();
        self.api.tf("{} silent track", "{} silent tracks", n as i64, &[&n.to_string()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The files of the queue, which is what the checks look at.
    fn queue(items: &[Item], cursor: usize, skip: bool) -> (Vec<String>, Option<usize>) {
        let (songs, start) = super::queue(items, cursor, skip);
        (songs.into_iter().map(|row| row.path).collect(), start)
    }

    fn song(title: &str, ms: u64) -> Item {
        Item::Track { row: TrackRow { id: 0, path: format!("/{title}-{ms}"), position: String::new(), root_work_id: 0, section: String::new(), title: title.into(), artist: String::new(), album: String::new(), album_id: 0, disc: 1, number: 1, duration_ms: ms, plays: 0, quality: Default::default(), bit_depth: None, artwork_path: String::new(), available: true, composer: String::new(), disc_subtitle: String::new(), work: String::new(), composer_target: String::new(), groups: None, explicit: None, ai_generated: None, credits: None }, key: String::new() }
    }
    fn quiet(n: usize) -> Vec<Item> {
        (0..n).map(|_| song("[silence]", 4_000)).collect()
    }
    fn shape(items: &[Item]) -> Vec<String> {
        items.iter().map(|item| match item {
            Item::Track { row, .. } => row.title.clone(),
            Item::Silent(rows) => format!("fold {}", rows.len()),
            Item::Heading(text) => format!("# {text}"),
            _ => "other".into(),
        }).collect()
    }
    fn page(parts: &[Vec<Item>]) -> Vec<Item> {
        parts.iter().flatten().cloned().collect()
    }

    #[test]
    fn a_run_of_exactly_three_is_one_fold() {
        let items = page(&[vec![song("One", 200_000)], quiet(3), vec![song("Hidden", 28_000)]]);
        assert_eq!(shape(&fold(items)), vec!["One", "fold 3", "Hidden"]);
    }

    #[test]
    fn eighty_four_tracks_are_one_line_and_the_hidden_song_stays() {
        let items = page(&[vec![song("One", 200_000)], quiet(84), vec![song("Hidden", 28_000)]]);
        assert_eq!(shape(&fold(items)), vec!["One", "fold 84", "Hidden"]);
    }

    #[test]
    fn a_run_of_two_stays_as_it_is() {
        let items = page(&[vec![song("One", 9_000)], quiet(2), vec![song("Two", 9_000)]]);
        assert_eq!(shape(&fold(items)), vec!["One", "[silence]", "[silence]", "Two"]);
    }

    #[test]
    fn under_ten_seconds_folds_and_ten_seconds_does_not() {
        let short = vec![song("[silence]", 9_999); 3];
        assert_eq!(shape(&fold(short)), vec!["fold 3"]);
        let long = vec![song("[silence]", 10_000); 3];
        assert_eq!(shape(&fold(long)), vec!["[silence]"; 3]);
    }

    #[test]
    fn a_long_track_a_title_or_a_heading_splits_a_run() {
        let items = page(&[quiet(3), vec![song("[silence]", 60_000)], quiet(2), vec![song("Silence", 4_000)], quiet(2), vec![Item::Heading("Disc 2".into())], quiet(1)]);
        assert_eq!(shape(&fold(items)), vec!["fold 3", "[silence]", "[silence]", "[silence]", "Silence", "[silence]", "[silence]", "# Disc 2", "[silence]"]);
    }

    #[test]
    fn a_fold_at_the_start_at_the_end_and_two_on_one_page() {
        assert_eq!(shape(&fold(page(&[quiet(3), vec![song("A", 1_000_000)]]))), vec!["fold 3", "A"]);
        assert_eq!(shape(&fold(page(&[vec![song("A", 1_000_000)], quiet(4)]))), vec!["A", "fold 4"]);
        assert_eq!(shape(&fold(page(&[quiet(3), vec![song("A", 1_000_000)], quiet(5)]))), vec!["fold 3", "A", "fold 5"]);
    }

    #[test]
    fn opening_a_fold_puts_its_tracks_back_in_order() {
        let mut items = fold(page(&[vec![song("One", 60_000)], quiet(3), vec![song("Hidden", 28_000)]]));
        unfold(&mut items, 0);
        assert_eq!(shape(&items), vec!["One", "fold 3", "Hidden"]);
        unfold(&mut items, 1);
        assert_eq!(shape(&items), vec!["One", "[silence]", "[silence]", "[silence]", "Hidden"]);
        // Opened and folded again, as backing out and in reads the page again.
        assert_eq!(shape(&fold(items)), vec!["One", "fold 3", "Hidden"]);
    }

    fn named(items: &[Item]) -> Vec<String> {
        queue(items, 0, false).0
    }

    #[test]
    fn the_queue_plays_the_fold_unless_asked_to_skip() {
        let items = fold(page(&[vec![song("One", 60_000)], quiet(3), vec![song("Hidden", 28_000)]]));
        let all = vec!["/One-60000", "/[silence]-4000", "/[silence]-4000", "/[silence]-4000", "/Hidden-28000"];
        assert_eq!(named(&items), all);
        assert_eq!(queue(&items, 2, false), (all.iter().map(|s| s.to_string()).collect(), Some(4)));
        assert_eq!(queue(&items, 2, true), (vec!["/One-60000".to_string(), "/Hidden-28000".to_string()], Some(1)));
        assert_eq!(queue(&items, 0, true).1, Some(0));
    }

    #[test]
    fn skipping_leaves_a_run_of_two_and_the_chosen_track_alone() {
        let two = page(&[vec![song("One", 60_000)], quiet(2), vec![song("Two", 60_000)]]);
        assert_eq!(queue(&two, 3, true).0.len(), 4);
        let opened = page(&[vec![song("One", 60_000)], quiet(3), vec![song("Hidden", 28_000)]]);
        // On one of the silent tracks itself: that one plays, its neighbours do not.
        assert_eq!(queue(&opened, 2, true), (vec!["/One-60000".to_string(), "/[silence]-4000".to_string(), "/Hidden-28000".to_string()], Some(1)));
    }

    #[test]
    fn the_setting_takes_on_and_off_and_refuses_the_rest() {
        assert_eq!(skip_word("on"), Ok(true));
        assert_eq!(skip_word("off"), Ok(false));
        for bad in ["", "ON", "yes", "1", "on off"] {
            assert_eq!(skip_word(bad), Err("skipsilent on or skipsilent off".to_string()), "{bad:?}");
        }
    }

    #[test]
    fn only_a_records_page_skips() {
        assert!(skips_here(true, Screen::Album, ""));
        assert!(!skips_here(true, Screen::Search, ""));
        assert!(!skips_here(true, Screen::Albums, ""));
        assert!(!skips_here(false, Screen::Album, ""));
        assert!(!skips_here(true, Screen::Album, "comp"), "the joined page of a compilation has no fold");
    }

    #[test]
    fn the_command_sets_the_setting_or_refuses() {
        let mut config = Config::default();
        assert_eq!(set_skip(&mut config, "on"), Ok(()));
        assert!(config.skip_silent);
        assert_eq!(set_skip(&mut config, "off"), Ok(()));
        assert!(!config.skip_silent);
        config.skip_silent = true;
        assert_eq!(set_skip(&mut config, "maybe"), Err("skipsilent on or skipsilent off".to_string()));
        assert!(config.skip_silent, "a refused word leaves the setting as it was");
    }
}
