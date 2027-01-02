//! Playlist files: `:playlist import FILE`, `--import-playlist FILE` and
//! `:playlist export FILE`.
//!
//! What a file names and which song of the library is meant is decided in
//! `chilpa_chiltuipa_playlists::m3u`; this file reads the file, asks the disk
//! and the library, and makes the playlist through `chilpa-api`. The export is
//! Chilpa's own (`export_list`).
//!
//! Invariants:
//! - The file, the disk and the library are read on a thread of their own with
//!   a read-only connection; the playlist is made here, with the next tick.
//! - A song is looked for by its path in the library first, which asks no
//!   disk; then on the disk, as a regular file that Chilpa can play; then by
//!   what the file says of it. An address in the file is never contacted.
//! - The library keeps the row of a song that is gone from its place. Such a
//!   row, or one of a source that is off or away, is never an answer by path;
//!   by words, a song that plays now goes before one that is only away.
//! - Every song of the file that is not found is named in the report, and so
//!   is the number of repeats that Chilpa did not take.
//! - An import makes a new playlist and changes none that is there. An export
//!   writes over a file, or into a music folder of the library, only for
//!   `export!`, and only to a name that ends like a playlist file.

use super::{App, Sheet};
use chilpa_api::{Chilpa, CollectionQueueAction, Reader};
use chilpa_chiltuipa_open::{check_path_text, looks_like_link, plain, unquote, MAX_NOTICE};
use chilpa_chiltuipa_playlists::m3u::{self, ListError, Place};
use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// The kinds of file Chilpa opens by their ending (`chilpa-api`'s own list is private), without disc images.
const AUDIO: [&str; 14] = ["flac", "wav", "aiff", "aif", "m4a", "mp4", "alac", "aac", "mp3", "ogg", "oga", "opus", "dsf", "dff"];
/// How many answers of the library's search are looked at for one song.
const ANSWERS: usize = 50;

/// A song of the file that was found: its number in the library (0: a file the library does not have) and its path.
pub struct Found {
    id: i64,
    path: String,
}

/// A song of the file that was not found: its place in the file, from 1, and what the file calls it.
struct Lost {
    number: usize,
    shown: String,
    address: bool,
}

/// What a playlist file led to.
pub struct Import {
    name: String,
    songs: Vec<Found>,
    lost: Vec<Lost>,
}

/// An import on its way.
pub(super) type Importing = Receiver<Result<Import, String>>;

fn list_error(why: ListError) -> String {
    match why {
        ListError::TooLarge => chilpa_i18n::t("That playlist file is too large"),
        ListError::TooMany => chilpa_i18n::t("That playlist file has more than 10,000 songs"),
        ListError::NotText => chilpa_i18n::t("That is not a playlist file"),
        ListError::Empty => chilpa_i18n::t("That playlist file names no songs"),
    }
}

/// The bytes of the file, never more than one over the limit. A pipe or a device is not read.
fn bytes_of(path: &Path) -> Result<Vec<u8>, String> {
    let unread = |why: std::io::Error| chilpa_i18n::t_args("The playlist file could not be read: {}", &[&why.to_string()]);
    let is_list = path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("m3u") || e.eq_ignore_ascii_case("m3u8"));
    if !std::fs::metadata(path).map_err(unread)?.is_file() || !is_list {
        return Err(chilpa_i18n::t("Only .m3u and .m3u8 files can be imported"));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).map_err(unread)?.take(m3u::MAX_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(unread)?;
    Ok(bytes)
}

/// The songs of the library with these paths that are there and can be played.
fn known(reader: &Reader, paths: &[String]) -> HashMap<String, i64> {
    // Chilpa reads only playable songs for a queue; of the action nothing but "all, in order" counts here.
    let all = CollectionQueueAction::new(String::new(), false, 0, String::new());
    let ids = reader.catalog_facts(paths).unwrap_or_default().into_keys().filter(|id| *id > 0);
    ids.filter_map(|id| reader.collection_track_paths(&[id], &all).pop().map(|path| (path, id))).collect()
}

/// Looks on the disk for a path the library does not know as it is written: the library may have it under its real
/// path, and a file it does not have at all is taken as it is.
fn on_disk(reader: &Reader, path: &Path) -> Option<Found> {
    if !path.is_file() {
        return None;
    }
    let real = crate::platform::real_path(path).ok()?.to_str()?.to_string();
    if let Some((path, id)) = known(reader, &[real]).into_iter().next() {
        return Some(Found { id, path });
    }
    let audio = path.extension().and_then(|e| e.to_str()).is_some_and(|e| AUDIO.contains(&e.to_ascii_lowercase().as_str()));
    audio.then(|| path.to_str().map(|path| Found { id: 0, path: path.to_string() })).flatten()
}

/// Asks the library for a song by what the file says of it.
fn by_words(reader: &Reader, entry: &m3u::Entry) -> Option<Found> {
    m3u::asks(entry).iter().find_map(|ask| {
        let (here, away): (Vec<_>, Vec<_>) = reader.find(&ask.words(), ANSWERS).tracks.into_iter().partition(|row| row.available);
        [here, away].into_iter().find_map(|mut rows| {
            let songs: Vec<m3u::Song> = rows
                .iter()
                .map(|row| m3u::Song { title: row.title.clone(), artist: row.artist.clone(), album: row.album.clone(), seconds: (row.duration_ms + 500) / 1000 })
                .collect();
            let row = rows.swap_remove(m3u::best(ask, entry.seconds, &songs)?);
            Some(Found { id: row.id, path: row.path })
        })
    })
}

/// Reads a playlist file and looks for its songs. Slow: it asks the disk and the library.
pub fn read_file(path: &Path, reader: &Reader) -> Result<Import, String> {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let list = m3u::read(&bytes_of(&path)?).map_err(list_error)?;
    let base = path.parent().unwrap_or(Path::new(""));
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let name = m3u::list_name(&list.name, &stem).unwrap_or_else(|| chilpa_i18n::t("Playlist"));
    let ways: Vec<Vec<PathBuf>> = list
        .entries
        .iter()
        .map(|entry| match &entry.place {
            Place::Files(ways) => ways.iter().map(|way| m3u::from_folder(base, way)).collect(),
            Place::Address => Vec::new(),
        })
        .collect();
    let paths: Vec<String> = ways.iter().flatten().filter_map(|way| way.to_str().map(str::to_string)).collect();
    let library = known(reader, &paths);
    let mut import = Import { name, songs: Vec::new(), lost: Vec::new() };
    for (at, (entry, ways)) in list.entries.iter().zip(&ways).enumerate() {
        let in_library = ways.iter().filter_map(|way| way.to_str()).find_map(|way| library.get(way).map(|id| Found { id: *id, path: way.to_string() }));
        match in_library.or_else(|| ways.iter().find_map(|way| on_disk(reader, way))).or_else(|| by_words(reader, entry)) {
            Some(song) => import.songs.push(song),
            None => import.lost.push(Lost { number: at + 1, shown: entry.shown.clone(), address: entry.place == Place::Address }),
        }
    }
    Ok(import)
}

impl Import {
    /// Makes the playlist. Its number (none when no song was found, and then nothing is made) and the sentence about it.
    pub fn keep(&self, api: &mut Chilpa) -> Result<(Option<i64>, String), String> {
        if self.songs.is_empty() {
            return Ok((None, chilpa_i18n::t_args("None of the songs of {} was found, so no playlist was made", &[&self.name])));
        }
        let taken: Vec<String> = api.local_playlists().into_iter().map(|playlist| playlist.name).collect();
        let name = m3u::free_name(&self.name, &taken);
        let Some(id) = api.create_playlist(&name) else { return Err(chilpa_i18n::t("The playlist was not made")) };
        // By number a song may stand in it twice. Files the library does not have go in by path, all in one call that
        // keeps their order, and there Chilpa leaves repeats out: they are counted below.
        let mut added = 0;
        if self.songs.iter().all(|song| song.id > 0) {
            let ids: Vec<i64> = self.songs.iter().map(|song| song.id).collect();
            added = api.add_track_ids_again(id, &ids).added;
        }
        if added == 0 {
            let paths: Vec<String> = self.songs.iter().map(|song| song.path.clone()).collect();
            added = api.add_to_playlist(id, &paths);
        }
        if added == 0 {
            api.delete_playlist(id);
            return Err(chilpa_i18n::t("The playlist was not made"));
        }
        let (found, total) = (self.songs.len(), self.songs.len() + self.lost.len());
        let mut said = crate::lang::tf("Imported {}: {} of {} song found", "Imported {}: {} of {} songs found", total as i64, &[&name, &found.to_string(), &total.to_string()]);
        let repeats = found.saturating_sub(added);
        if repeats > 0 {
            said = format!("{said}; {}", crate::lang::tf("{} repeat was left out", "{} repeats were left out", repeats as i64, &[&repeats.to_string()]));
        }
        Ok((Some(id), said))
    }

    /// The heading of the songs that were not found; nothing when all were.
    pub fn lost_title(&self) -> Option<String> {
        let lost = self.lost.len();
        (lost > 0).then(|| chilpa_i18n::tf("{} song was not found", "{} songs were not found", lost as i64, &[&lost.to_string()]))
    }

    /// Each song that was not found: its place in the file and what the file calls it.
    pub fn lost_lines(&self) -> Vec<(String, String)> {
        self.lost
            .iter()
            .map(|lost| {
                let shown = plain(&lost.shown, MAX_NOTICE);
                (lost.number.to_string(), if lost.address { format!("{shown} · {}", crate::lang::t("an address, not opened")) } else { shown })
            })
            .collect()
    }
}

/// The path that was typed for a playlist file. The disk is not asked.
fn typed_path(typed: &str) -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let text = unquote(typed, home.as_deref());
    if looks_like_link(&text) {
        return Err(chilpa_i18n::t("Only files on this computer can be imported or exported, not an address"));
    }
    check_path_text(&text).map_err(|why| why.to_string())?;
    Ok(PathBuf::from(text))
}

impl App {
    /// `:playlist import FILE`.
    pub(super) fn import_playlist(&mut self, typed: &str) -> Result<(), String> {
        if self.importing.is_some() {
            return Err(self.api.t("Still reading the last playlist file"));
        }
        let path = typed_path(typed)?;
        // A worker of its own: a long list or a slow disk holds up no page.
        let Some(worker) = self.api.query_worker() else { return Err(self.api.t("The library cannot be read")) };
        let (tell, told) = channel();
        worker.submit_checked(move |reader| {
            let _ = tell.send(match reader {
                Ok(reader) => read_file(&path, reader),
                Err(_) => Err(chilpa_i18n::t("The library cannot be read")),
            });
        });
        self.importing = Some(told);
        self.notice = self.api.t("Reading the playlist file");
        Ok(())
    }

    /// Makes the playlist of an import that has come back, unless the listener is typing or reads something that lies
    /// over the page: it waits until that is done. True when something drawn changed.
    pub(super) fn import_tick(&mut self) -> bool {
        let Some(told) = &self.importing else { return false };
        if self.busy_typing() || self.page_over() || self.sheet.is_some() || self.menu.is_some() || self.boss.is_some() {
            return false;
        }
        let read = match told.try_recv() {
            Ok(read) => read,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(self.api.t("The playlist was not made")),
        };
        self.importing = None;
        match read.and_then(|import| import.keep(&mut self.api).map(|kept| (import, kept))) {
            Ok((import, (id, said))) => {
                self.refresh_playlists(id);
                self.notice = plain(&said, MAX_NOTICE);
                if let Some(title) = import.lost_title() {
                    self.sheet = Some(Sheet { title, lines: import.lost_lines(), top: 0, mark: None });
                }
            }
            Err(why) => self.notice = plain(&why, MAX_NOTICE),
        }
        true
    }

    /// `:playlist export FILE`; `anyway` is `export!`.
    pub(super) fn export_playlist(&mut self, typed: &str, anyway: bool) -> Result<(), String> {
        let Some((id, _)) = self.selected_playlist() else {
            return Err(self.api.t("Open a playlist, or put the cursor on one, to export it"));
        };
        if id < 0 {
            // A plugin's: none of its songs is a file, so Chilpa would write another format than the name says.
            return Err(self.api.t("The songs of that playlist are not files, so it cannot be exported"));
        }
        let path = typed_path(typed)?;
        let path = m3u::export_file(std::path::absolute(&path).unwrap_or(path));
        if !anyway {
            if path.symlink_metadata().is_ok() {
                return Err(self.api.t("That file is there already; :playlist export! FILE writes over it"));
            }
            if self.in_music_folder(&path) {
                return Err(self.api.t("That is a music folder of the library; :playlist export! FILE writes there"));
            }
        }
        let done = self.api.export_list(id, &path, false);
        if !done.error.is_empty() {
            return Err(plain(&done.error, MAX_NOTICE));
        }
        let mut said = crate::lang::tf("Exported {} song to {}", "Exported {} songs to {}", done.written as i64, &[&done.written.to_string(), &path.to_string_lossy()]);
        if done.left_out > 0 {
            let left = done.left_out;
            said = format!("{}; {said}", crate::lang::tf("{} song is no file on this computer and was left out", "{} songs are no files on this computer and were left out", left as i64, &[&left.to_string()]));
        }
        self.notice = plain(&said, MAX_NOTICE);
        Ok(())
    }

    /// Whether a new file at `path` would lie in a folder the library reads.
    fn in_music_folder(&mut self, path: &Path) -> bool {
        let Some(parent) = path.parent() else { return false };
        let written = m3u::from_folder(parent, "");
        let real = crate::platform::real_path(parent).ok();
        self.api.library_folders().iter().map(|folder| Path::new(&folder.path)).any(|folder| written.starts_with(folder) || real.as_ref().is_some_and(|real| real.starts_with(folder)))
    }
}
