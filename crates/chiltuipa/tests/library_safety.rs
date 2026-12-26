//! The library is the user's: Chilpa reads their music and keeps its own
//! database, and neither a scan, a play session nor a crash may harm either.
//!
//! * a scan and a whole play session leave every music file byte for byte
//!   as it was (SHA-256 before and after) and add no file or folder to the
//!   music folder;
//! * the library database passes SQLite's own `integrity_check` after it;
//! * a process killed (SIGKILL, nothing runs) at random moments of a scan
//!   (the first 40 % of it; the kills do not reach playback) leaves a profile that opens, passes
//!   `integrity_check` and reads, and that a new scan completes.
//!
//! The kill test runs the `headless` example, which is the real facade doing
//! what the program does (add a folder, scan, queue and play an album), in a
//! child process. `CHILTUIPA_KILL_RUNS` (default 10) and `CHILTUIPA_KILL_SEED`
//! (default 1) set how many kills and from which seed; a failure prints both.
#![cfg(unix)]

mod common;

use chilpa_api::Chilpa;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The facade reads its profile from the environment: one test at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

struct Room {
    dir: PathBuf,
    _turn: MutexGuard<'static, ()>,
}

fn room(name: &str) -> Room {
    let turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = base_temp().join(format!("chiltuipa-safety-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    profile(&dir);
    std::env::set_var("CHILPA_DEV", "1");
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
    std::env::set_var("TMPDIR", &dir);
    std::env::remove_var("CHILPA_CAPTURE_REALTIME");
    Room { dir, _turn: turn }
}

fn profile(dir: &Path) {
    for (var, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")] {
        std::env::set_var(var, dir.join(folder));
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Every file (by checksum) and folder under `root`.
fn snapshot(root: &Path) -> BTreeMap<String, String> {
    fn walk(base: &Path, at: &Path, out: &mut BTreeMap<String, String>) {
        let mut entries: Vec<_> = std::fs::read_dir(at).unwrap().map(|e| e.unwrap().path()).collect();
        entries.sort();
        for path in entries {
            let name = path.strip_prefix(base).unwrap().display().to_string();
            if path.is_dir() {
                out.insert(name, "folder".into());
                walk(base, &path, out);
            } else {
                let sum = Sha256::digest(std::fs::read(&path).unwrap());
                out.insert(name, sum.iter().map(|b| format!("{b:02x}")).collect());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn assert_untouched(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) {
    for (path, sum) in before {
        match after.get(path) {
            None => panic!("{path} is gone from the music folder"),
            Some(now) if now != sum => panic!("{path} was changed in the music folder"),
            _ => {}
        }
    }
    let added: Vec<_> = after.keys().filter(|path| !before.contains_key(*path)).collect();
    assert!(added.is_empty(), "files or folders were created in the music folder: {added:?}");
}

fn library_db(data: &Path) -> PathBuf {
    fn find(at: &Path) -> Option<PathBuf> {
        for entry in std::fs::read_dir(at).ok()? {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if let Some(found) = find(&path) {
                    return Some(found);
                }
            } else if path.file_name().is_some_and(|n| n == "library.db") {
                return Some(path);
            }
        }
        None
    }
    find(data).unwrap_or_else(|| panic!("no library.db under {}", data.display()))
}

/// SQLite's own check of the database file, as it is left on disk, run by the
/// `sqlite3` program (a dev-dependency crate for it was refused by the
/// dependency review: rusqlite 0.40 carries advisories).
fn integrity(data: &Path) {
    let out = Command::new("sqlite3").arg(library_db(data)).arg("PRAGMA integrity_check").output().expect("the sqlite3 program is needed for this test");
    assert!(out.status.success(), "sqlite3: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "ok", "PRAGMA integrity_check");
}

fn scan(api: &mut Chilpa, music: &Path) {
    assert!(api.start_scan(music), "{}", api.now_playing().error);
    let until = Instant::now() + Duration::from_secs(120);
    while api.scan_status().running {
        api.poll();
        assert!(Instant::now() < until, "the scan never ended");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
#[ignore = "run by sound.yml (cargo test --test library_safety -- --ignored), not twice by ci.yml"]
fn a_scan_and_a_play_session_leave_the_music_and_the_database_whole() {
    let room = room("session");
    let music = room.dir.join("music");
    common::library(&music);
    let before = snapshot(&music);
    assert!(before.len() > 10);
    let data = room.dir.join("data");
    {
        let mut api = chiltuipa::services::new_facade();
        scan(&mut api, &music);
        let albums = api.albums(100, 0);
        assert_eq!(albums.len(), 2, "both albums were found");
        let output = "file:capture";
        // Paced like a real device, so the tracks are still playing when each action
        // arrives; every action is checked to have taken effect.
        std::env::set_var("CHILPA_CAPTURE_REALTIME", "1");
        assert_eq!(api.play_album(albums[0].id, output, false).len(), 3);
        let until = Instant::now() + Duration::from_secs(20);
        let wait = |api: &mut Chilpa, what: &str, done: &dyn Fn(&chilpa_api::NowPlaying) -> bool| {
            while !done(api.poll()) {
                assert!(Instant::now() < until, "never: {what}; {:?}", api.now_playing());
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        wait(&mut api, "the first track playing", &|n| n.playing && n.seconds > 0.3);
        api.seek(5.0);
        wait(&mut api, "the seek", &|n| n.seconds >= 4.5);
        api.set_paused(true);
        wait(&mut api, "the pause", &|n| n.paused);
        api.set_paused(false);
        wait(&mut api, "the resume", &|n| !n.paused && n.playing);
        api.next_track();
        wait(&mut api, "the next track", &|n| n.index == 1 && n.playing);
        api.enqueue_album(albums[1].id, output, false);
        assert_eq!(api.queue_paths().len(), 6, "the second album was queued");
        assert!(api.remove_from_queue(4), "a queued track was removed");
        // The queue keeps the row, marked as removed: taking it out twice fails.
        assert!(!api.remove_from_queue(4), "the track was removed once, not twice");
        api.previous_track(output, false);
        wait(&mut api, "the previous track", &|n| n.playing && n.seconds < 3.0);
        api.stop();
        wait(&mut api, "the stop", &|n| !n.playing);
        std::env::remove_var("CHILPA_CAPTURE_REALTIME");
        // A second scan over what is already known must not touch it either.
        scan(&mut api, &music);
    }
    assert_untouched(&before, &snapshot(&music));
    integrity(&data);
}

/// Deterministic numbers, from a seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// A short mono WAV: all the library needs is a file it can read.
fn tiny_wav(path: &Path, seed: u64) {
    let mut rng = Rng(seed | 1);
    let sound: Vec<u8> = (0..2_000).flat_map(|_| ((rng.next() % 6000) as i16 - 3000).to_le_bytes()).collect();
    let mut out = b"RIFF".to_vec();
    out.extend((36 + sound.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(8_000u32.to_le_bytes());
    out.extend(16_000u32.to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend((sound.len() as u32).to_le_bytes());
    out.extend(sound);
    std::fs::write(path, out).unwrap();
}

/// `albums` albums of five tracks, in folders named for `prefix`.
fn albums(music: &Path, prefix: &str, albums: usize, seed: u64) {
    for a in 0..albums {
        let folder = music.join(format!("{prefix} Artist {}", a % 7)).join(format!("{prefix} Album {a}"));
        std::fs::create_dir_all(&folder).unwrap();
        for t in 1..=5 {
            tiny_wav(&folder.join(format!("{t:02} Track {t}.wav")), seed + (a * 10 + t) as u64);
        }
    }
}

fn copy_all(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_all(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// The `headless` example, built if the test run has not built it.
fn headless() -> PathBuf {
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_chiltuipa"));
    let path = bin.parent().unwrap().join("examples").join("headless");
    // Always built: a file left in target/ by an earlier run may be an older program.
    {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let built = Command::new(cargo).args(["build", "--locked", "--example", "headless"]).status().unwrap();
        assert!(built.success(), "the headless example did not build");
    }
    assert!(path.exists(), "{} is missing", path.display());
    path
}

/// A child that is killed and collected when it goes out of scope, so a failed
/// assertion leaves no program running.
struct Reaped(std::process::Child);

impl std::ops::Deref for Reaped {
    type Target = std::process::Child;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Reaped {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn child(exe: &Path, profile: &Path, music: &Path, seconds: u32) -> Reaped {
    Reaped(Command::new(exe)
        .arg(music)
        .arg("file:capture")
        .arg(seconds.to_string())
        .env("CHILPA_DEV", "1")
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null")
        .env("XDG_CONFIG_HOME", profile.join("config"))
        .env("XDG_DATA_HOME", profile.join("data"))
        .env("XDG_CACHE_HOME", profile.join("cache"))
        .env("TMPDIR", profile)
        .env_remove("CHILPA_CAPTURE_REALTIME")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("the headless example starts"))
}

/// The child's stdout lines with the moment each came, read on a thread so a
/// full pipe never stops the child. The channel ends when the child does.
fn lines_of(child: &mut std::process::Child) -> std::sync::mpsc::Receiver<(Instant, String)> {
    let (tx, rx) = std::sync::mpsc::channel();
    let out = BufReader::new(child.stdout.take().unwrap());
    std::thread::spawn(move || {
        for line in out.lines().map_while(Result::ok) {
            if tx.send((Instant::now(), line)).is_err() {
                break;
            }
        }
    });
    rx
}

/// Waits for the line that starts with `start`; its moment.
fn wait_for(rx: &std::sync::mpsc::Receiver<(Instant, String)>, start: &str) -> Instant {
    loop {
        let (at, line) = rx.recv_timeout(Duration::from_secs(120)).unwrap_or_else(|_| panic!("the child never said {start:?}"));
        if line.starts_with(start) {
            return at;
        }
    }
}

#[test]
#[ignore = "run by sound.yml (cargo test --test library_safety -- --ignored), not twice by ci.yml"]
fn a_kill_during_a_scan_leaves_a_profile_that_opens() {
    use std::os::unix::process::ExitStatusExt;
    let runs: u64 = std::env::var("CHILTUIPA_KILL_RUNS").ok().and_then(|v| v.parse().ok()).unwrap_or(10);
    let seed: u64 = std::env::var("CHILTUIPA_KILL_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let room = room("kill");
    let exe = headless();
    let music = room.dir.join("music");
    albums(&music, "Old", 20, 100);

    // The profile as a user has it: a library already read.
    let base = room.dir.join("base");
    {
        profile(&base);
        let mut api = chiltuipa::services::new_facade();
        scan(&mut api, &music);
        assert_eq!(api.albums(1000, 0).len(), 20);
    }
    integrity(&base.join("data"));
    let base_before = snapshot(&base);

    // How long the scan takes from the child's services being up, with
    // nothing killed, over the same new music: the kills are drawn from the
    // first 40 % of it, so that most of them land while the scan runs.
    let new_albums = 40;
    albums(&music, "New", new_albums, 9_000);
    // The shortest of three, so one slow start does not make the window too long.
    let scan_ms = (0..3)
        .map(|n| {
            let timing = room.dir.join(format!("timing-{n}"));
            copy_all(&base, &timing);
            let mut c = child(&exe, &timing, &music, 1);
            let rx = lines_of(&mut c);
            let up = wait_for(&rx, "services started");
            let done = wait_for(&rx, "scan:");
            assert!(c.wait().unwrap().success(), "the uninterrupted run failed");
            done.duration_since(up).as_millis().max(200) as u64
        })
        .min()
        .unwrap();
    let window = scan_ms * 4 / 10;

    // The seed fixes the offsets drawn; the child's own timing is not
    // deterministic, so a failure is not reproduced exactly by it. The line
    // printed for each run says where the kill fell.
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut in_scan = 0;
    for run in 0..runs {
        let at = rng.next() % window.max(1);
        let mine = room.dir.join(format!("run-{run}"));
        copy_all(&base, &mine);
        let mut c = child(&exe, &mine, &music, 1);
        let rx = lines_of(&mut c);
        wait_for(&rx, "services started");
        std::thread::sleep(Duration::from_millis(at));
        c.kill().expect("the kill signal was sent");
        let status = c.wait().unwrap();
        // The scan's summary line is printed when it has ended: a run whose
        // child had not printed it was killed with the scan still running.
        let scan_ended = rx.iter().any(|(_, line)| line.starts_with("scan:"));
        let context = format!("run {run} of {runs}, seed {seed}, killed {at} ms into a scan of {scan_ms} ms, child: {status}");
        // A child that ended by itself first (a slow timing run made the window too
        // long) is not a kill: its profile is still checked, but it does not count.
        let killed = status.signal() == Some(9);
        in_scan += u64::from(killed && !scan_ended);

        let data = mine.join("data");
        let before_open = snapshot(&mine);
        std::panic::catch_unwind(|| integrity(&data)).unwrap_or_else(|_| panic!("integrity_check failed after the kill: {context}"));
        profile(&mine);
        let mut api = chiltuipa::services::new_facade();
        let found = api.albums(1000, 0).len();
        eprintln!("run {run}: killed at {at} ms of a {scan_ms} ms scan, {}; {found} albums read after the kill", if !killed { "child had ended by itself" } else if scan_ended { "scan had ended" } else { "scan was running" });
        assert!(found >= 20, "the library reads {found} albums, 20 were there before: {context}");
        // The scan the kill interrupted is offered for resuming; it is resumed, then a
        // full scan of the folder is done.
        if api.resume_scan() {
            let until = Instant::now() + Duration::from_secs(120);
            while api.scan_status().running {
                api.poll();
                assert!(Instant::now() < until, "the resumed scan never ended: {context}");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        api.dismiss_scan_status();
        scan(&mut api, &music);
        let all = api.albums(1000, 0).len();
        assert_eq!(all, 20 + new_albums, "a scan after the kill did not complete the library: {context}");
        drop(api);
        // This process read and wrote the copy of the profile of this run, not
        // the base one: the copy changed (40 albums were added to it) and the
        // base is byte for byte what it was.
        assert_ne!(snapshot(&mine), before_open, "the in-process Chilpa did not write to this run's profile: {context}");
        assert_eq!(snapshot(&base), base_before, "the base profile was written to: {context}");
        std::panic::catch_unwind(|| integrity(&data)).unwrap_or_else(|_| panic!("integrity_check failed after the rescan: {context}"));
        let _ = std::fs::remove_dir_all(&mine);
    }
    assert!(in_scan >= (runs / 2).max(1), "only {in_scan} of {runs} runs were killed by SIGKILL while the scan was running; the test did not test what it says");
}

/// The temporary folder as the run started with it: a test sets TMPDIR to its
/// own folder, and the next one must not nest inside that.
fn base_temp() -> PathBuf {
    static BASE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BASE.get_or_init(std::env::temp_dir).clone()
}

/// The check itself: it must fail on a damaged database. Without this the kill
/// test could pass because the check passes everything.
#[test]
#[ignore = "run by sound.yml (cargo test --test library_safety -- --ignored), not twice by ci.yml"]
#[should_panic(expected = "sqlite3")]
fn the_integrity_check_fails_on_a_damaged_database() {
    use std::io::{Seek, Write};
    let room = room("damaged");
    let music = room.dir.join("music");
    common::library(&music);
    {
        let mut api = chiltuipa::services::new_facade();
        scan(&mut api, &music);
    }
    let data = room.dir.join("data");
    integrity(&data);
    let mut db = std::fs::OpenOptions::new().write(true).open(library_db(&data)).unwrap();
    db.seek(std::io::SeekFrom::Start(8192)).unwrap();
    db.write_all(&[0xAB; 4096]).unwrap();
    drop(db);
    integrity(&data);
}
