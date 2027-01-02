//! A profile and a small library of its own, scanned once for each test program
//! and put back as scanned at the start of every test.
#![allow(dead_code)]

use chiltuipa::app::App;
use chiltuipa::art::Kind;
use chiltuipa::cells::{Depth, Shapes};
use chiltuipa::term::Terminal;
use ratatui::backend::TestBackend;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

mod torn_files;
#[allow(unused_imports)]
pub use torn_files::{torn, torn_compilation, torn_discs};
mod untidy_files;
#[allow(unused_imports)]
pub use untidy_files::{long_names, untidy, untidy_names};

/// A temporary directory that is removed when dropped, even if a test panics.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(path: PathBuf) -> Self {
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl std::ops::Deref for TempDir {
    type Target = Path;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A temporary file that is removed when dropped, even if a test panics.
pub struct TempFile(pub PathBuf);

impl std::ops::Deref for TempFile {
    type Target = Path;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AsRef<Path> for TempFile {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The temporary folder as the run started with it: a test sets TMPDIR to its
/// own folder, and the next one must not nest inside that.
pub fn base_temp() -> PathBuf {
    static BASE: OnceLock<PathBuf> = OnceLock::new();
    BASE.get_or_init(std::env::temp_dir).clone()
}

/// Points the XDG profile variables at subfolders of `dir`.
pub fn set_profile(dir: &Path) {
    for (var, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")] {
        std::env::set_var(var, dir.join(folder));
    }
}

/// Shared per-binary lock protecting process-global profile and temp-dir env vars.
fn profile() -> &'static Mutex<PathBuf> {
    static PROFILE: OnceLock<Mutex<PathBuf>> = OnceLock::new();
    PROFILE.get_or_init(|| Mutex::new(PathBuf::new()))
}

/// An isolated profile and temporary folder held for the lifetime of a test.
pub struct Room {
    pub dir: PathBuf,
    _turn: MutexGuard<'static, PathBuf>,
}

/// Locks a per-binary mutex, prepares `{prefix}-{pid}-{name}` under `base_temp()`,
/// and sets the XDG profile and temp-directory variables to it.
pub fn room(prefix: &str, name: &str) -> Room {
    let turn = profile().lock().unwrap_or_else(|e| e.into_inner());
    let dir = base_temp().join(format!("{prefix}-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    set_profile(&dir);
    // Windows has two names of its own for the temporary folder.
    for var in ["TMPDIR", "TMP", "TEMP"] {
        std::env::set_var(var, &dir);
    }
    std::env::set_var("CHILPA_DEV", "1");
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
    std::env::remove_var("CHILPA_CAPTURE_REALTIME");
    Room { dir, _turn: turn }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Deterministic numbers, from a seed.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// The facade reads its profile from the environment, so one test at a time.
pub fn turn() -> MutexGuard<'static, PathBuf> {
    turn_with(|_| {})
}

static ROOT: OnceLock<PathBuf> = OnceLock::new();
static FAILED: AtomicBool = AtomicBool::new(false);

extern "C" fn remove_root() {
    let _ = std::panic::catch_unwind(|| {
        if FAILED.load(Ordering::Relaxed) {
            return;
        }
        if let Some(dir) = ROOT.get() {
            let _ = std::fs::remove_dir_all(dir);
        }
    });
}

/// Removes the per-process library folder when a passing test process exits.
/// A panicking test sets `FAILED` so its folder stays for inspection, and
/// removal errors (for example, open files on Windows) never fail a test.
pub fn register_root_cleanup(dir: &Path) {
    if ROOT.set(dir.to_path_buf()).is_err() {
        return;
    }
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        FAILED.store(true, Ordering::Relaxed);
        prev(info);
    }));
    extern "C" {
        fn atexit(cb: extern "C" fn()) -> std::ffi::c_int;
    }
    // SAFETY: `remove_root` is an `extern "C"` function that never unwinds,
    // locks no mutex, and only reads `ROOT` and `FAILED`.
    let _ = unsafe { atexit(remove_root) };
}

/// The same, with more music made before the library is read. Only the first
/// call of a test program decides what the library holds. Config, data and
/// cache are the scanned copy again for each call, so no test sees what another left.
pub fn turn_with(more: fn(&Path)) -> MutexGuard<'static, PathBuf> {
    let mut turn = profile().lock().unwrap_or_else(|e| e.into_inner());
    // Give each test process its own short temp folder (`t-<pid>`) so parallel nextest
    // runs do not share `chilpa-capture.raw`, while keeping socket paths created under
    // `std::env::temp_dir()` inside `sockaddr_un` limits (107 bytes Linux, 103 macOS
    // with base `/private/tmp/ct`). Restore it in case a prior `room()` test changed it.
    let base = base_temp();
    let root = if turn.as_os_str().is_empty() {
        let dir = base.join(format!("t-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        register_root_cleanup(&dir);
        dir
    } else {
        turn.clone()
    };
    for var in ["TMPDIR", "TMP", "TEMP"] {
        std::env::set_var(var, &root);
    }
    std::env::set_var("CHILPA_DEV", "1");
    std::env::set_var("CHILPA_CAPTURE_REALTIME", "1");
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
    if turn.as_os_str().is_empty() {
        set_profile(&root);
        library(&root.join("music"));
        more(&root.join("music"));
        let mut api = chiltuipa::services::new_facade();
        assert!(api.start_scan(&root.join("music")), "{}", api.now_playing().error);
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while api.scan_status().running {
            assert!(
                std::time::Instant::now() < deadline,
                "scan did not finish within 30s"
            );
            api.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        api.use_output("file:capture", false);
        // The albums open first in these tests; the home page has its own (tests/home.rs).
        let config = chiltuipa::config::Config::path().expect("a config folder");
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(config, "start = albums\n").unwrap();
        drop(api);
        for folder in FOLDERS {
            copy(&root.join(folder), &root.join("scanned").join(folder));
        }
        *turn = root;
    } else {
        set_profile(&turn);
    }
    let root = turn.clone();
    // Chilpa 0.1.6 writes a kept setting from a thread of its own: what an earlier test left on its way
    // must be on the disk before the scanned copy goes back, or it lands in this test.
    chilpa_api::settle_preferences(Duration::from_secs(10));
    for folder in FOLDERS {
        put_back(&root, folder);
    }
    turn
}

/// Puts the scanned copy of `folder` back. A thread of the test before may still have the library open. Files put
/// into its folder under it mix with its own (SQLite's `-wal` and `-shm`), and the next test then reads "disk I/O
/// error" or no tables. So each turn has a folder of its own, and the known name is a link to it: an open library
/// keeps the folder it was opened in.
#[cfg(unix)]
fn put_back(root: &Path, folder: &str) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static TURN: AtomicUsize = AtomicUsize::new(0);
    let turns = root.join("turns");
    let own = turns.join(format!("{}-{folder}", TURN.fetch_add(1, Ordering::Relaxed)));
    copy(&root.join("scanned").join(folder), &own);
    let (place, next) = (root.join(folder), turns.join("next"));
    let before = match std::fs::read_link(&place) {
        Ok(before) => before,
        // The folder that was scanned into, or one that a test made itself.
        Err(_) => {
            let aside = own.with_extension("before");
            let _ = std::fs::rename(&place, &aside);
            aside
        }
    };
    let _ = std::fs::remove_file(&next);
    std::os::unix::fs::symlink(&own, &next).unwrap();
    std::fs::rename(&next, &place).unwrap();
    let _ = std::fs::remove_dir_all(before);
}

#[cfg(not(unix))]
fn put_back(root: &Path, folder: &str) {
    let _ = std::fs::remove_dir_all(root.join(folder));
    copy(&root.join("scanned").join(folder), &root.join(folder));
}

const FOLDERS: [&str; 3] = ["config", "data", "cache"];

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).into_iter().flatten().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() { copy(&entry.path(), &target); } else { std::fs::copy(entry.path(), target).unwrap(); }
    }
}

/// Two records by two artists: 30 s of quiet tone a track, WAV with ID3.
pub fn library(root: &Path) {
    for (artist, album, year, tracks, cover) in [
        ("Anna Bell", "Morning Field", "2020", ["Dew", "Gate", "Lark"], [200, 60, 40]),
        ("夜の庭園", "Stones", "2023", ["Moss", "Lantern", "Rain"], [40, 80, 200]),
    ] {
        let folder = root.join(artist).join(album);
        std::fs::create_dir_all(&folder).unwrap();
        image::RgbImage::from_fn(300, 300, |x, y| image::Rgb(if (x / 50 + y / 50) % 2 == 0 { cover } else { [240, 230, 210] })).save(folder.join("cover.png")).unwrap();
        for (n, title) in tracks.iter().enumerate() {
            let number = (n + 1).to_string();
            wav(&folder.join(format!("{number} {title}.wav")), 30, &[("TIT2", title), ("TPE1", artist), ("TPE2", artist), ("TALB", album), ("TYER", year), ("TRCK", &number)]);
        }
    }
}

/// `count` albums of one short track each, "Record 01" and on.
pub fn many(root: &Path, count: u32) {
    for n in 1..=count {
        let album = format!("Record {n:02}");
        let folder = root.join("Zed").join(&album);
        std::fs::create_dir_all(&folder).unwrap();
        wav(&folder.join("1 Tone.wav"), 1, &[("TIT2", &format!("Tone {n:02}")), ("TPE1", "Zed"), ("TPE2", "Zed"), ("TALB", &album), ("TYER", "2001"), ("TRCK", "1")]);
    }
}

/// A song of a fraction of a second, for libraries of many thousands of files.
pub fn tiny_wav(path: &Path, tags: &[(&str, &str)]) {
    wav_as(path, 1, 800, 16, tags);
}

/// A song of a second at 8000 Hz, a rate the capture device plays: for tests that play it.
pub fn playable_wav(path: &Path, tags: &[(&str, &str)]) {
    wav_as(path, 1, 8000, 16, tags);
}

/// A song of 45 seconds at 8000 Hz: long enough for a Song Swarm (it leaves out what is under 40 seconds).
pub fn long_wav(path: &Path, tags: &[(&str, &str)]) {
    wav_as(path, 45, 8000, 16, tags);
}

/// One record, "Record 00", with four silent tracks of a second before its last song.
pub fn silent(root: &Path) {
    let folder = root.join("Zed/Record 00");
    std::fs::create_dir_all(&folder).unwrap();
    for (n, title) in ["Door", "[silence]", "[silence]", "[silence]", "[silence]", "Attic"].iter().enumerate() {
        let track = (n + 1).to_string();
        wav(&folder.join(format!("{track} Track.wav")), 1, &[("TIT2", title), ("TPE1", "Zed"), ("TPE2", "Zed"), ("TALB", "Record 00"), ("TYER", "2001"), ("TRCK", &track)]);
    }
}

fn wav(path: &Path, seconds: u32, tags: &[(&str, &str)]) {
    wav_as(path, seconds, 44_100, 16, tags);
}

/// A stereo tone, at a rate and a depth of 16 or 24 bits.
fn wav_as(path: &Path, seconds: u32, rate: u32, bits: u16, tags: &[(&str, &str)]) {
    let mut sound = Vec::new();
    for i in 0..rate * seconds {
        let v = ((f64::from(i) * 440.0 / f64::from(rate) * std::f64::consts::TAU).sin() * 3000.0) as i16;
        for _ in 0..2 {
            if bits == 24 { sound.extend(&(i32::from(v) << 8).to_le_bytes()[..3]); } else { sound.extend(v.to_le_bytes()); }
        }
    }
    wav_of(path, rate, bits, &sound, tags);
}

/// A stereo song of one level from start to end, 16 bit at 44.1 kHz: whoever reads the output knows it again.
pub fn level(path: &Path, tenths: u32, value: i16, tags: &[(&str, &str)]) {
    let sound: Vec<u8> = (0..44_100 * tenths / 10 * 2).flat_map(|_| value.to_le_bytes()).collect();
    wav_of(path, 44_100, 16, &sound, tags);
}

/// A stereo tone in pieces, each so many seconds long and so loud (1 is the most), 16 bit at 44.1 kHz.
pub fn pieces(path: &Path, hz: f64, pieces: &[(u32, f64)], tags: &[(&str, &str)]) {
    let heights = pieces.iter().flat_map(|(seconds, height)| std::iter::repeat_n(*height, 44_100 * *seconds as usize));
    let tone = heights.enumerate().map(|(i, height)| ((i as f64 * hz / 44_100.0 * std::f64::consts::TAU).sin() * height * 32_767.0) as i16);
    let sound: Vec<u8> = tone.flat_map(|v| [v.to_le_bytes(); 2]).flatten().collect();
    wav_of(path, 44_100, 16, &sound, tags);
}

/// A stereo song of 16 bit made of these samples.
pub fn sound(path: &Path, rate: u32, samples: &[u8], tags: &[(&str, &str)]) {
    wav_of(path, rate, 16, samples, tags);
}

fn wav_of(path: &Path, rate: u32, bits: u16, sound: &[u8], tags: &[(&str, &str)]) {
    wav_framed(path, rate, bits, sound, &text_frames(tags));
}

/// One frame of an ID3v2.3 tag, whatever is in it.
fn id3_frame(id: &str, body: &[u8]) -> Vec<u8> {
    let mut frame = id.as_bytes().to_vec();
    frame.extend((body.len() as u32).to_be_bytes());
    frame.extend([0, 0]);
    frame.extend(body);
    frame
}

/// Text frames in UTF-16.
fn text_frames(tags: &[(&str, &str)]) -> Vec<u8> {
    tags.iter().flat_map(|(id, text)| {
        let mut body = vec![1u8, 0xff, 0xfe];
        body.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        id3_frame(id, &body)
    }).collect()
}

/// A whole ID3v2.3 tag around its frames.
fn id3_tag(frames: &[u8]) -> Vec<u8> {
    let size = frames.len() as u32;
    let mut id3 = b"ID3\x03\x00\x00".to_vec();
    id3.extend([21, 14, 7, 0].map(|by| (size >> by & 0x7f) as u8));
    id3.extend(frames);
    id3
}

fn wav_framed(path: &Path, rate: u32, bits: u16, sound: &[u8], frames: &[u8]) {
    let mut id3 = id3_tag(frames);
    if id3.len() % 2 == 1 { id3.push(0); }
    let mut file = Vec::new();
    let mut chunk = |name: &[u8], body: &[u8]| {
        file.extend(name);
        file.extend((body.len() as u32).to_le_bytes());
        file.extend(body);
    };
    let mut format = Vec::new();
    format.extend(1u16.to_le_bytes());
    format.extend(2u16.to_le_bytes());
    format.extend(rate.to_le_bytes());
    format.extend((rate * u32::from(bits) / 4).to_le_bytes());
    format.extend((bits / 4).to_le_bytes());
    format.extend(bits.to_le_bytes());
    chunk(b"fmt ", &format);
    chunk(b"data", sound);
    chunk(b"id3 ", &id3);
    let mut out = b"RIFF".to_vec();
    out.extend((file.len() as u32 + 4).to_le_bytes());
    out.extend(b"WAVE");
    out.extend(file);
    std::fs::write(path, out).unwrap();
}

pub fn terminal(color: bool, art: bool) -> Terminal {
    let art = if art { Kind::Cells { shapes: Shapes::Octants, depth: Depth::True, cell: (10, 20) } } else { Kind::Off };
    Terminal { name: "test".into(), tmux: false, colors: color.then_some(Depth::True), text: None, dark: true, art }
}

/// For tests that open the plugins page many times. While there is no third-party catalog yet, Chilpa asks for it at
/// the first opening after each start. Tests have no internet (`.cargo/config.toml` names a closed port), and Windows
/// tries a closed port for two seconds. A repository the listener added is asked only at a refresh: this makes it one.
#[allow(dead_code)]
pub fn no_catalog_is_fetched() {
    let dir = chilpa_api::Chilpa::plugins_dir().join(".repositories");
    std::fs::create_dir_all(&dir).unwrap();
    let url = "https://raw.githubusercontent.com/vicrodh/chilpa-3rd-party-plugins/main/index.json";
    let list = serde_json::json!({"compatible": [{"id": "0000000000000001", "url": url}]});
    std::fs::write(dir.join("repositories.json"), list.to_string()).unwrap();
}

/// A silent cast `Network` so tests never touch the real LAN when opening `:outputs` or `:output`.
#[derive(Default)]
pub struct SilentNetwork;

impl chilpa_cast::registry::Network for SilentNetwork {
    fn describe(&self, _location: &str, _limit: Duration) -> chilpa_cast::Result<chilpa_cast::Device> {
        Err(chilpa_cast::Error::Network)
    }

    fn search(&self, _window: Duration, _running: &std::sync::atomic::AtomicBool) -> chilpa_cast::Result<Vec<String>> {
        Ok(Vec::new())
    }

    fn players(&self, _window: Duration, _running: &std::sync::atomic::AtomicBool) -> chilpa_cast::Result<Vec<String>> {
        Ok(Vec::new())
    }

    fn browse(&self, _window: Duration, _running: &std::sync::atomic::AtomicBool, _found: &mut dyn FnMut(chilpa_cast::discovery::Sighting) -> bool) -> chilpa_cast::Result<()> {
        Ok(())
    }
}

/// Replaces Chilpa's cast `Network` with [`SilentNetwork`] so tests never probe or discover LAN devices.
pub fn no_network(api: &mut chilpa_api::Chilpa) {
    api.cast_inventory_over(std::sync::Arc::new(SilentNetwork));
}

pub fn app(color: bool, art: bool) -> App {
    let mut api = chiltuipa::services::new_facade();
    no_network(&mut api);
    // The queue of the test before is kept, as it should be.
    api.clear_queue();
    let mut app = App::new(api, terminal(color, art), true);
    app.discover_pace(Duration::ZERO, Duration::ZERO);
    settle(&mut app, 80, 24);
    app
}

/// Draws until nothing is on its way, and gives the screen as text.
pub fn settle(app: &mut App, width: u16, height: u16) -> String {
    let mut screen = ratatui::Terminal::new(TestBackend::new(width, height)).unwrap();
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        app.tick();
        screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
        if !app.busy() { break; }
        assert!(Instant::now() < until, "still busy");
        std::thread::sleep(Duration::from_millis(10));
    }
    text(screen.backend())
}

/// Ticks until nothing has changed for a whole second: on a busy machine the last answers of the start land late.
/// A window that never comes to rest fails here.
pub fn quiet(app: &mut App) {
    let until = Instant::now() + Duration::from_secs(30);
    let mut since = Instant::now();
    while since.elapsed() < Duration::from_secs(1) {
        if app.tick() {
            since = Instant::now();
        }
        assert!(Instant::now() < until, "the window never came to rest");
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn text(backend: &TestBackend) -> String {
    let buffer = backend.buffer();
    let mut out = String::new();
    for y in 0..buffer.area.height {
        for x in 0..buffer.area.width {
            out.push_str(buffer[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

/// Runs until `done`, as the window's loop does.
pub fn wait(app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
    let until = Instant::now() + Duration::from_secs(60);
    while !done(app) {
        app.tick();
        assert!(Instant::now() < until, "never: {what}; {:?}", app.now);
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Made-up music in four styles for the mix: four artists to a style, two records of one song each, the
/// jazz tagged with an escape sequence in its genre. Long enough to count as songs, at a low rate (8 kHz) to stay small.
pub fn styles(root: &Path) {
    for (genre, year, artists) in [
        ("Jazz\u{1b}[31m", "1962", ["Blue Harbor Trio", "Quiet Lantern Quartet", "Velvet Moth", "Harbor Light Ensemble"]),
        ("Metal", "1986", ["Iron Cobweb", "Grim Hollow", "Black Anvil Choir", "Ash Gallows"]),
        ("Folk", "1973", ["Willow Ferry", "Barley Moon", "The Thistle Road", "Maple Hearth"]),
        ("Techno", "2006", ["Grid Orchard", "Pulse Garden", "Static Lilies", "Neon Quarry"]),
    ] {
        for (a, artist) in artists.iter().enumerate() {
            for record in 1..=2 {
                let folder = root.join(artist).join(format!("Record {record}"));
                std::fs::create_dir_all(&folder).unwrap();
                let title = format!("{} song {}", genre.chars().take_while(|c| c.is_alphabetic()).collect::<String>(), a * 2 + record);
                wav_as(&folder.join("1 song.wav"), 45, 8000, 16, &[("TIT2", &title), ("TPE1", artist), ("TPE2", artist), ("TALB", &format!("Record {record}")), ("TCON", genre), ("TYER", year), ("TRCK", "1")]);
            }
        }
    }
}

/// One record in three editions with the same tags, each in a folder of its
/// own: a CD rip, a 24-bit 96 kHz copy and the whole record in one file.
pub fn editions(root: &Path) {
    let titles = ["Seven Nation Army", "Black Math", "There's No Home for You Here"];
    for (folder, rate, bits, seconds) in [("Elephant [CD 16-44.1]", 44_100, 16, 10), ("Elephant [24-96]", 96_000, 24, 6)] {
        let place = root.join("The White Stripes").join(folder);
        std::fs::create_dir_all(&place).unwrap();
        for (n, title) in titles.iter().enumerate() {
            let number = (n + 1).to_string();
            wav_as(&place.join(format!("{number} {title}.wav")), seconds, rate, bits,
                &[("TIT2", title), ("TPE1", "The White Stripes"), ("TPE2", "The White Stripes"), ("TALB", "Elephant"), ("TYER", "2003"), ("TRCK", &number)]);
        }
    }
    let place = root.join("The White Stripes").join("Elephant [one file]");
    std::fs::create_dir_all(&place).unwrap();
    wav_as(&place.join("Elephant.wav"), 12, 44_100, 16,
        &[("TIT2", "Elephant (the whole record)"), ("TPE1", "The White Stripes"), ("TPE2", "The White Stripes"), ("TALB", "Elephant"), ("TYER", "2003"), ("TRCK", "1")]);
}

/// The four copies of one record the owner has: a CD, a Japanese CD whose
/// files carry no album artist, a download in two discs at two rates, and a
/// high rate rip.
pub fn copies(root: &Path) {
    let base = root.join("The White Stripes");
    let song = |n: usize| format!("Song {n}");
    let make = |folder: &str, count: usize, first: usize, rate: u32, bits: u16, disc: &str, album_artist: bool| {
        let place = base.join(folder);
        std::fs::create_dir_all(&place).unwrap();
        for n in 1..=count {
            let (title, number) = (song(n + first - 1), n.to_string());
            let mut tags = vec![("TIT2", title.as_str()), ("TPE1", "The White Stripes"), ("TALB", "Elephant"), ("TYER", "2003"), ("TRCK", number.as_str())];
            if album_artist { tags.push(("TPE2", "The White Stripes")); }
            if !disc.is_empty() { tags.push(("TPOS", disc)); }
            wav_as(&place.join(format!("{number:0>2} {title}.wav")), 1, rate, bits, &tags);
        }
    };
    make("Elephant (CD)", 14, 1, 44_100, 16, "", true);
    make("Elephant (Japan)", 17, 1, 44_100, 16, "", false);
    make("Elephant (HD)", 14, 1, 192_000, 24, "1/2", true);
    make("Elephant (HD) disc 2", 27, 1, 96_000, 24, "2/2", true);
}

/// Two different records of one name by one artist, and one record of
/// another name in two folders.
pub fn same_name(root: &Path) {
    let base = root.join("Band");
    for (folder, album, titles) in [("Hits 2001", "Greatest Hits", ["Old A", "Old B", "Old C"]), ("Hits 2019", "Greatest Hits", ["New A", "New B", "New C"]), ("Live CD", "Live", ["L1", "L2", "L3"]), ("Live HD", "Live", ["L1", "L2", "L3"])] {
        let place = base.join(folder);
        std::fs::create_dir_all(&place).unwrap();
        let (rate, bits) = if folder.ends_with("HD") { (96_000, 24) } else { (44_100, 16) };
        for (n, title) in titles.iter().enumerate() {
            let number = (n + 1).to_string();
            wav_as(&place.join(format!("{number} {title}.wav")), 3, rate, bits, &[("TIT2", title), ("TPE1", "Band"), ("TPE2", "Band"), ("TALB", album), ("TRCK", &number)]);
        }
    }
}

/// A record of seven songs of 3 s and one file of 21 s that holds the whole disc.
pub fn whole_disc(root: &Path) {
    let place = root.join("Band").join("Whole");
    std::fs::create_dir_all(&place).unwrap();
    for n in 1..=7u32 {
        let title = format!("Part {n}");
        wav_as(&place.join(format!("{n:02} {title}.wav")), 3, 44_100, 16, &[("TIT2", &title), ("TPE1", "Band"), ("TPE2", "Band"), ("TALB", "Whole"), ("TRCK", &n.to_string())]);
    }
    wav_as(&place.join("00 Whole disc.wav"), 21, 44_100, 16, &[("TIT2", "Whole disc"), ("TPE1", "Band"), ("TPE2", "Band"), ("TALB", "Whole"), ("TRCK", "8")]);
}

/// Writes the made-up music of `styles` to the folder named in `CHILTUIPA_PROOF_MUSIC`, for a proof in
/// the running program. Does nothing in an ordinary run.
pub fn write_proof_music() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("CHILTUIPA_PROOF_MUSIC")?);
    std::fs::create_dir_all(&dir).unwrap();
    library(&dir);
    styles(&dir);
    Some(dir)
}

/// A slow disk, made to order: a preloaded library that makes every fsync take 250 ms while the flag file exists.
/// Chilpa writes a setting as a temporary file, fsync and rename, so the file is on its way for that long and the
/// result of a test of the last settings no longer depends on how fast the machine is.
#[allow(dead_code)]
pub struct SlowDisk {
    pub so: PathBuf,
    pub flag: PathBuf,
}

#[allow(dead_code)]
impl SlowDisk {
    const SOURCE: &'static str = r#"
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdlib.h>
#include <sys/stat.h>
#include <unistd.h>
static void slow(void) { const char *f = getenv("SLOW_FSYNC_FLAG"); struct stat s; if (f && stat(f, &s) == 0) usleep(250000); }
int fsync(int fd) { static int (*real)(int); if (!real) real = dlsym(RTLD_NEXT, "fsync"); slow(); return real(fd); }
int fdatasync(int fd) { static int (*real)(int); if (!real) real = dlsym(RTLD_NEXT, "fdatasync"); slow(); return real(fd); }
"#;

    /// Builds the library in `dir`; the disk is fast until `on`.
    pub fn new(dir: &Path) -> SlowDisk {
        std::fs::create_dir_all(dir).unwrap();
        let source = dir.join("slow.c");
        std::fs::write(&source, Self::SOURCE).unwrap();
        let so = dir.join("slow.so");
        let built = std::process::Command::new("cc").args(["-shared", "-fPIC", "-o"]).arg(&so).arg(&source).arg("-ldl").status().expect("a C compiler is needed for this test");
        assert!(built.success());
        SlowDisk { so, flag: dir.join("slow") }
    }

    /// Makes a command run on the slow disk (once `on` is called).
    pub fn for_command(&self, c: &mut std::process::Command) {
        c.env("LD_PRELOAD", &self.so).env("SLOW_FSYNC_FLAG", &self.flag);
    }

    pub fn on(&self) {
        std::fs::write(&self.flag, "").unwrap();
    }

    pub fn off(&self) {
        let _ = std::fs::remove_file(&self.flag);
    }
}

/// A profile whose home page is the same at every moment: Discover is made a moment after the other shelves on the
/// first start of a day, and a key pressed meanwhile would meet a page that is still being put together.
pub fn discover_off(root: &Path) {
    std::fs::create_dir_all(root.join("config/chiltuipa")).unwrap();
    std::fs::write(root.join("config/chiltuipa/config"), "ui.home.discover = off\n").unwrap();
}

/// The made-up music of `styles`, with two of its songs also kept in copies (see below).
pub fn styles_in_copies(root: &Path) {
    styles(root);
    // "Jazz song 1" in three copies, "Jazz song 3" in two: the same song at other rates, each in a folder of its own.
    for (artist, song, album, copies) in [("Blue Harbor Trio", "Jazz song 1", "Record 1", [(16_000, 24), (32_000, 24)].as_slice()), ("Quiet Lantern Quartet", "Jazz song 3", "Record 1", [(16_000, 24)].as_slice())] {
        for (n, (rate, bits)) in copies.iter().enumerate() {
            let folder = root.join(artist).join(format!("{album} copy {}", n + 1));
            std::fs::create_dir_all(&folder).unwrap();
            wav_as(&folder.join("1 song.wav"), 45, *rate, *bits, &[("TIT2", song), ("TPE1", artist), ("TPE2", artist), ("TALB", album), ("TCON", "Jazz\u{1b}[31m"), ("TYER", "1962"), ("TRCK", "1")]);
        }
    }
}

/// "Untidy covers": records a real library has and a tidy fixture does not. One record each, one song each,
/// named "Untidy NAME": no picture at all; photos only in subfolders; a very wide, a tall and a tiny cover; a
/// broken `cover.jpg`; an empty one; a huge one (42 MB of nothing a decoder can read); one that cannot be read.
/// Generated, no real music. Use it with `turn_with(untidy_covers)`; see tests/README.md.
pub fn untidy_covers(root: &Path) {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    let png = |path: &Path, w: u32, h: u32| image::RgbImage::from_pixel(w, h, image::Rgb([200, 40, 90])).save(path).unwrap();
    for name in ["None", "Photos", "Wide", "Tall", "Tiny", "Broken", "Empty", "Huge", "Locked"] {
        let place = root.join("Untidy Artist").join(format!("Untidy {name}"));
        std::fs::create_dir_all(&place).unwrap();
        tiny_wav(&place.join("1 Song.wav"), &[("TIT2", "Song"), ("TPE1", "Untidy Artist"), ("TPE2", "Untidy Artist"), ("TALB", &format!("Untidy {name}")), ("TYER", "2001"), ("TRCK", "1")]);
        match name {
            "Photos" => {
                for folder in ["Photos", "Booklet"] {
                    std::fs::create_dir_all(place.join(folder)).unwrap();
                    png(&place.join(folder).join("page.png"), 64, 64);
                }
            }
            "Wide" => png(&place.join("cover.png"), 3000, 20),
            "Tall" => png(&place.join("cover.png"), 20, 3000),
            "Tiny" => png(&place.join("cover.png"), 1, 1),
            "Broken" => std::fs::write(place.join("cover.jpg"), b"this is not a jpeg").unwrap(),
            "Empty" => std::fs::write(place.join("cover.jpg"), b"").unwrap(),
            "Huge" => std::fs::File::create(place.join("cover.jpg")).unwrap().set_len(42 << 20).unwrap(),
            "Locked" => {
                png(&place.join("cover.png"), 64, 64);
                #[cfg(unix)]
                std::fs::set_permissions(place.join("cover.png"), std::fs::Permissions::from_mode(0o0)).unwrap();
            }
            _ => {}
        }
    }
}

/// Writes what Chilpa would have kept of an artist from an earlier look at its page, in Chilpa's own form.
/// Written as this program finds it: MusicBrainz on, Chilpa's own online service off (the second word of the key).
pub fn keep_similar(root: &Path, artist: &str, names: &[&str]) {
    let folder = root.join("cache").join("chilpa");
    std::fs::create_dir_all(&folder).unwrap();
    let names = names.iter().map(|n| format!("\"{n}\"")).collect::<Vec<_>>().join(",");
    let sql = format!(
        "CREATE TABLE IF NOT EXISTS artists(key TEXT PRIMARY KEY, until INTEGER NOT NULL, known TEXT NOT NULL) WITHOUT ROWID;
         INSERT INTO artists VALUES ('true:false::{}', 99999999999, '{{\"bio\":\"x\",\"similar\":[{names}]}}');",
        artist.to_lowercase()
    );
    let out = std::process::Command::new("sqlite3").arg(folder.join("artist-notes.db")).arg(sql).output().expect("the sqlite3 program is needed for this test");
    assert!(out.status.success(), "sqlite3: {}", String::from_utf8_lossy(&out.stderr));
}

/// Chilpa's database somewhere below `dir`.
pub fn library_file(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().map(|entry| entry.path()).find_map(|path| {
        if path.is_dir() {
            return library_file(&path);
        }
        (path.extension().is_some_and(|e| e == "db") && path.file_name().is_some_and(|n| n.to_string_lossy().contains("library"))).then_some(path)
    })
}
