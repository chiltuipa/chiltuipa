//! The library of an older Chilpa under this program (#286, #228): it is refused without a byte changed, raised after a
//! yes, and nothing of the listener's is lost, also when the upgrade is killed in the middle and run again.
//!
//! The library is one the released chiltuipa 0.2.0 wrote with Chilpa 0.1.5 (`fixtures/library-chilpa-0.1.5.sql`): songs,
//! stars, a heart, plays and a playlist; and the same one as the released chiltuipa 0.5.1 raised it to the version of
//! Chilpa 0.1.6 (`fixtures/library-chilpa-0.1.6.sql`). The real program is asked on a pseudo-terminal, as it wants one, and the
//! database is read with the `sqlite3` program. Linux only, for the pseudo-terminal calls.
#![cfg(target_os = "linux")]

mod common;

use chiltuipa::overlay::SCHEMA_WE_NEED;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const OLD: &str = include_str!("fixtures/library-chilpa-0.1.5.sql");
/// The version of that library.
const OLD_VERSION: &str = "60";
const LAST: &str = include_str!("fixtures/library-chilpa-0.1.6.sql");
const LAST_VERSION: &str = "72";

/// 4000 more songs with stars, hearts, plays and places in the playlist, so that the upgrade takes long enough to be
/// killed in the middle of it.
const MORE: &str = "BEGIN;
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 4000)
INSERT INTO tracks(source_id, external_id, title, artist, album_id, album_credit, album_title, track_number, duration_ms, present, added_at)
  SELECT 1, '/more/' || i || '.wav', 'More ' || i, 'Old Harbour', (SELECT id FROM albums WHERE title = 'Tides'), 'Old Harbour', 'Tides', i + 3, 2000, 1, 1798651119 FROM n;
INSERT INTO track_ratings(track_id, stars, revision, updated_at) SELECT id, 1 + id % 5, id, 1798651200 FROM tracks WHERE title LIKE 'More %' AND id % 3 = 0;
INSERT INTO track_favorites(track_id, added_at) SELECT id, 1798651200 FROM tracks WHERE title LIKE 'More %' AND id % 7 = 0;
INSERT INTO play_events(track_id, source_id, started_at, played_ms, duration_ms) SELECT id, 1, 1798651200 + id, 2000, 2000 FROM tracks WHERE title LIKE 'More %' AND id % 2 = 0;
INSERT INTO playlist_tracks(playlist_id, position, track_id, external_id, source_id) SELECT 1, id, id, external_id, 1 FROM tracks WHERE title LIKE 'More %' AND id % 11 = 0;
COMMIT;";

/// What a listener would miss, in columns the old and the new library both have.
const KEPT: &str = "SELECT 'song', id, external_id, title, artist, album_title, added_at FROM tracks ORDER BY id;
SELECT 'stars', track_id, stars, revision, updated_at FROM track_ratings ORDER BY track_id;
SELECT 'heart', track_id, added_at FROM track_favorites ORDER BY track_id;
SELECT 'play', id, track_id, started_at, played_ms, skipped FROM play_events ORDER BY id;
SELECT 'heard', event_id, external_id, title, artist, album FROM play_context ORDER BY event_id;
SELECT 'playlist', id, name, created_at FROM playlists ORDER BY id;
SELECT 'in playlist', playlist_id, position, track_id, external_id FROM playlist_tracks ORDER BY playlist_id, position;
SELECT 'folder', id, path FROM roots ORDER BY id;";

/// Runs `sql` with the `sqlite3` program and gives what it printed.
fn sqlite(db: &Path, sql: &str) -> String {
    let mut child = Command::new("sqlite3").arg("-batch").arg("-bail").arg(db)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().expect("the sqlite3 program is needed for this test");
    child.stdin.take().unwrap().write_all(sql.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "sqlite3 {}: {}", db.display(), String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

fn version(db: &Path) -> String {
    sqlite(db, "PRAGMA user_version;").trim().to_string()
}

/// The listener's rows, from a database that passes SQLite's own check.
fn kept(db: &Path) -> String {
    assert_eq!(sqlite(db, "PRAGMA integrity_check;").trim(), "ok", "{}", db.display());
    sqlite(db, KEPT)
}

/// The two texts are equal; a failure says the first line that is not, and not thousands of them.
fn assert_kept(before: &str, after: &str, when: &str) {
    if let Some((was, is)) = before.lines().zip(after.lines()).find(|(was, is)| was != is) {
        panic!("{when}: {was:?} is now {is:?}");
    }
    assert_eq!(before.lines().count(), after.lines().count(), "{when}: rows of the listener");
}

/// The files directly in `folder`, byte for byte.
fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path.is_file())
        .map(|path| (path.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&path).unwrap())).collect()
}

fn assert_same_files(before: &BTreeMap<String, Vec<u8>>, after: &BTreeMap<String, Vec<u8>>, when: &str) {
    assert_eq!(before.keys().collect::<Vec<_>>(), after.keys().collect::<Vec<_>>(), "{when}: the files beside the library");
    for (name, bytes) in before {
        assert!(after[name] == *bytes, "{when}: {name} was changed");
    }
}

/// A profile of its own, with the old library in it.
struct Home(PathBuf);

impl Home {
    fn new(dir: PathBuf, music: &Path, more: &str) -> Home {
        Home::with(dir, music, (OLD, OLD_VERSION), more)
    }

    fn with(dir: PathBuf, music: &Path, (library, number): (&str, &str), more: &str) -> Home {
        for folder in ["config", "data/chilpa", "cache", "state", "runtime"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.join("runtime"), std::fs::Permissions::from_mode(0o700)).unwrap();
        let home = Home(dir);
        sqlite(&home.library(), &format!("{}\n{more}", library.replace("@MUSIC@", music.to_str().unwrap())));
        assert_eq!(version(&home.library()), number);
        home
    }

    fn folder(&self) -> PathBuf {
        self.0.join("data/chilpa")
    }

    fn library(&self) -> PathBuf {
        self.folder().join("library.db")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_chiltuipa"));
        command.args(args).env("HOME", &self.0).env("TMPDIR", &self.0).env("TERM", "xterm-256color").env("LANG", "C.UTF-8")
            .env("CHILPA_DEV", "1").env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null")
            .env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY").env_remove("LC_ALL").env_remove("LANGUAGE")
            .stderr(Stdio::null());
        for (var, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache"), ("XDG_STATE_HOME", "state"), ("XDG_RUNTIME_DIR", "runtime")] {
            command.env(var, self.0.join(folder));
        }
        command
    }

    /// `chiltuipa --outputs`: it passes the same gate as the window and needs no terminal.
    fn outputs(&self) -> (Option<i32>, String) {
        let out = self.command(&["--outputs"]).stdin(Stdio::null()).output().unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// `chiltuipa --upgrade-library` on a pseudo-terminal. `answer` is typed at its question; `kill` ends the program
    /// (SIGKILL, nothing of it runs any more) that long after a file with that ending lies beside the library.
    fn upgrade(&self, answer: Option<&str>, kill: Option<(&str, Duration)>) -> (ExitStatus, String) {
        let (mut master, slave) = pty();
        let mut command = self.command(&["--upgrade-library"]);
        command.stdin(slave.try_clone().unwrap()).stdout(slave);
        let mut child = Reaped(command.spawn().unwrap());
        // The command still holds the slave; the master ends only when nobody does.
        drop(command);
        let told = reader(master.try_clone().unwrap());
        let mut said = String::new();
        if let Some(answer) = answer {
            while !said.contains("Type yes to go on") {
                match told.recv_timeout(Duration::from_secs(60)) {
                    Ok(part) => said.push_str(&part),
                    Err(why) => panic!("no question ({why}): {said}"),
                }
            }
            master.write_all(format!("{answer}\n").as_bytes()).unwrap();
        }
        if let Some((ending, after)) = kill {
            let file = self.folder().join(format!("library.db{ending}"));
            let until = Instant::now() + Duration::from_secs(60);
            while !file.exists() {
                assert!(Instant::now() < until, "{} never came", file.display());
                std::thread::sleep(Duration::from_micros(500));
            }
            std::thread::sleep(after);
            child.0.kill().unwrap();
        }
        loop {
            match told.recv_timeout(Duration::from_secs(120)) {
                Ok(part) => said.push_str(&part),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => panic!("it does not end: {said}"),
            }
        }
        (child.0.wait().unwrap(), said)
    }
}

/// A child that does not outlive a failed test.
struct Reaped(Child);

impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Master and slave of a new pseudo-terminal; neither is handed to a child by itself.
fn pty() -> (File, OwnedFd) {
    // SAFETY: the usual calls for a pseudo-terminal; the name is written into a buffer of this function, and each
    // descriptor is checked and then owned once.
    unsafe {
        let master = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC);
        assert!(master >= 0, "posix_openpt: {}", std::io::Error::last_os_error());
        assert_eq!(libc::grantpt(master), 0, "grantpt: {}", std::io::Error::last_os_error());
        assert_eq!(libc::unlockpt(master), 0, "unlockpt: {}", std::io::Error::last_os_error());
        let mut name: [libc::c_char; 128] = [0; 128];
        assert_eq!(libc::ptsname_r(master, name.as_mut_ptr(), name.len()), 0, "ptsname_r");
        let slave = libc::open(name.as_ptr(), libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC);
        assert!(slave >= 0, "open the slave: {}", std::io::Error::last_os_error());
        (File::from_raw_fd(master), OwnedFd::from_raw_fd(slave))
    }
}

/// What the program writes, read on a thread; the channel ends when nobody holds the terminal any more.
fn reader(mut master: File) -> Receiver<String> {
    let (tell, told) = channel();
    std::thread::spawn(move || {
        let mut part = [0u8; 4096];
        while let Ok(read @ 1..) = master.read(&mut part) {
            if tell.send(String::from_utf8_lossy(&part[..read]).into_owned()).is_err() {
                break;
            }
        }
    });
    told
}

/// The nine songs the old library names, as files.
fn music(home: &Home) -> BTreeMap<String, Vec<u8>> {
    let paths = sqlite(&home.library(), "SELECT external_id FROM tracks ORDER BY id;");
    paths.lines().map(|path| {
        std::fs::create_dir_all(Path::new(path).parent().unwrap()).unwrap();
        common::playable_wav(Path::new(path), &[]);
        (path.to_string(), std::fs::read(path).unwrap())
    }).collect()
}

#[test]
fn an_older_library_is_refused_and_no_changes_no_byte() {
    let room = common::room("chiltuipa-old", "refused");
    let home = Home::new(room.dir.join("home"), &room.dir.join("music"), "");
    let before = files(&home.folder());

    let (code, said) = home.outputs();
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains(&format!("library version {OLD_VERSION}")) && said.contains("chiltuipa --upgrade-library") && said.contains("Nothing was changed"), "{said}");
    assert_same_files(&before, &files(&home.folder()), "a plain start");

    let (status, said) = home.upgrade(Some("no"), None);
    assert_eq!(status.code(), Some(1), "{said}");
    assert!(said.contains("Nothing was changed."), "{said}");
    assert_same_files(&before, &files(&home.folder()), "after no");
}

#[test]
fn a_newer_library_is_refused_and_never_written_not_even_when_asked_to_upgrade() {
    let room = common::room("chiltuipa-old", "newer");
    let home = Home::new(room.dir.join("home"), &room.dir.join("music"), "");
    let newer = SCHEMA_WE_NEED + 1;
    sqlite(&home.library(), &format!("PRAGMA user_version = {newer};"));
    let before = files(&home.folder());

    let (code, said) = home.outputs();
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("from a newer Chilpa") && said.contains(&format!("library version {newer}")), "{said}");
    let (status, said) = home.upgrade(None, None);
    assert_eq!(status.code(), Some(1), "{said}");
    assert!(said.contains("from a newer Chilpa") && !said.contains("Type yes"), "{said}");
    assert_same_files(&before, &files(&home.folder()), "two starts");
}

#[test]
fn yes_raises_the_library_and_nothing_of_the_listener_is_lost() {
    let room = common::room("chiltuipa-old", "raised");
    let home = Home::new(room.dir.join("home"), &room.dir.join("music"), "");
    let songs = music(&home);
    assert_eq!(songs.len(), 9);
    let before = kept(&home.library());
    for row in ["stars|1|5|", "stars|2|3|", "heart|1|", "playlist|1|Morning List|", "play|6|", "in playlist|1|2|"] {
        assert!(before.lines().any(|line| line.starts_with(row)), "{row} is not in the old library:\n{before}");
    }

    let (status, said) = home.upgrade(Some("yes"), None);
    assert_eq!(status.code(), Some(0), "{said}");
    assert!(said.contains("the library is upgraded"), "{said}");
    assert_eq!(version(&home.library()), SCHEMA_WE_NEED.to_string());
    assert_kept(&before, &kept(&home.library()), "after the upgrade");
    // The way back is there: the copy is the old library with everything in it.
    let copy = chiltuipa::overlay::before_upgrade(&home.library());
    assert_eq!(version(&copy), OLD_VERSION);
    assert_kept(&before, &kept(&copy), "in the copy from before");
    for (path, bytes) in &songs {
        assert!(std::fs::read(path).unwrap() == *bytes, "{path} was written to");
    }

    // The next start goes through the gate, and the program shows what was there.
    let (code, said) = home.outputs();
    assert_eq!(code, Some(0), "{said}");
    common::set_profile(&home.0);
    let mut api = chiltuipa::services::new_facade();
    let mut records: Vec<(String, String)> = api.albums(100, 0).into_iter().map(|album| (album.title, album.artist)).collect();
    records.sort();
    let expected = [("Morning Field", "Anna Bell"), ("Stones", "夜の庭園"), ("Tides", "Old Harbour")];
    assert_eq!(records, expected.map(|(title, artist)| (title.to_string(), artist.to_string())));
    assert!(api.playlists().iter().any(|list| list.name == "Morning List"));
}

/// What the Mood plugin left in a library of version 72: what it heard in two songs, and two playlists, of which the
/// listener gave one a name of their own.
fn heard() -> String {
    let vector = |song: usize| -> String { (0..1280).flat_map(|at| (((at * song) % 7) as f32 - 2.5).to_le_bytes()).map(|byte| format!("{byte:02x}")).collect() };
    let heard = |song: usize| format!(
        "INSERT INTO mood_features(track_id, analyzer, version, mood_happy, mood_sad, mood_relaxed, mood_aggressive, mood_party, danceability, embedding, analyzed_at)
         VALUES ({song}, 'app.chilpa.mood', 1, 0.5, 0.25, 0.75, 0.125, 0.5, 0.25, x'{}', 1798651300);", vector(song));
    format!("{}\n{}
INSERT INTO playlists(id, source_id, external_id, name, created_at, updated_at) VALUES
  (901, 1, 'app.chilpa.mood:relaxed', 'Relaxed', 1798651301, 1798651301), (902, 1, 'app.chilpa.mood:happy', 'For the kitchen', 1798651301, 1798651302);
INSERT INTO playlist_tracks(playlist_id, position, track_id, external_id, source_id) SELECT 901, id, id, external_id, 1 FROM tracks WHERE id IN (1, 2);
INSERT INTO playlist_tracks(playlist_id, position, track_id, external_id, source_id) SELECT 902, id, id, external_id, 1 FROM tracks WHERE id = 2;", heard(1), heard(2))
}

#[test]
fn a_library_of_chilpa_0_1_6_is_raised_with_what_mood_heard_and_a_song_of_it_plays() {
    let room = common::room("chiltuipa-old", "last");
    let home = Home::with(room.dir.join("home"), &room.dir.join("music"), (LAST, LAST_VERSION), &heard());
    music(&home);
    let before = kept(&home.library());
    for row in ["stars|1|5|", "heart|1|", "play|6|", "in playlist|1|2|", "playlist|901|Relaxed|", "in playlist|901|1|", "playlist|902|For the kitchen|"] {
        assert!(before.lines().any(|line| line.starts_with(row)), "{row} is not in the library from before:\n{before}");
    }
    let bytes = files(&home.folder());

    let (code, said) = home.outputs();
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains(&format!("library version {LAST_VERSION}")) && said.contains("chiltuipa --upgrade-library"), "{said}");
    assert_same_files(&bytes, &files(&home.folder()), "a plain start");

    let (status, said) = home.upgrade(Some("yes"), None);
    assert_eq!(status.code(), Some(0), "{said}");
    assert_eq!(version(&home.library()), SCHEMA_WE_NEED.to_string());
    assert_kept(&before, &kept(&home.library()), "after the upgrade");
    let copy = chiltuipa::overlay::before_upgrade(&home.library());
    assert_eq!(version(&copy), LAST_VERSION);
    assert_kept(&before, &kept(&copy), "in the copy from before");
    let scores = "SELECT track_id, {} , analyzed_at FROM {} ORDER BY track_id;";
    let moods = |db: &Path, columns: &str, table: &str| sqlite(db, &scores.replacen("{}", columns, 1).replacen("{}", table, 1));
    let was = moods(&copy, "mood_happy, mood_sad, mood_relaxed, mood_aggressive, mood_party, danceability", "mood_features");
    assert_eq!(was.lines().count(), 2, "{was}");
    assert_eq!(was, moods(&home.library(), "happy, sad, relaxed, aggressive, party, danceability", "sonic_results"), "what Mood heard");

    // The program opens it, and one of its songs is heard to the end: one play more, and all from before is there.
    common::set_profile(&home.0);
    let mut api = chiltuipa::services::new_facade();
    let mut lists: Vec<String> = api.playlists().into_iter().map(|list| list.name).collect();
    lists.sort();
    assert_eq!(lists, ["For the kitchen", "Morning List", "Relaxed"]);
    api.use_output("file:capture", false);
    let song = sqlite(&home.library(), "SELECT external_id FROM tracks WHERE id = 1;").trim().to_string();
    api.play_from(&[song], 0);
    let until = Instant::now() + Duration::from_secs(60);
    let plays = || sqlite(&home.library(), "SELECT count(*) FROM play_events;").trim().parse::<u32>().unwrap();
    let old = before.lines().filter(|line| line.starts_with("play|")).count() as u32;
    while plays() == old {
        assert!(Instant::now() < until, "the song was never written down as played: {}", api.now_playing().error);
        api.poll();
        std::thread::sleep(Duration::from_millis(50));
    }
    let after = kept(&home.library());
    let gone: Vec<&str> = before.lines().filter(|line| !after.lines().any(|now| now == *line)).collect();
    assert!(gone.is_empty(), "{gone:?}");
    drop(api);
    assert_eq!(home.outputs().0, Some(0), "the start after it");
}

#[test]
fn an_upgrade_that_is_killed_loses_nothing_and_the_next_one_finishes_it() {
    let room = common::room("chiltuipa-old", "killed");
    let base = Home::new(room.dir.join("base"), &room.dir.join("music"), MORE);
    let before = kept(&base.library());
    assert!(before.lines().count() > 8000, "{}", before.lines().count());

    // The copy is on the disk, then the mark of an upgrade under way, then the steps, one transaction each.
    let moments = [(".before-upgrade", 0), (".upgrade-pending", 0), (".upgrade-pending", 8), (".upgrade-pending", 16), (".upgrade-pending", 30), (".upgrade-pending", 60)];
    let mut halfway = 0;
    for (n, (ending, after)) in moments.into_iter().enumerate() {
        let when = format!("killed {after} ms after {ending}");
        let home = Home(room.dir.join(format!("run-{n}")));
        for folder in ["config", "data/chilpa", "cache", "state", "runtime"] {
            std::fs::create_dir_all(home.0.join(folder)).unwrap();
        }
        for (name, bytes) in files(&base.folder()) {
            std::fs::write(home.folder().join(name), bytes).unwrap();
        }
        let (status, said) = home.upgrade(Some("yes"), Some((ending, Duration::from_millis(after))));
        assert_eq!(status.signal(), Some(libc::SIGKILL), "{when}: it had ended by itself: {said}");

        // Looked at in a copy: whoever opens the library folds its log in, and the next run must find it as the kill left it.
        let look = home.0.join("look");
        std::fs::create_dir_all(&look).unwrap();
        for (name, bytes) in files(&home.folder()) {
            std::fs::write(look.join(name), bytes).unwrap();
        }
        let reached: u32 = version(&look.join("library.db")).parse().unwrap();
        assert_kept(&before, &kept(&look.join("library.db")), &when);
        eprintln!("{when}: version {reached}");

        if reached < SCHEMA_WE_NEED {
            halfway += u32::from(home.folder().join("library.db.upgrade-pending").exists());
            let (code, said) = home.outputs();
            assert_eq!(code, Some(1), "{when}: a library in between is opened: {said}");
            let (status, said) = home.upgrade(Some("yes"), None);
            assert_eq!(status.code(), Some(0), "{when}, then again: {said}");
        }
        let (code, said) = home.outputs();
        assert_eq!(code, Some(0), "{when}, the start after it: {said}");
        assert_eq!(version(&home.library()), SCHEMA_WE_NEED.to_string(), "{when}");
        assert_kept(&before, &kept(&home.library()), &format!("{when}, at the end"));
        // One of the copies is the library from before the first run: the second run keeps it under another name when
        // it takes a copy of its own.
        let copies: Vec<PathBuf> = files(&home.folder()).into_keys().filter(|name| name.starts_with("library.db.before-upgrade")).map(|name| home.folder().join(name)).collect();
        let old = copies.iter().find(|copy| version(copy) == OLD_VERSION).unwrap_or_else(|| panic!("{when}: no copy of version {OLD_VERSION} in {copies:?}"));
        assert_kept(&before, &kept(old), &format!("{when}, in the copy from before"));
        std::fs::remove_dir_all(&home.0).unwrap();
    }
    assert!(halfway > 0, "no kill fell between the mark and the last step; this test did not test what it says");
}
