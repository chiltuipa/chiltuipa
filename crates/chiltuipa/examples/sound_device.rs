//! A "device" for audioproof: plays the file it is given through Chilpa's file
//! output (no sound card, no display) and writes what came out as a WAV file,
//! so that `audioproof ... --command "sound_device ... {input} {output}"` can
//! measure the calculation (DSD to PCM, volume) and nothing else.
//!
//! - `sound_device dsd INPUT.dsf OUTPUT.wav`: DSD in, the PCM the engine makes out.
//! - `sound_device volume PERCENT INPUT.wav OUTPUT.wav`: PCM through the player's
//!   volume (1 to 100), PCM out at the same rate.
//!
//! The capture stores what the engine hands the output, unconverted, so the
//! sample width follows from the length: 16, 24 or 32 bits, 24 either packed
//! or left-justified in 32. The output WAV is always 32-bit integer, with a
//! 16 or 24-bit capture shifted up, which is exact.
//!
//! `SOUND_DEVICE_FAULT=bits16` (low 16 bits of every 32-bit sample cleared, as a 16-bit
//! path would) or `SOUND_DEVICE_FAULT=level` (0.1 dB too low) plants a fault in the
//! output, to show that the measurement turns red. Nothing sets it by default.
//!
//! `CHILPA_DEV=1` is set here: `file:` outputs exist only then.

use chilpa_api::Chilpa;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn main() {
    if let Err(e) = run() {
        eprintln!("sound_device: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (percent, input, output) = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["dsd", i, o] => (100u8, i, o),
        ["volume", p, i, o] => (p.parse().map_err(|_| format!("volume {p:?} is not a number"))?, i, o),
        _ => return Err("usage: sound_device dsd IN.dsf OUT.wav | sound_device volume PERCENT IN.wav OUT.wav".into()),
    };
    if !(1..=100).contains(&percent) {
        return Err(format!("volume {percent} is outside 1 to 100"));
    }
    let (frames, channels, rate_in) = describe(Path::new(input))?;
    // A private place for the profile and the capture; nothing of the user's is read.
    let work = std::env::temp_dir().join(format!("chiltuipa-sound-device-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    for (var, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")] {
        std::env::set_var(var, work.join(folder));
    }
    std::env::set_var("TMPDIR", &work);
    std::env::set_var("CHILPA_DEV", "1");
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
    std::env::remove_var("CHILPA_CAPTURE_REALTIME");
    let result = play_and_write(&work, input, output, percent, frames, channels, rate_in);
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// Frames at the output rate, channels and the rate of the output.
fn describe(path: &Path) -> Result<(usize, usize, u32), String> {
    let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let le32 = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    if b.starts_with(b"DSD ") && b.len() >= 92 {
        // 28 byte header, then "fmt ": channels at 52, rate at 56, samples per channel at 64.
        let (channels, rate) = (le32(52) as usize, le32(56));
        let samples = u64::from_le_bytes(b[64..72].try_into().unwrap());
        // DSD64 gives PCM at 88200 Hz: 32 one-bit samples make one frame.
        return Ok(((samples / 32) as usize, channels, rate / 32));
    }
    if b.starts_with(b"RIFF") && b.len() >= 44 {
        let (mut at, mut channels, mut rate, mut data) = (12, 0, 0, 0);
        while at + 8 <= b.len() {
            let len = le32(at + 4) as usize;
            match &b[at..at + 4] {
                b"fmt " => {
                    channels = u16::from_le_bytes([b[at + 10], b[at + 11]]) as usize;
                    rate = le32(at + 12);
                    let bits = u16::from_le_bytes([b[at + 22], b[at + 23]]) as usize;
                    data = bits / 8 * channels;
                }
                b"data" => return Ok((len.min(b.len() - at - 8) / data.max(1), channels, rate)),
                _ => {}
            }
            at += 8 + len + (len & 1);
        }
    }
    Err(format!("{}: neither a DSF nor a WAV file", path.display()))
}

fn play_and_write(work: &Path, input: &str, output: &str, percent: u8, frames: usize, channels: usize, rate: u32) -> Result<(), String> {
    let mut api = Chilpa::new();
    if percent < 100 {
        api.set_player_volume(percent);
    }
    let found = api.play_tracks(&[input.to_string()], "file:capture", false);
    if found.len() != 1 {
        return Err("the engine did not take the file".into());
    }
    api.set_stop_after(Some(0));
    let limit = Instant::now() + Duration::from_secs(300);
    let mut started = false;
    loop {
        let now = api.poll();
        started |= !now.format.is_empty();
        if !now.error.is_empty() {
            return Err(format!("the engine reported: {}", now.error));
        }
        if started && !now.playing {
            break;
        }
        if Instant::now() > limit {
            return Err("playback never ended".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    api.stop();
    drop(api);
    let raw = std::fs::read(work.join("chilpa-capture.raw")).map_err(|e| format!("no capture: {e}"))?;
    // A mono source comes out as the same sound on two channels; only the first is kept.
    let (stored, width) = [channels, 2]
        .into_iter()
        .flat_map(|c| [2usize, 3, 4].map(move |w| (c, w)))
        .find(|(c, w)| raw.len() == frames * c * w)
        .ok_or_else(|| format!("{} bytes do not fit {frames} frames of {channels} channels", raw.len()))?;
    // 24 bits in 4 bytes are left-justified (low byte zero), so 3 and 4 bytes both shift to 32.
    let data_len = (frames * channels * 4) as u32;
    let mut out: Vec<u8> = Vec::with_capacity(data_len as usize + 44);
    out.extend(b"RIFF");
    out.extend((36 + data_len).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend((channels as u16).to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * channels as u32 * 4).to_le_bytes());
    out.extend(((channels * 4) as u16).to_le_bytes());
    out.extend(32u16.to_le_bytes());
    out.extend(b"data");
    out.extend(data_len.to_le_bytes());
    let fault = std::env::var("SOUND_DEVICE_FAULT").unwrap_or_default();
    if !matches!(fault.as_str(), "" | "bits16" | "level") {
        return Err(format!("SOUND_DEVICE_FAULT={fault:?} is not bits16 or level"));
    }
    let lower = 10f64.powf(-0.1 / 20.0);
    for (i, s) in raw.chunks(width).enumerate() {
        if i % stored >= channels {
            continue;
        }
        let mut v = [0u8; 4];
        v[4 - width..].copy_from_slice(s);
        let sample = i32::from_le_bytes(v);
        let sample = match fault.as_str() {
            "bits16" => sample & !0xffff,
            "level" => (f64::from(sample) * lower).round() as i32,
            _ => sample,
        };
        out.extend(sample.to_le_bytes());
    }
    std::fs::write(PathBuf::from(output), out).map_err(|e| e.to_string())
}
