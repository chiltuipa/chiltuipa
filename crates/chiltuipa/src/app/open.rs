//! Opening what comes from outside: files and folders given on the command line or to `:open`, and
//! music links.
//!
//! Files are checked and read away from the window (`chilpa_chiltuipa_open::check_paths`, then
//! `chilpa_api::open_media::read`) and come back through a channel with the next tick; nothing is
//! imported or written. A link is resolved by the facade on its own thread and looked at on each
//! tick until it leads somewhere or fails. The text is checked by `chilpa-chiltuipa-open` first, and every
//! text of outside origin that reaches the notice line goes through `chilpa_chiltuipa_open::plain`.
//!
//! Invariants: at most one reader runs at a time (a request while one runs is refused with a
//! sentence); the open media is shown on the page `Screen::OpenMedia`, whose rows are the facade's.

use super::{playlist_files, route, App, Rows, Sheet};
use chilpa_api::navigation::Screen;
use chilpa_api::{open_media, Leads};
use chilpa_chiltuipa_open::{plain, OpenError, Target, MAX_NOTICE, MAX_TRACKS};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

/// What was opened, and the page that names what a playlist file has and this computer has not.
type Read = Result<(open_media::OpenedMedia, Option<Sheet>), String>;

/// What `open.rs` keeps between ticks.
pub(super) struct Opening {
    tell: Sender<Read>,
    told: Receiver<Read>,
    /// A reader thread has not answered yet.
    reading: bool,
    /// What is being read is a playlist file: its report does not come over something that lies over the page.
    list: bool,
    /// A link is being resolved.
    link: bool,
    /// What the start had to say (the volume was set), kept in front of the answer to what was given on the command line.
    first: String,
}

impl Default for Opening {
    fn default() -> Self {
        let (tell, told) = channel();
        Opening { tell, told, reading: false, list: false, link: false, first: String::new() }
    }
}

fn too_many() -> String {
    chilpa_i18n::t_args("Not opened: that is more than {} tracks; open a smaller folder", &[&MAX_TRACKS.to_string()])
}

fn link_failed(why: &str) -> String {
    chilpa_i18n::t_args("The link could not be opened: {}", &[why])
}

impl App {
    pub fn opening_busy(&self) -> bool {
        self.opening.reading || self.opening.link
    }

    /// What was given on the command line. A sentence the start already said stays in front of the answer.
    pub fn open_given(&mut self, given: &Target) {
        self.opening.first = std::mem::take(&mut self.notice);
        match given {
            Target::Paths(paths) => self.open_paths(paths),
            Target::Link(link) => self.open_link(link),
        }
        self.first_words();
    }

    /// Puts the kept sentence of the start in front of the notice.
    fn first_words(&mut self) {
        if !self.opening.first.is_empty() {
            self.notice = format!("{}. {}", self.opening.first.trim_end_matches('.'), self.notice);
        }
    }

    /// `:open PATH-OR-LINK`. The text is looked at here; the disk is asked on the reader's thread.
    pub(super) fn open_typed(&mut self, typed: &str) -> Result<(), String> {
        if typed.is_empty() {
            return Err("open needs a file, a folder or a link, for example :open ~/Music/Album".into());
        }
        let home = std::env::var_os("HOME").map(PathBuf::from);
        match chilpa_chiltuipa_open::lexical(typed, home.as_deref()).map_err(|why| why.to_string())? {
            Target::Paths(paths) => self.open_paths(&paths),
            Target::Link(link) => self.open_link(&link),
        }
        Ok(())
    }

    /// Files and folders: checked and read in the background, shown when they are read.
    pub fn open_paths(&mut self, paths: &[PathBuf]) {
        // A result that waits behind a typed line is an answered reader; the newer request takes its place.
        if self.opening.told.try_recv().is_ok() {
            self.opening.reading = false;
        }
        if self.opening.reading {
            self.notice = OpenError::Busy.to_string();
            return;
        }
        self.api.close_link();
        self.opening.link = false;
        let (tell, paths) = (self.opening.tell.clone(), paths.to_vec());
        self.opening.list = matches!(paths.as_slice(), [one] if playlist_files::is_list(one));
        if self.opening.list {
            self.open_list_file(tell, paths);
            return;
        }
        self.notice = "Reading what was opened".into();
        let started = std::thread::Builder::new().name("chiltuipa-open".into()).spawn(move || {
            let texts: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
            let _ = tell.send(match chilpa_chiltuipa_open::check_paths(&texts) {
                Err(why) => Err(why.to_string()),
                Ok(paths) => open_media::read("launch", &chilpa_chiltuipa_open::launch_text(&paths)).map(|media| (media, None)),
            });
        });
        match started {
            Ok(_) => self.opening.reading = true,
            Err(_) => self.notice = "That could not be opened".into(),
        }
    }

    /// A playlist file, of which the library is asked too.
    fn open_list_file(&mut self, tell: Sender<Read>, paths: Vec<PathBuf>) {
        let Some(worker) = self.api.query_worker() else {
            self.notice = self.api.t("The library cannot be read");
            return;
        };
        self.opening.reading = worker.submit_checked(move |reader| {
            let _ = tell.send(match (reader, paths.as_slice()) {
                (Ok(reader), [list]) => playlist_files::open_list(list, reader),
                _ => Err(chilpa_i18n::t("The library cannot be read")),
            });
        });
        self.notice = if self.opening.reading { self.api.t("Reading the playlist file") } else { self.api.t("The library cannot be read") };
    }

    pub fn open_link(&mut self, link: &str) {
        self.api.open_link(link);
        self.opening.link = true;
        self.notice = "Looking for that link".into();
    }

    /// Takes what came back, unless the listener is typing or answering something: it waits until that is done. True when something drawn changed.
    pub(super) fn open_tick(&mut self) -> bool {
        if self.busy_typing() || (self.opening.list && (self.page_over() || self.sheet.is_some() || self.menu.is_some() || self.boss.is_some())) {
            return false;
        }
        let mut changed = false;
        while let Ok(read) = self.opening.told.try_recv() {
            self.opening.reading = false;
            self.opening.list = false;
            changed = true;
            match read {
                Ok((media, _)) if media.tracks.len() > MAX_TRACKS => {
                    self.notice = too_many();
                }
                Ok((media, report)) => {
                    // One file is named by its track, not by the record its tags speak of.
                    let title = match media.tracks.as_slice() {
                        [one] => plain(&one.title, MAX_NOTICE),
                        _ => plain(&media.title, MAX_NOTICE),
                    };
                    self.notice = match media.tracks.len() {
                        1 => format!("Opened {title}, one track"),
                        tracks => format!("Opened {title}, {tracks} tracks"),
                    };
                    if let Some(report) = &report {
                        self.notice = format!("{}; {}", self.notice, report.title);
                    }
                    if self.open_queue(media) {
                        self.show_media();
                    }
                    self.sheet = report.or(self.sheet.take());
                }
                Err(why) => self.notice = plain(&why, MAX_NOTICE),
            }
        }
        if self.opening.link {
            changed |= self.link_tick();
        }
        if changed {
            self.first_words();
            self.opening.first.clear();
        }
        changed
    }

    /// The page of the media open now, read again if it was open already. Only the page changes:
    /// what plays goes on.
    fn show_media(&mut self) {
        let at = route(Screen::OpenMedia, 0, "");
        if self.tabs.current().screen == Screen::OpenMedia {
            self.leave_page();
            self.queue = None;
            let visit = self.tabs.visit();
            self.pages.insert(visit, Default::default());
            self.read_page(visit, at);
        } else {
            self.go(at);
        }
    }

    pub(super) fn media_items(&self) -> Rows {
        let (entries, keys) = self.api.media_rows("");
        Rows::Mixed(entries.into_iter().zip(keys).map(|(entry, key)| super::playback::item(entry, key)).collect())
    }

    fn link_tick(&mut self) -> bool {
        let state: Value = serde_json::from_str(&self.api.open_link_state()).unwrap_or_default();
        if state["resolving"].as_bool().unwrap_or(false) {
            return false;
        }
        self.opening.link = false;
        let words = |v: &Value| plain(v.as_str().unwrap_or_default(), MAX_NOTICE);
        if !words(&state["error"]).is_empty() {
            self.notice = link_failed(&words(&state["error"]));
            self.api.close_link();
            return true;
        }
        let choices = state["choices"].as_array().cloned().unwrap_or_default();
        let lead = if choices.is_empty() {
            if state["playlist"].as_bool().unwrap_or(false) {
                self.notice = "That link is a playlist; the playlist importer is not in the console version".into();
                self.api.close_link();
                return true;
            }
            self.api.take_open_link()
        } else {
            self.notice = format!("{} places have it; opened the first, {}", choices.len(), words(&choices[0]["title"]));
            self.api.choose_open_link(0)
        };
        match lead {
            Some(Leads::Screen("album" | "playlist", id) | Leads::Tab("album" | "playlist", id)) => self.go(route(Screen::Album, id, "")),
            Some(Leads::Artist(name)) => self.go(route(Screen::Artist, 0, &name)),
            Some(Leads::Source(line)) => {
                self.notice = format!("That link leads to {}, which has no page in the console version", plain(&line, MAX_NOTICE));
            }
            _ => self.notice = "Nothing was found at that link".into(),
        }
        self.api.close_link();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_not_opened_is_said_so() {
        assert_eq!(too_many(), "Not opened: that is more than 20000 tracks; open a smaller folder");
        assert_eq!(link_failed("Cannot read this link"), "The link could not be opened: Cannot read this link");
    }
}
