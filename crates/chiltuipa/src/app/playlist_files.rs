//! Playlist files: `:playlist import FILE`, `--import-playlist FILE`, `:open`
//! of a playlist file, and `:playlist export FILE`.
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
//! - An import makes a new playlist and changes none that is there, but for
//!   `import!`: that one gives the local playlist of the file's name the songs
//!   of the file, as one edit that `u` takes back. It changes nothing when no
//!   song was found or when more than one playlist has the name.
//! - Of a folder only the playlist files right in it are read, and no more
//!   than [`MAX_FILES`] files and the size of one large file together.
//! - A playlist file that is opened is played in its order and kept nowhere.
//! - An export writes over a file, or into a music folder of the library, only
//!   for `export!`, and only to a name that ends like a playlist file.

use super::playlist_edit::writes_too_much;
use super::{App, Sheet};
use chilpa_api::open_media::{self, OpenedMedia};
use chilpa_api::{Chilpa, CollectionQueueAction, Reader, TrackRow};
use chilpa_chiltuipa_open::{check_path_text, check_paths, launch_text, looks_like_link, plain, unquote, MAX_NOTICE};
use chilpa_chiltuipa_playlists::m3u::{self, ListError, Place};
use chilpa_chiltuipa_playlists::{Change, Marks, Song};
use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// The kinds of file Chilpa opens by their ending (`chilpa-api`'s own list is private), without disc images.
const AUDIO: [&str; 14] = ["flac", "wav", "aiff", "aif", "m4a", "mp4", "alac", "aac", "mp3", "ogg", "oga", "opus", "dsf", "dff"];
/// How many answers of the library's search are looked at for one song.
const ANSWERS: usize = 50;
/// The most playlist files one folder is read for.
pub const MAX_FILES: usize = 100;

/// A song of the file that was found: its number in the library (0: a file the library does not have) and its path.
pub struct Found {
    id: i64,
    path: String,
    /// Its place in the file, from 1, and what the file calls it.
    number: usize,
    shown: String,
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

/// What each playlist file led to, by its name.
type Imports = Vec<(String, Result<Import, String>)>;

/// An import on its way.
pub(super) struct Importing {
    told: Receiver<Result<Imports, String>>,
    /// The playlist of that name is brought up to date.
    again: bool,
}

fn list_error(why: ListError) -> String {
    match why {
        ListError::TooLarge => chilpa_i18n::t("That playlist file is too large"),
        ListError::TooMany => chilpa_i18n::t("That playlist file has more than 10,000 songs"),
        ListError::NotText => chilpa_i18n::t("That is not a playlist file"),
        ListError::Empty => chilpa_i18n::t("That playlist file names no songs"),
    }
}

fn unread(why: std::io::Error) -> String {
    chilpa_i18n::t_args("The playlist file could not be read: {}", &[&why.to_string()])
}

/// Whether the name ends like a playlist file that can be read.
pub(super) fn is_list(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("m3u") || e.eq_ignore_ascii_case("m3u8"))
}

/// The playlist files `path` stands for: itself, or those right in it when it is a folder, by name.
pub fn files_of(path: &Path) -> Result<Vec<PathBuf>, String> {
    if !path.is_dir() {
        return Ok(vec![path.to_path_buf()]);
    }
    let lists = std::fs::read_dir(path).map_err(unread)?.filter_map(|entry| Some(entry.ok()?.path())).filter(|file| is_list(file) && file.is_file());
    let mut files: Vec<PathBuf> = lists.take(MAX_FILES + 1).collect();
    if files.is_empty() {
        return Err(chilpa_i18n::t("That folder holds no .m3u or .m3u8 file"));
    }
    let bytes: u64 = files.iter().filter_map(|file| file.metadata().ok()).map(|file| file.len()).fold(0, u64::saturating_add);
    if files.len() > MAX_FILES || (files.len() > 1 && bytes > m3u::MAX_BYTES as u64) {
        return Err(chilpa_i18n::t("That folder holds too many playlist files; import them in parts"));
    }
    files.sort();
    Ok(files)
}

/// The bytes of the file, never more than one over the limit. A pipe or a device is not read.
fn bytes_of(path: &Path) -> Result<Vec<u8>, String> {
    if !std::fs::metadata(path).map_err(unread)?.is_file() || !is_list(path) {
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
fn on_disk(reader: &Reader, path: &Path) -> Option<(i64, String)> {
    if !path.is_file() {
        return None;
    }
    let real = crate::platform::real_path(path).ok()?.to_str()?.to_string();
    if let Some((path, id)) = known(reader, &[real]).into_iter().next() {
        return Some((id, path));
    }
    let audio = path.extension().and_then(|e| e.to_str()).is_some_and(|e| AUDIO.contains(&e.to_ascii_lowercase().as_str()));
    audio.then(|| path.to_str().map(|path| (0, path.to_string()))).flatten()
}

/// Asks the library for a song by what the file says of it.
fn by_words(reader: &Reader, entry: &m3u::Entry) -> Option<(i64, String)> {
    m3u::asks(entry).iter().find_map(|ask| {
        let (here, away): (Vec<_>, Vec<_>) = reader.find(&ask.words(), ANSWERS).tracks.into_iter().partition(|row| row.available);
        [here, away].into_iter().find_map(|mut rows| {
            let songs: Vec<m3u::Song> = rows
                .iter()
                .map(|row| m3u::Song { title: row.title.clone(), artist: row.artist.clone(), album: row.album.clone(), seconds: (row.duration_ms + 500) / 1000 })
                .collect();
            let row = rows.swap_remove(m3u::best(ask, entry.seconds, &songs)?);
            Some((row.id, row.path))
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
        let in_library = ways.iter().filter_map(|way| way.to_str()).find_map(|way| library.get(way).map(|id| (*id, way.to_string())));
        match in_library.or_else(|| ways.iter().find_map(|way| on_disk(reader, way))).or_else(|| by_words(reader, entry)) {
            Some((id, path)) => import.songs.push(Found { id, path, number: at + 1, shown: entry.shown.clone() }),
            None => import.lost.push(Lost { number: at + 1, shown: entry.shown.clone(), address: entry.place == Place::Address }),
        }
    }
    Ok(import)
}

/// Reads a playlist file, or each one in a folder.
fn read_all(path: &Path, reader: &Reader) -> Result<Imports, String> {
    let named = |file: &Path| plain(&file.file_name().unwrap_or_default().to_string_lossy(), MAX_NOTICE);
    Ok(files_of(path)?.iter().map(|file| (named(file), read_file(file, reader))).collect())
}

/// Reads a playlist file to be played and not kept: its songs in the order of the file, as the library shows them or as
/// their files say, and the page that names those that were not found. Slow, as [`read_file`].
pub(super) fn open_list(path: &Path, reader: &Reader) -> Result<(OpenedMedia, Option<Sheet>), String> {
    // The same places are refused as for a song that is opened.
    check_paths(&[path.to_string_lossy()]).map_err(|why| why.to_string())?;
    let mut import = read_file(path, reader)?;
    let ids: Vec<i64> = import.songs.iter().map(|song| song.id).filter(|id| *id > 0).collect::<HashSet<_>>().into_iter().collect();
    let known: HashMap<i64, TrackRow> = reader.tracks_in_order(&ids)?.into_iter().map(|row| (row.id, row)).collect();
    // One file may hold several tracks, and may stand in the list more than once.
    let mut loose: HashMap<String, Vec<TrackRow>> = HashMap::new();
    let mut tracks = Vec::new();
    for song in std::mem::take(&mut import.songs) {
        let rows: Vec<TrackRow> = if song.id > 0 {
            known.get(&song.id).cloned().into_iter().collect()
        } else {
            let read = || open_media::read("launch", &launch_text(&[PathBuf::from(&song.path)])).map(|media| media.tracks).unwrap_or_default();
            loose.entry(song.path.clone()).or_insert_with(read).clone()
        };
        if rows.is_empty() {
            // The file is there but cannot be read.
            import.lost.push(Lost { number: song.number, shown: song.shown, address: false });
        }
        tracks.extend(rows);
    }
    if tracks.is_empty() {
        return Err(chilpa_i18n::t_args("None of the songs of {} was found", &[&import.name]));
    }
    import.lost.sort_by_key(|lost| lost.number);
    let sheet = import.report();
    Ok((OpenedMedia { title: import.name, tracks, about: Vec::new() }, sheet))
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
        let (found, total) = (self.songs.len(), self.total());
        let mut said = crate::lang::tf("Imported {}: {} of {} song found", "Imported {}: {} of {} songs found", total as i64, &[&name, &found.to_string(), &total.to_string()]);
        said.push_str(&left_out(found.saturating_sub(added)));
        Ok((Some(id), said))
    }

    /// How many songs the file names.
    fn total(&self) -> usize {
        self.songs.len() + self.lost.len()
    }

    /// The page that names the songs that were not found; none when all were.
    fn report(&self) -> Option<Sheet> {
        self.lost_title().map(|title| Sheet { title, lines: self.lost_lines(), top: 0, mark: None })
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

/// How many songs of `from` are not in `to`, each counted as often as it stood there.
fn taken_out(from: &[Song], to: &[Song]) -> usize {
    let mut left: HashMap<(i64, &str), usize> = HashMap::new();
    for song in to {
        *left.entry((song.id, song.path.as_str())).or_default() += 1;
    }
    from.iter().filter(|song| left.get_mut(&(song.id, song.path.as_str())).and_then(|n| n.checked_sub(1).map(|less| *n = less)).is_none()).count()
}

/// What is said of repeats that Chilpa does not take; nothing when there are none.
fn left_out(repeats: usize) -> String {
    if repeats == 0 {
        return String::new();
    }
    format!("; {}", crate::lang::tf("{} repeat was left out", "{} repeats were left out", repeats as i64, &[&repeats.to_string()]))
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
    /// `:playlist import FILE`; `again` is `import!`.
    pub(super) fn import_playlist(&mut self, typed: &str, again: bool) -> Result<(), String> {
        if self.importing.is_some() {
            return Err(self.api.t("Still reading the last playlist file"));
        }
        let path = typed_path(typed)?;
        // A worker of its own: a long list or a slow disk holds up no page.
        let Some(worker) = self.api.query_worker() else { return Err(self.api.t("The library cannot be read")) };
        let (tell, told) = channel();
        worker.submit_checked(move |reader| {
            let _ = tell.send(match reader {
                // Each edit can be taken back only until the next playlist is edited, so a folder is not for `import!`.
                Ok(_) if again && path.is_dir() => Err(chilpa_i18n::t(":playlist import! takes one playlist file, not a folder")),
                Ok(reader) => read_all(&path, reader),
                Err(_) => Err(chilpa_i18n::t("The library cannot be read")),
            });
        });
        self.importing = Some(Importing { told, again });
        self.notice = self.api.t("Reading the playlist file");
        Ok(())
    }

    /// Makes the playlists of an import that has come back, unless the listener is typing or reads something that lies
    /// over the page: it waits until that is done. True when something drawn changed.
    pub(super) fn import_tick(&mut self) -> bool {
        let Some(Importing { told, again }) = &self.importing else { return false };
        let again = *again;
        if self.busy_typing() || self.page_over() || self.sheet.is_some() || self.menu.is_some() || self.boss.is_some() {
            return false;
        }
        let read = match told.try_recv() {
            Ok(read) => read,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(self.api.t("The playlist was not made")),
        };
        self.importing = None;
        let mut imports = match read {
            Ok(imports) => imports,
            Err(why) => {
                self.notice = plain(&why, MAX_NOTICE);
                return true;
            }
        };
        if imports.len() > 1 {
            self.keep_all(&imports);
            return true;
        }
        let Some((_, read)) = imports.pop() else { return true };
        let kept = read.and_then(|import| {
            let kept = if again { self.bring_up_to_date(&import) } else { import.keep(&mut self.api) };
            kept.map(|kept| (import, kept))
        });
        match kept {
            Ok((import, (id, said))) => {
                self.refresh_playlists(id);
                self.notice = plain(&said, MAX_NOTICE);
                self.sheet = import.report().or(self.sheet.take());
            }
            Err(why) => self.notice = plain(&why, MAX_NOTICE),
        }
        true
    }

    /// Makes the playlists of a folder, and shows what became of each file.
    fn keep_all(&mut self, imports: &[(String, Result<Import, String>)]) {
        let (mut made, mut lines) = (0, Vec::new());
        for (file, read) in imports {
            let kept = match read {
                Ok(import) => import.keep(&mut self.api),
                Err(why) => Err(why.clone()),
            };
            made += usize::from(matches!(kept, Ok((Some(_), _))));
            lines.push((file.clone(), plain(&kept.map_or_else(|why| why, |(_, said)| said), MAX_NOTICE)));
            if let Ok(import) = read {
                lines.extend(import.lost_lines());
            }
        }
        self.refresh_playlists(None);
        let total = imports.len();
        let title = crate::lang::tf("Made {} playlist from {} playlist files", "Made {} playlists from {} playlist files", made as i64, &[&made.to_string(), &total.to_string()]);
        self.notice = title.clone();
        self.sheet = Some(Sheet { title, lines, top: 0, mark: None });
    }

    /// Gives the local playlist of the import's name the songs of the file, in its order; makes it when there is none.
    /// Its number and the sentence about it, as [`Import::keep`].
    fn bring_up_to_date(&mut self, import: &Import) -> Result<(Option<i64>, String), String> {
        let mut named = self.api.local_playlists().into_iter().filter(|playlist| playlist.name == import.name).map(|playlist| playlist.id);
        let Some(id) = named.next() else { return import.keep(&mut self.api) };
        if named.next().is_some() {
            return Err(chilpa_i18n::t_args("More than one playlist is called {}; rename the others first", &[&import.name]));
        }
        if import.songs.is_empty() {
            return Ok((Some(id), chilpa_i18n::t_args("None of the songs of {} was found, so the playlist stays as it is", &[&import.name])));
        }
        // Chilpa does not take a file the library does not have a second time.
        let mut loose = HashSet::new();
        let to: Vec<Song> = import.songs.iter().filter(|song| song.id > 0 || loose.insert(&song.path)).map(|song| Song { id: song.id, path: song.path.clone() }).collect();
        let repeats = import.songs.len() - to.len();
        let from = self.songs_now(id);
        if from == to {
            return Ok((Some(id), chilpa_i18n::t_args("{} is up to date", &[&import.name]) + &left_out(repeats)));
        }
        // Each song without a number goes in and out alone, and the window waits for it.
        let alone = from.iter().chain(&to).filter(|song| song.id <= 0).count();
        if writes_too_much(alone, from.len().max(to.len())) {
            return Err(self.api.t("That playlist is too long to be brought up to date; import it as a new one"));
        }
        let wanted = to.len();
        let Some(done) = self.make_change(id, &Change::Replace { from, to }) else { return Err(self.api.t("The playlist could not be changed")) };
        let (gone, missing) = if let Change::Replace { from, to } = &done { (taken_out(from, to), wanted.saturating_sub(to.len())) } else { (0, 0) };
        self.remember_change(id, done);
        self.marked = Marks::default();
        let (found, total) = (import.songs.len(), import.total());
        let mut said = crate::lang::tf("Brought {} up to date: {} of {} song found", "Brought {} up to date: {} of {} songs found", total as i64, &[&import.name, &found.to_string(), &total.to_string()]);
        if gone > 0 {
            said = format!("{said}; {}", crate::lang::tf("{} song was taken out", "{} songs were taken out", gone as i64, &[&gone.to_string()]));
        }
        if missing > 0 {
            said = format!("{said}; {}", crate::lang::tf("{} song could not be put in", "{} songs could not be put in", missing as i64, &[&missing.to_string()]));
        }
        Ok((Some(id), said + &left_out(repeats)))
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
