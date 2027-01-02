//! How long the silence between two songs is on a real renderer: GMediaRender plays to a sound server
//! with no sound card behind it, and what comes out of it is recorded and measured. One tone runs across
//! the songs, each at a level of its own, so a hole, a piece cut off and the change of song all show.
//!
//! By hand, on Linux, with `gmediarender`, `pulseaudio`, `parec` and GStreamer's "good" plugins installed:
//! `cargo test -p chiltuipa --test speakers_gap -- --ignored --nocapture`, in Chilpa's tree as
//! `scripts/setup.sh` makes it. In the workspace of this repository Chilpa is unchanged, and both ways load
//! each song. Nothing is heard. The renderer announces itself on the local network while the test runs.
#![cfg(target_os = "linux")]

mod common;

use std::io::Read;
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chilpa_api::Repeat;
use chilpa_cast::discovery::Sighting;
use chilpa_cast::registry::Network;
use chilpa_cast::Device;
use chiltuipa::app::App;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

const RATE: usize = 44_100;
const SECONDS: usize = 10;
/// The level of each song, and its rate. 441 Hz ends each of them on a whole wave.
const SONGS: [(f64, u32); 3] = [(16_000.0, 44_100), (8_000.0, 44_100), (12_000.0, 48_000)];

/// Whether this build of Chilpa tells a speaker the next song ahead.
fn told_ahead() -> bool {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../chilpa-cast/src").is_dir()
}

/// A program that ends with the test.
struct Running(Child);

impl Running {
    fn start(command: &mut Command) -> Self {
        let name = command.get_program().to_string_lossy().into_owned();
        Self(command.stdin(Stdio::null()).spawn().unwrap_or_else(|e| panic!("{name} has to be installed: {e}")))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn within<T>(what: &str, seconds: u64, mut look: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(seconds);
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The renderer, the sound server it plays to, and what has come out so far.
struct Room {
    address: SocketAddr,
    sound: Arc<Mutex<Vec<i16>>>,
    _running: [Running; 3],
}

impl Room {
    fn open(dir: &Path) -> Self {
        let socket = dir.join("sound");
        let server = format!("unix:{}", socket.display());
        // The socket lets every user in, but PulseAudio makes its runtime folder, where the socket is, private first.
        let pulse = Running::start(
            Command::new("pulseaudio")
                .args(["-n", "--daemonize=no", "--use-pid-file=no", "--exit-idle-time=-1", "--log-level=error"])
                .args(["-L", &format!("module-null-sink sink_name=room rate={RATE} channels=2")])
                .args(["-L", &format!("module-native-protocol-unix auth-anonymous=1 socket={}", socket.display())])
                .env("PULSE_RUNTIME_PATH", dir),
        );
        within("the sound server", 10, || socket.exists().then_some(()));

        // The address of this computer in its network: the renderer does not listen on 127.0.0.1. Nothing is sent.
        let probe = UdpSocket::bind("0.0.0.0:0").unwrap();
        probe.connect("192.0.2.1:9").unwrap();
        // Each renderer has a port of its own: the one before keeps its port for a while after it has ended.
        static OPENED: AtomicU16 = AtomicU16::new(0);
        let port = 49_200 + (std::process::id() % 10_000) as u16 + OPENED.fetch_add(10, Ordering::Relaxed);
        let address = SocketAddr::new(probe.local_addr().unwrap().ip(), port);
        let renderer = Running::start(
            Command::new("gmediarender")
                .args(["-f", "Measured Room", "-u", "6d656173-7572-6564-2d72-6f6f6d000435", "-p", &address.port().to_string()])
                .args(["--gstout-audiosink", "pulsesink", "--gstout-initial-volume-db", "0"])
                .env("PULSE_SERVER", &server)
                .stdout(Stdio::null()),
        );
        within("the renderer", 15, || TcpStream::connect(address).ok());

        let mut recorder = Running::start(
            Command::new("parec")
                .args(["-s", &server, "-d", "room.monitor", "--raw", "--format=s16le", "--channels=1", &format!("--rate={RATE}"), "--latency-msec=20"])
                .stdout(Stdio::piped()),
        );
        let sound = Arc::new(Mutex::new(Vec::new()));
        let (mut out, heard) = (recorder.0.stdout.take().unwrap(), sound.clone());
        std::thread::spawn(move || {
            let (mut bytes, mut odd) = ([0u8; 4096], Vec::new());
            while let Ok(count @ 1..) = out.read(&mut bytes) {
                odd.extend(&bytes[..count]);
                let whole = odd.len() / 2 * 2;
                heard.lock().unwrap().extend(odd.drain(..whole).collect::<Vec<_>>().chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]])));
            }
        });
        within("the recording", 10, || (!sound.lock().unwrap().is_empty()).then_some(()));
        Self { address, sound, _running: [recorder, renderer, pulse] }
    }
    fn recorded(&self) -> usize {
        self.sound.lock().unwrap().len()
    }
}

/// A network with the renderer in it and nothing else.
struct OneRenderer(SocketAddr);

impl Network for OneRenderer {
    fn describe(&self, location: &str, limit: Duration) -> chilpa_cast::Result<Device> {
        chilpa_cast::dlna::describe_within(location, limit)
    }
    fn search(&self, _: Duration, _: &AtomicBool) -> chilpa_cast::Result<Vec<String>> {
        Ok(vec![format!("http://{}/description.xml", self.0)])
    }
    fn players(&self, _: Duration, _: &AtomicBool) -> chilpa_cast::Result<Vec<String>> {
        Ok(Vec::new())
    }
    fn browse(&self, _: Duration, _: &AtomicBool, _: &mut dyn FnMut(Sighting) -> bool) -> chilpa_cast::Result<()> {
        Ok(())
    }
}

/// What came out between the first sound and the last.
#[derive(Debug)]
struct Measured {
    /// How much of each song was heard, in seconds.
    heard: Vec<f64>,
    /// The silence before each song but the first, in milliseconds.
    silence: Vec<f64>,
    /// How long the window showed each of these songs before it was heard, in milliseconds.
    early: Vec<f64>,
}

fn millis(samples: f64) -> f64 {
    samples * 1000.0 / RATE as f64
}

/// `shown`: how much was recorded when the window went on to each song but the first.
fn measure(sound: &[i16], shown: &[usize], songs: usize) -> Measured {
    let peak = sound.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
    assert!(peak > 1000, "the renderer played nothing: {peak}");
    // A wave of the tone is 100 samples; its highest point says which song it is, or none. The recording is not
    // in step with the tone, so where a song begins or ends a block holds a piece of a wave, which can look like
    // another song: a block counts only when the one before or after it says the same.
    let top = SONGS[0].0;
    let song = |wave: &[i16]| {
        let level = f64::from(wave.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0)) / f64::from(peak) * top;
        (0..songs).find(|n| (level - SONGS[*n].0).abs() < 1_500.0)
    };
    let blocks: Vec<_> = sound.chunks(100).map(song).collect();
    let waves: Vec<_> = (0..blocks.len())
        .map(|i| blocks[i].filter(|_| (i > 0 && blocks[i - 1] == blocks[i]) || blocks.get(i + 1) == Some(&blocks[i])))
        .collect();
    let (mut heard, mut silence, mut early) = (Vec::new(), Vec::new(), Vec::new());
    let mut ended = 0_usize;
    for n in 0..songs {
        let first = waves.iter().position(|w| *w == Some(n)).unwrap_or_else(|| panic!("song {n} was not heard"));
        let last = waves.iter().rposition(|w| *w == Some(n)).unwrap();
        heard.push(waves[first..=last].iter().filter(|w| **w == Some(n)).count() as f64 * 100.0 / RATE as f64);
        if n > 0 {
            // The longest stretch without the tone around the change of song, to the sample, with one wave more on
            // each side for a short silence in the blocks at the edge. The tone itself is near zero for a few
            // samples twice in each wave.
            let around = &sound[ended.saturating_sub(1) * 100..((first + 2) * 100).min(sound.len())];
            let longest = around.split(|v| f64::from(v.unsigned_abs()) > f64::from(peak) * 0.05).map(<[i16]>::len).max().unwrap_or(0);
            silence.push(if longest > 10 { millis(longest as f64) } else { 0.0 });
            early.push(millis((first * 100) as f64 - shown[n - 1] as f64));
        }
        ended = last;
    }
    Measured { heard, silence, early }
}

fn play(paths: &[String], dir: &Path, gapless: bool) -> Measured {
    std::fs::create_dir_all(dir).unwrap();
    let room = Room::open(dir);
    let mut app: App = common::app(true, false);
    app.api.cast_inventory_over(Arc::new(OneRenderer(room.address)));
    app.key(KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE));
    for c in "output \"Measured Room\"".chars() {
        app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    within("the renderer chosen", 20, || {
        app.tick();
        app.casting_active().then_some(())
    });
    app.api.set_shuffle(false);
    app.api.set_repeat(Repeat::Off);
    app.api.set_gapless(gapless);
    app.play_from(paths, 0);
    let (mut shown, mut started, began) = (Vec::new(), false, Instant::now());
    loop {
        app.tick();
        started |= app.now.playing;
        if app.now.index > shown.len() {
            shown.push(room.recorded());
        }
        if started && !app.now.playing && shown.len() + 1 == paths.len() {
            break;
        }
        assert!(
            began.elapsed() < Duration::from_secs(60) && app.now.error.is_empty(),
            "never over: index={} playing={} error={:?} shown={shown:?}", app.now.index, app.now.playing, app.now.error
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    app.api.set_gapless(true);
    let sound = room.sound.lock().unwrap().clone();
    measure(&sound, &shown, paths.len())
}

fn wave(level: f64, rate: u32, samples: usize) -> impl Iterator<Item = i16> {
    (0..samples).map(move |i| ((i as f64 * 441.0 / f64::from(rate) * std::f64::consts::TAU).sin() * level) as i16)
}

fn tone(path: &Path, level: f64, rate: u32) {
    let sound: Vec<u8> = wave(level, rate, rate as usize * SECONDS)
        .flat_map(|v| [v, v])
        .flat_map(i16::to_le_bytes)
        .collect();
    let title = path.file_stem().unwrap().to_string_lossy();
    common::sound(path, rate, &sound, &[("TIT2", &title), ("TPE1", "Band"), ("TALB", "Measured")]);
}

/// The measuring itself, without a renderer: a known silence is found wherever in a wave the recording starts.
#[test]
fn a_known_silence_is_measured_wherever_the_recording_starts() {
    // In samples: none, a little over one wave, and about what the renderer leaves.
    for gaps in [[0, 0], [120, 150], [0, 4_675], [5_336, 4_939]] {
        for shift in 0..100 {
            let mut sound = vec![0; 1_000 + shift];
            let mut shown = Vec::new();
            for (n, (level, _)) in SONGS.iter().enumerate() {
                if n > 0 {
                    sound.resize(sound.len() + gaps[n - 1], 0);
                    shown.push(sound.len());
                }
                sound.extend(wave(*level, RATE as u32, RATE / 10));
            }
            sound.resize(sound.len() + 1_000, 0);
            let measured = measure(&sound, &shown, SONGS.len());
            for (silence, gap) in measured.silence.iter().zip(gaps) {
                // The tone needs a few samples to rise out of the silence.
                assert!((silence - millis(gap as f64)).abs() < 0.2, "gaps={gaps:?} shift={shift}: {measured:?}");
            }
            for heard in &measured.heard {
                // Counted in whole waves of 2.3 ms; the pieces at both ends may count or not.
                assert!((heard - 0.1).abs() < 0.01, "gaps={gaps:?} shift={shift}: {measured:?}");
            }
        }
    }
}

#[test]
#[ignore = "by hand: needs gmediarender, pulseaudio and parec, and takes more than a minute"]
fn the_silence_between_songs_on_a_real_renderer() {
    let _turn = common::turn();
    let dir = common::TempDir::new(common::base_temp().join(format!("speakers-gap-{}", std::process::id())));
    let paths: Vec<String> = SONGS.iter().enumerate().map(|(n, (level, rate))| {
        let path = dir.join(format!("Song {n}.wav"));
        tone(&path, *level, *rate);
        path.display().to_string()
    }).collect();

    let say = |way: &str, m: &Measured| {
        println!("{way}: heard {:.3?} s, silence before songs 2 and 3 {:.1?} ms, in the window before it is heard {:.0?} ms", m.heard, m.silence, m.early);
    };
    let loaded = play(&paths, &dir.join("loaded"), false);
    say("each song loaded", &loaded);
    let told = play(&paths, &dir.join("told"), true);
    say(if told_ahead() { "told ahead" } else { "gapless on, but loaded (Chilpa unchanged)" }, &told);

    for measured in [&loaded, &told] {
        for heard in &measured.heard {
            // Where the rate changes, this renderer ends the song before about a tenth of a second early.
            assert!((heard - SECONDS as f64).abs() < 0.25, "a piece of a song is missing: {measured:?}");
        }
    }
    if told_ahead() {
        assert!(told.silence[0] < 1.0, "songs of one rate follow each other without a gap: {told:?}");
        assert!(loaded.silence[0] > told.silence[0], "{loaded:?} {told:?}");
    }
}
