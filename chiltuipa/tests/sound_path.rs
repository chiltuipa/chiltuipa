//! The sound path, proved: sources made here, played through Chilpa to its
//! file output, and the bytes that came out compared with the samples that
//! went in.
//!
//! The file output stores what the engine hands it, unconverted
//! (chilpa-audio's capture sink), so for PCM the proof is bit identity: every
//! byte, over the whole length, with nothing lost or added at the end or at a
//! track boundary. DSD cannot be bit identical, the file output receives
//! PCM made from it, so for DSD the test asserts what is defined: how the
//! path is announced, that it is not claimed bit-perfect, the exact length,
//! that the conversion is deterministic, and that an idle DSD stream comes
//! out near silence.
//!
//! Sources are written here: WAV is not used, FLAC is written by `flac/` (no
//! flac binary, no Python). The capture is not paced, so a few seconds of
//! audio take well under a second of wall time.

mod flac;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The facade reads its profile and the capture's place from the process
/// environment, so one test at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

struct Room {
    dir: PathBuf,
    _turn: MutexGuard<'static, ()>,
}

fn room(name: &str) -> Room {
    let turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = base_temp().join(format!("chiltuipa-sound-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (var, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")] {
        std::env::set_var(var, dir.join(folder));
    }
    // The capture is written to the temporary folder.
    // Windows has two names of its own for it.
    for name in ["TMPDIR", "TMP", "TEMP"] {
        std::env::set_var(name, &dir);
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

/// What the engine said about itself while the tracks played.
#[derive(Default, Debug)]
struct Seen {
    format: String,
    bit_perfect: bool,
    titles: Vec<String>,
}

/// Plays the files in order to the file output, to the end of the last one,
/// and gives the bytes captured.
fn play(room: &Room, files: &[PathBuf], gapless: bool) -> (Vec<u8>, Seen) {
    // A capture left by an earlier play must not be able to stand in for this one.
    let _ = std::fs::remove_file(room.dir.join("chilpa-capture.raw"));
    let mut api = chiltuipa::services::new_facade();
    api.set_gapless(gapless);
    let paths: Vec<String> = files.iter().map(|p| p.display().to_string()).collect();
    assert_eq!(api.play_tracks(&paths, "file:capture", false).len(), files.len());
    assert!(api.set_stop_after(Some(files.len() - 1)));
    let mut seen = Seen::default();
    let limit = Instant::now() + Duration::from_secs(60);
    let mut started = false;
    loop {
        let now = api.poll();
        if !now.format.is_empty() {
            started = true;
            seen.format = now.format.clone();
            seen.bit_perfect = now.bit_perfect;
        }
        if started && seen.titles.last() != Some(&now.title) && !now.title.is_empty() {
            seen.titles.push(now.title.clone());
        }
        assert!(now.error.is_empty(), "the engine reported: {}", now.error);
        if started && !now.playing {
            break;
        }
        assert!(Instant::now() < limit, "playback never ended; saw {seen:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
    api.stop();
    drop(api);
    let captured = std::fs::read(room.dir.join("chilpa-capture.raw")).expect("the capture file");
    (captured, seen)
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

/// Stereo test audio of `frames` frames at `bps` bits: a full-scale noise in
/// the left channel (every bit position is used), a tone with the extremes of
/// the range in the right, and a few full-scale jumps in both.
fn signal(seed: u64, frames: usize, bps: u32) -> [Vec<i32>; 2] {
    let max = (1i64 << (bps - 1)) - 1;
    let min = -(1i64 << (bps - 1));
    let mut rng = Rng(seed);
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    for i in 0..frames {
        let noise = (rng.next() % (1 << bps)) as i64 + min;
        let tone = ((i as f64 * 0.05).sin() * max as f64) as i64;
        let (l, r) = match i % 5003 {
            0 => (max, min),
            1 => (min, max),
            _ => (noise, tone),
        };
        left.push(l as i32);
        right.push(r as i32);
    }
    [left, right]
}

fn flac_file(dir: &Path, name: &str, audio: &[Vec<i32>; 2], rate: u32, bps: u32) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, flac::encode(audio, rate, bps)).unwrap();
    path
}

/// The bytes the file output holds for these samples: 16 bits as they are;
/// 24 bits in whatever the engine carries them in, found from the capture's
/// own length and then checked sample by sample.
fn expected(audio: &[Vec<i32>; 2], bytes_per_sample: usize, bps: u32) -> Vec<u8> {
    let mut out = Vec::new();
    for i in 0..audio[0].len() {
        for channel in audio {
            let s = channel[i];
            match (bps, bytes_per_sample) {
                (16, 2) => out.extend((s as i16).to_le_bytes()),
                (24, 3) => out.extend(&s.to_le_bytes()[..3]),
                // 24 bits left-justified in 32, the low byte zero.
                (24, 4) => out.extend((s << 8).to_le_bytes()),
                _ => panic!("no layout for {bps} bits in {bytes_per_sample} bytes"),
            }
        }
    }
    out
}

fn assert_identical(captured: &[u8], audio: &[Vec<i32>; 2], bps: u32, seen: &Seen) {
    let frames = audio[0].len();
    assert!(captured.len().is_multiple_of(frames * 2), "{} bytes for {frames} frames; {seen:?}", captured.len());
    let want = expected(audio, captured.len() / (frames * 2), bps);
    assert_eq!(captured.len(), want.len(), "length differs: {seen:?}");
    if let Some(at) = captured.iter().zip(&want).position(|(a, b)| a != b) {
        panic!("first differing byte at {at} (frame {}) of {}; {seen:?}", at / (want.len() / frames), want.len());
    }
    assert!(seen.bit_perfect, "the path was not announced bit-perfect: {seen:?}");
}

fn one_track(name: &str, rate: u32, bps: u32, frames: usize) {
    let room = room(name);
    let audio = signal(0x5eed_0000 + u64::from(rate) + u64::from(bps), frames, bps);
    let file = flac_file(&room.dir, "track.flac", &audio, rate, bps);
    let (captured, seen) = play(&room, &[file], true);
    assert_identical(&captured, &audio, bps, &seen);
}

#[test]
#[ignore = "run by sound.yml (cargo test --test sound_path -- --ignored), not twice by ci.yml"]
fn flac_16_bit_44_1_khz_is_bit_identical() {
    one_track("16-44", 44_100, 16, 3 * 44_100 + 17);
}

#[test]
#[ignore = "run by sound.yml (cargo test --test sound_path -- --ignored), not twice by ci.yml"]
fn flac_24_bit_96_khz_is_bit_identical() {
    one_track("24-96", 96_000, 24, 2 * 96_000 + 301);
}

#[test]
#[ignore = "run by sound.yml (cargo test --test sound_path -- --ignored), not twice by ci.yml"]
fn flac_24_bit_192_khz_is_bit_identical() {
    one_track("24-192", 192_000, 24, 192_000 + 1_001);
}

#[test]
#[ignore = "run by sound.yml (cargo test --test sound_path -- --ignored), not twice by ci.yml"]
fn a_gapless_album_loses_and_adds_nothing_at_the_boundary() {
    let room = room("gapless");
    // Lengths that are not a multiple of the block size, so the boundary
    // falls inside a block of the engine and of the decoder.
    let first = signal(0xa1b2_c3d4, 2 * 44_100 + 1_234, 16);
    let second = signal(0x0f0e_0d0c, 44_100 + 4_321, 16);
    let files = [
        flac_file(&room.dir, "1 first.flac", &first, 44_100, 16),
        flac_file(&room.dir, "2 second.flac", &second, 44_100, 16),
    ];
    let (captured, seen) = play(&room, &files, true);
    let joined = [
        [first[0].clone(), second[0].clone()].concat(),
        [first[1].clone(), second[1].clone()].concat(),
    ];
    assert_eq!(seen.titles.len(), 2, "both tracks were announced: {seen:?}");
    assert_identical(&captured, &joined, 16, &seen);
}

/// A DSF file of 2 channels, DSD64, `samples` one-bit samples per channel,
/// block size 4096, bit pattern from `fill`.
fn dsf(path: &Path, samples: u64, mut fill: impl FnMut() -> u8) {
    let block = 4096usize;
    let per_channel = ((samples / 8) as usize).div_ceil(block) * block;
    let data_len = per_channel * 2;
    let data_chunk = 12 + data_len as u64;
    let mut out = Vec::new();
    out.extend(b"DSD ");
    out.extend(28u64.to_le_bytes());
    out.extend((28 + 52 + data_chunk).to_le_bytes());
    out.extend(0u64.to_le_bytes());
    out.extend(b"fmt ");
    out.extend(52u64.to_le_bytes());
    out.extend(1u32.to_le_bytes()); // format version
    out.extend(0u32.to_le_bytes()); // DSD raw
    out.extend(2u32.to_le_bytes()); // stereo
    out.extend(2u32.to_le_bytes()); // channels
    out.extend(2_822_400u32.to_le_bytes());
    out.extend(1u32.to_le_bytes()); // one bit per sample
    out.extend(samples.to_le_bytes());
    out.extend((block as u32).to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend(b"data");
    out.extend(data_chunk.to_le_bytes());
    out.extend((0..data_len).map(|_| fill()));
    std::fs::write(path, out).unwrap();
}

#[test]
#[ignore = "run by sound.yml (cargo test --test sound_path -- --ignored), not twice by ci.yml"]
fn dsf_reaches_the_file_output_as_announced_pcm() {
    let room = room("dsf");
    let seconds = 2u64;
    let samples = 2_822_400 * seconds;
    let file = room.dir.join("idle.dsf");
    // 0x69 is a balanced pattern: DSD's way of saying zero.
    dsf(&file, samples, || 0x69);
    let (first, seen) = play(&room, std::slice::from_ref(&file), false);
    // Native DSD or DoP would keep the one-bit data; the file output takes
    // PCM, so this is a conversion and must not be called bit-perfect.
    assert!(seen.format.contains("DSD64 · PCM at 88200 Hz"), "announced {:?}", seen.format);
    assert!(!seen.bit_perfect, "a conversion was called bit-perfect: {seen:?}");
    // The length is defined: 88200 frames a second, whatever the sample size.
    let frames = 88_200 * seconds as usize;
    assert!(first.len().is_multiple_of(frames * 2), "{} bytes is not a whole sample size for {frames} frames", first.len());
    let width = first.len() / (frames * 2);
    assert!((2..=4).contains(&width), "sample width {width}");
    // An idle stream is silence: no sample beyond a small fraction of full scale
    // once the filter has settled (skip the first tenth of a second).
    let loud = first.chunks(width).skip(2 * 8_820).map(sample).map(i64::abs).max().unwrap();
    let full = 1i64 << (8 * width - 1);
    assert!(loud * 1000 < full, "idle DSD came out at {loud} of {full}");

    // Noise-like bits: the conversion has to give the same bytes every time.
    let mut rng = Rng(0xd5d5);
    let noisy = room.dir.join("noisy.dsf");
    dsf(&noisy, samples, || rng.next() as u8);
    let (a, _) = play(&room, std::slice::from_ref(&noisy), false);
    let (b, _) = play(&room, &[noisy], false);
    assert_eq!(a.len(), first.len());
    assert!(a == b, "two conversions of the same DSD differ");
    // For a comparison between machines: the same bits go in everywhere.
    if let Some(keep) = std::env::var_os("CHILTUIPA_KEEP_SOUND") {
        std::fs::write(keep, &a).unwrap();
    }
    // A stream of random bits is not silence: a conversion that returned zeros would
    // pass the checks above; this one does not.
    let peak = a.chunks(width).skip(2 * 8_820).map(sample).map(i64::abs).max().unwrap();
    assert!(peak * 100 > full, "noisy DSD came out as silence: peak {peak} of {full}");
}

/// A little-endian signed sample of 2 to 4 bytes.
fn sample(bytes: &[u8]) -> i64 {
    let mut v = 0i64;
    for (i, b) in bytes.iter().enumerate() {
        v |= i64::from(*b) << (8 * i);
    }
    let bits = 8 * bytes.len();
    v << (64 - bits) >> (64 - bits)
}

/// The temporary folder as the run started with it: a test sets TMPDIR to its
/// own folder, and the next one must not nest inside that.
fn base_temp() -> PathBuf {
    static BASE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BASE.get_or_init(std::env::temp_dir).clone()
}
