//! Streaming renderer turning a `MixSheet` (or a live sequence of `AudioSource`s) into one
//! continuous stream with bounded memory.
//!
//! Between changes, the active song passes through `chilpa-chiltuipa-mixer::Mixer` untouched
//! (bit-identical when gain is `1.0`). Blends of at least `SHORTEST_SECONDS` (1 s) that
//! explicitly fade out and swap the bass near the middle use `Mixer::crossfade` directly.
//! `joined`, `last_hit`, `clean_cut`, `echo_and_drop`, overlaps without a fade-out or bass
//! swap, and short fades (`< 1 s`) are rendered frame-accurately on the change clock with
//! micro-windowed repeats, a continuous LR4 wet-bus high-pass filter, edge blending on bass
//! crossovers, and a peak guard. A song that is played faster or slower is stretched before it
//! reaches the buffer of its deck (`pace.rs`), so all of this counts in frames that are heard.
use crate::convert::validate_supported;
use crate::echo::{validate_repeats_for_format, EchoBus, Lr4Highpass, Lr4Lowpass, PeakGuard, RepeatCapture};
use crate::error::{Error, Result};
use crate::pace::{leave_seconds, Pace};
use crate::resample::Resampler;
use crate::source::{normalize_channels, AudioFormat, AudioSource, FileSource, ReadState};
use crate::wav::StreamSink;
use chilpa_chiltuipa_dj::{Change, Kind, MixSheet, Point};
use chilpa_chiltuipa_mixer::{Deck, Format as MixerFormat, Mixer, BASS_HZ, GAIN_SECONDS, SHORTEST_SECONDS};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Chunk size pulled/emitted per iteration (frames).
const BLOCK_FRAMES: usize = 2048;
/// Target decoded lookahead retained per deck so unexpected EOF/failure can fade out cleanly.
const LOOKAHEAD_SECONDS: f64 = 1.2;
/// Maximum wall-clock wait when a source reports `Waiting` with no reserve audio left.
const DEFAULT_STALL_TIMEOUT: Duration = Duration::from_secs(2);
/// Smooth anti-click fade length when a source ends early.
const FAILOVER_FADE_MS: f64 = 25.0;
/// Maximum blend length at the edges of an LR4 bass crossover on the change clock.
const BASS_EDGE_MS: f64 = 50.0;
/// Allowed slack (seconds) when checking a sheet's written duration against a file's reported length.
const DURATION_SLACK_SECONDS: f64 = 0.1;

/// Options for rendering a sheet or stream.
#[derive(Debug, Clone)]
pub struct RenderOptions {
    /// Output sample rate. `None` uses the first song's rate.
    pub rate: Option<u32>,
    /// Output channel count. `None` uses stereo (2) for multi-song mixes, or native for `pass`.
    pub channels: Option<usize>,
    /// Base directory for relative paths inside a `MixSheet`.
    pub base_dir: Option<PathBuf>,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self { rate: None, channels: Some(2), base_dir: None }
    }
}

/// Summary of one rendered transition.
#[derive(Debug, Clone)]
pub struct ChangeReport {
    pub index: usize,
    pub kind: Kind,
    pub reason: String,
    pub leave_begin: f64,
    pub leave_end: f64,
    pub enter_after: f64,
    pub enter_from: f64,
    /// True if the source ended or stalled before the planned change point.
    pub fallback_early: bool,
    /// True if the change ran through `chilpa-chiltuipa-mixer::Mixer::crossfade`.
    pub used_mixer_crossfade: bool,
}

/// Result summary returned after rendering completes.
#[derive(Debug, Clone)]
pub struct RenderReport {
    pub rate: u32,
    pub channels: usize,
    pub total_frames: u64,
    pub peak: f64,
    pub changes: Vec<ChangeReport>,
}

/// Buffered, channel-normalized, resampled streaming deck wrapping one [`AudioSource`].
pub struct DeckReader {
    source: Box<dyn AudioSource>,
    in_ch: usize,
    out_ch: usize,
    out_rate: u32,
    resampler: Resampler,
    /// Interleaved samples at `(out_rate, out_ch)` waiting to be consumed.
    buf: VecDeque<f64>,
    raw_scratch: Vec<f64>,
    norm_scratch: Vec<f64>,
    rs_scratch: Vec<f64>,
    /// Position of the next frame to be popped from `buf`, in output-rate frames that are heard, from file start.
    /// As long as the song has its own speed that is its place in the file.
    pos_frames: u64,
    /// The speeds of the song, when it is played faster or slower anywhere.
    pace: Option<Pace>,
    /// True once the underlying source reached EOF, failed, or stalled out.
    exhausted: bool,
    /// Failure message if the source ended with an error or stall.
    failed: Option<String>,
    /// Desired lookahead buffer size in frames.
    lookahead_frames: usize,
    /// Maximum wall-clock wait when the source reports `Waiting` and no reserve remains.
    stall_timeout: Duration,
}

impl DeckReader {
    /// Wraps any [`AudioSource`] with channel normalization and exact-rational resampling.
    pub fn new(source: Box<dyn AudioSource>, out_rate: u32, out_ch: usize) -> Self {
        let fmt = source.format();
        let resampler = Resampler::new(fmt.rate, out_rate, out_ch);
        let lookahead_frames = (f64::from(out_rate) * LOOKAHEAD_SECONDS).round() as usize;
        Self {
            source,
            in_ch: fmt.channels,
            out_ch,
            out_rate,
            resampler,
            buf: VecDeque::new(),
            raw_scratch: vec![0.0_f64; BLOCK_FRAMES * fmt.channels],
            norm_scratch: Vec::new(),
            rs_scratch: Vec::new(),
            pos_frames: 0,
            pace: None,
            exhausted: false,
            failed: None,
            lookahead_frames,
            stall_timeout: DEFAULT_STALL_TIMEOUT,
        }
    }

    pub fn out_rate(&self) -> u32 { self.out_rate }
    pub fn out_channels(&self) -> usize { self.out_ch }
    pub fn pos_frames(&self) -> u64 { self.pos_frames }
    pub fn buffered_frames(&self) -> usize { self.buf.len() / self.out_ch }
    pub fn is_exhausted(&self) -> bool { self.exhausted }
    pub fn is_done(&self) -> bool { self.exhausted && self.buf.is_empty() }
    pub fn failed(&self) -> Option<&str> { self.failed.as_deref() }
    pub fn lookahead_frames(&self) -> usize { self.lookahead_frames }

    /// Advances the deck to `target_frame` (in output-rate frames), seeking when possible.
    pub fn skip_to(&mut self, target_frame: u64) {
        if target_frame <= self.pos_frames {
            return;
        }
        let in_rate = self.source.format().rate;
        let in_target = (u128::from(target_frame) * u128::from(in_rate) / u128::from(self.out_rate)) as u64;
        // Try seeking when jumping more than 2 seconds ahead.
        if target_frame - self.pos_frames > u64::from(self.out_rate) * 2
            && self.source.seek_frame(in_target).unwrap_or(false)
        {
            self.resampler.reset();
            self.buf.clear();
            self.pos_frames = target_frame;
            self.exhausted = false;
            return;
        }
        // Otherwise discard frames through the streaming pipeline (guarantees sample-exactness).
        let mut drop_buf = vec![0.0_f64; BLOCK_FRAMES * self.out_ch];
        while self.pos_frames < target_frame && !self.is_done() {
            let need = (target_frame - self.pos_frames).min(BLOCK_FRAMES as u64) as usize;
            let got = self.pull_frames(&mut drop_buf[..need * self.out_ch]);
            if got == 0 {
                break;
            }
        }
    }

    /// From the next frame on the song is played at these speeds.
    fn set_pace(&mut self, mut pace: Pace) -> Result<()> {
        let ahead: Vec<f64> = std::mem::take(&mut self.buf).into();
        pace.push(&ahead, &mut self.buf)?;
        if self.exhausted {
            pace.end(&mut self.buf)?;
        }
        self.pace = Some(pace);
        Ok(())
    }

    /// The position at which the song reaches `begin_frame` of its file and the next change begins.
    ///
    /// Behind a change of speed it is known when that part of the song is in the buffer. Until then the answer is a
    /// position behind the buffer.
    fn leaves_at(&self, begin_frame: u64) -> u64 {
        match &self.pace {
            None => begin_frame,
            Some(pace) => pace.leaves_at().unwrap_or(self.pos_frames + self.buffered_frames() as u64 + 1),
        }
    }

    /// The place in the file of the next frame to be popped; `None` while the song is still on the way back to its own
    /// speed.
    fn song_frame(&self) -> Option<u64> {
        match &self.pace {
            None => Some(self.pos_frames),
            Some(pace) => pace.song_frame(self.pos_frames),
        }
    }

    /// Hands resampled frames on to the buffer, at the speed of the song.
    fn buffer_scratch(&mut self) {
        let done = match self.pace.as_mut() {
            Some(pace) => pace.push(&self.rs_scratch, &mut self.buf),
            None => {
                self.buf.extend(self.rs_scratch.iter().copied());
                Ok(())
            }
        };
        self.stop_on(done);
    }

    /// A song that cannot be played on ends here, and the next one comes in.
    fn stop_on(&mut self, done: Result<()>) {
        if let Err(e) = done {
            self.exhausted = true;
            self.failed = Some(e.to_string());
        }
    }

    /// Fills the lookahead buffer up to at least `want_frames` (or until source ends/stalls).
    /// When `Waiting` arrives while frames are buffered above `min_reserve`, returns immediately
    /// without marking the source exhausted so playback continues smoothly from the buffer.
    pub fn fill_to_with_reserve(&mut self, want_frames: usize, min_reserve: usize) {
        let mut wait_start: Option<Instant> = None;
        let mut yields = 0usize;
        while self.buffered_frames() < want_frames && !self.exhausted {
            match self.source.read_frames(&mut self.raw_scratch) {
                ReadState::Frames(0) => {
                    self.flush_resampler();
                    self.exhausted = true;
                    break;
                }
                ReadState::Frames(n) => {
                    wait_start = None;
                    yields = 0;
                    self.norm_scratch.clear();
                    normalize_channels(&self.raw_scratch[..n * self.in_ch], self.in_ch, self.out_ch, &mut self.norm_scratch);
                    self.rs_scratch.clear();
                    self.resampler.process(&self.norm_scratch, &mut self.rs_scratch);
                    self.buffer_scratch();
                }
                ReadState::Waiting => {
                    // Keep playing from what is already buffered instead of failing early on waits.
                    if self.buffered_frames() > min_reserve {
                        break;
                    }
                    let start = *wait_start.get_or_insert_with(Instant::now);
                    if start.elapsed() >= self.stall_timeout {
                        self.flush_resampler();
                        self.exhausted = true;
                        self.failed = Some("source timed out waiting for audio".to_string());
                        break;
                    }
                    if yields < 8 {
                        yields += 1;
                        std::thread::yield_now();
                    } else {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
                ReadState::Ended => {
                    self.flush_resampler();
                    self.exhausted = true;
                    break;
                }
                ReadState::Failed(msg) => {
                    self.flush_resampler();
                    self.exhausted = true;
                    self.failed = Some(msg);
                    break;
                }
            }
        }
    }

    /// Fills the lookahead buffer up to at least `want_frames` (or until source ends/stalls).
    pub fn fill_to(&mut self, want_frames: usize) {
        self.fill_to_with_reserve(want_frames, 0);
    }

    fn flush_resampler(&mut self) {
        self.rs_scratch.clear();
        self.resampler.flush(&mut self.rs_scratch);
        self.buffer_scratch();
        if let Some(pace) = self.pace.as_mut() {
            let done = pace.end(&mut self.buf);
            self.stop_on(done);
        }
    }

    /// Pops up to `out.len() / out_ch` already-buffered frames without pulling from the source.
    fn pull_buffered_frames(&mut self, out: &mut [f64]) -> usize {
        let want_frames = out.len() / self.out_ch;
        let avail_frames = self.buffered_frames();
        let take_frames = want_frames.min(avail_frames);
        let take_samples = take_frames * self.out_ch;
        for slot in out.iter_mut().take(take_samples) {
            *slot = self.buf.pop_front().unwrap_or(0.0);
        }
        self.pos_frames += take_frames as u64;
        take_frames
    }

    /// Pulls up to `out.len() / out_ch` frames from the lookahead buffer, refilling first.
    pub fn pull_frames(&mut self, out: &mut [f64]) -> usize {
        let want_frames = out.len() / self.out_ch;
        if want_frames == 0 {
            return 0;
        }
        let target = want_frames.max(self.lookahead_frames);
        self.fill_to(target);
        self.pull_buffered_frames(out)
    }

    /// Reads exactly one frame if available (after refilling).
    pub fn pull_one_frame(&mut self, out: &mut [f64]) -> bool {
        if self.buffered_frames() == 0 && !self.exhausted {
            self.fill_to(self.lookahead_frames);
        }
        if self.buffered_frames() == 0 {
            return false;
        }
        for slot in out.iter_mut().take(self.out_ch) {
            *slot = self.buf.pop_front().unwrap_or(0.0);
        }
        self.pos_frames += 1;
        true
    }
}

/// Builds a `Mixer` whose live deck (`Deck::A`) is already settled at `gain` with no ramp left.
fn mixer_at_gain(fmt: MixerFormat, gain: f64) -> Result<Mixer> {
    let mut mixer = Mixer::new(fmt).map_err(|e| Error::Mixer(e.to_string()))?;
    if gain != 1.0 {
        mixer.set_gain(Deck::A, gain).map_err(|e| Error::Mixer(e.to_string()))?;
        let mut left = (f64::from(fmt.rate) * GAIN_SECONDS) as usize + 1;
        let zeros = vec![0.0_f64; BLOCK_FRAMES * fmt.channels];
        let mut scratch = vec![0.0_f64; BLOCK_FRAMES * fmt.channels];
        while left > 0 {
            let step = left.min(BLOCK_FRAMES);
            let n = step * fmt.channels;
            mixer.process(&zeros[..n], &[], &mut scratch[..n]);
            left -= step;
        }
    }
    Ok(mixer)
}

/// Evaluates a piecewise-linear control curve (`Point` list) at `t` seconds.
///
/// Matches `chilpa-chiltuipa-dj`'s specification: starts at `start_value`, moves in straight
/// lines between points, and holds the last point's value afterwards.
fn eval_curve(points: &[Point], t: f64, start_value: f64) -> f64 {
    let Some(first) = points.first() else { return start_value };
    if t <= 0.0 {
        return start_value;
    }
    if t <= first.at {
        if first.at <= 0.0 {
            return first.value;
        }
        let frac = (t / first.at).clamp(0.0, 1.0);
        return start_value + (first.value - start_value) * frac;
    }
    let mut prev = first;
    for pt in &points[1..] {
        if t <= pt.at {
            let span = pt.at - prev.at;
            if span <= 0.0 {
                return pt.value;
            }
            let frac = ((t - prev.at) / span).clamp(0.0, 1.0);
            return prev.value + (pt.value - prev.value) * frac;
        }
        prev = pt;
    }
    prev.value
}

fn eval_enter_curve(points: &[Point], t: f64, enter_after: f64) -> f64 {
    let Some(first) = points.first() else { return 1.0 };
    if t <= first.at {
        let _ = enter_after;
        return first.value;
    }
    eval_curve(points, t, first.value)
}

/// Resolves a song path relative to `base_dir` if it is not absolute.
pub fn resolve_song_path(file: &str, base_dir: Option<&Path>) -> PathBuf {
    let p = Path::new(file);
    if p.is_absolute() {
        p.to_path_buf()
    } else if let Some(dir) = base_dir {
        dir.join(p)
    } else {
        p.to_path_buf()
    }
}

/// Verifies one song's written `duration` against `src` when the source reports an exact length.
///
/// Returns the duration to store in the checked sheet (`Some(actual)` when `written` was missing
/// and `src` reports an exact length; `written` unchanged when `src` is an estimate or missing).
pub fn check_song_duration(song_index: usize, written: Option<f64>, src: &dyn AudioSource) -> Result<Option<f64>> {
    if !src.duration_is_exact() {
        return Ok(written);
    }
    let Some(actual) = src.total_duration_seconds() else {
        return Ok(written);
    };
    match written {
        None => Ok(Some(actual)),
        Some(w) if w > actual + DURATION_SLACK_SECONDS => Err(Error::BadSheet(format!(
            "songs[{song_index}].duration ({w:.3} s) is longer than the file ({actual:.3} s)"
        ))),
        Some(_) => Ok(written),
    }
}

/// Validates a file-backed `MixSheet` before any output file is created.
///
/// Checks exact durations reported by each file, fills missing exact durations, validates the
/// sheet rules, checks supported features (the `music` hook), validates output rate and
/// channels, and enforces repeat caps before returning the prepared sheet and output format.
pub fn prepare_sheet_files(sheet: &MixSheet, opts: &RenderOptions) -> Result<(MixSheet, u32, usize)> {
    let mut checked = sheet.clone();
    checked.check().map_err(|e| Error::BadSheet(e.to_string()))?;
    validate_supported(&checked)?;
    let mut first_rate = None;
    for (i, song) in checked.songs.iter_mut().enumerate() {
        let path = resolve_song_path(&song.file, opts.base_dir.as_deref());
        let src = FileSource::open(&path)?;
        if first_rate.is_none() {
            first_rate = Some(src.format().rate);
        }
        song.duration = check_song_duration(i, song.duration, &src)?;
    }
    checked.check().map_err(|e| Error::BadSheet(e.to_string()))?;
    validate_supported(&checked)?;
    let out_rate = opts.rate.or(first_rate).ok_or(Error::NoSongs)?;
    let out_ch = opts.channels.unwrap_or(2);
    if !(8_000..=768_000).contains(&out_rate) {
        return Err(Error::BadRate(out_rate));
    }
    if !(1..=8).contains(&out_ch) {
        return Err(Error::BadChannels(out_ch));
    }
    for (idx, change) in checked.changes.iter().enumerate() {
        validate_repeats_for_format(idx, &change.repeats, out_rate, out_ch)?;
    }
    Ok((checked, out_rate, out_ch))
}

/// Renders a validated `MixSheet` backed by local files into any [`StreamSink`].
pub fn render_sheet_files(sheet: &MixSheet, opts: &RenderOptions, sink: Box<dyn StreamSink + '_>) -> Result<RenderReport> {
    let (checked, out_rate, out_ch) = prepare_sheet_files(sheet, opts)?;
    let render_opts = RenderOptions { rate: Some(out_rate), channels: Some(out_ch), base_dir: opts.base_dir.clone() };
    let base_dir = opts.base_dir.clone();
    let mut opener = move |song_idx: usize, file: &str| -> Result<Box<dyn AudioSource>> {
        let _ = song_idx;
        let path = resolve_song_path(file, base_dir.as_deref());
        Ok(Box::new(FileSource::open(&path)?))
    };
    render_sheet_with_sources(&checked, &render_opts, sink, &mut opener)
}

/// Renders a `MixSheet` using an arbitrary [`AudioSource`] factory (for tests, servers, or plugins).
///
/// Only two sources are kept open at a time so memory stays strictly constant across lists
/// of any length.
pub fn render_sheet_with_sources<F>(
    sheet: &MixSheet,
    opts: &RenderOptions,
    mut sink: Box<dyn StreamSink + '_>,
    open_source: &mut F,
) -> Result<RenderReport>
where
    F: FnMut(usize, &str) -> Result<Box<dyn AudioSource>>,
{
    sheet.check().map_err(|e| Error::BadSheet(e.to_string()))?;
    validate_supported(sheet)?;
    if sheet.songs.is_empty() {
        return Err(Error::NoSongs);
    }

    let first_src = open_source(0, &sheet.songs[0].file)?;
    let first_fmt = first_src.format();
    let out_rate = opts.rate.unwrap_or(first_fmt.rate);
    let out_ch = opts.channels.unwrap_or(2);
    if !(8_000..=768_000).contains(&out_rate) {
        return Err(Error::BadRate(out_rate));
    }
    if !(1..=8).contains(&out_ch) {
        return Err(Error::BadChannels(out_ch));
    }
    // Validate all repeat sample counts before opening further sources or capturing audio.
    for (idx, change) in sheet.changes.iter().enumerate() {
        validate_repeats_for_format(idx, &change.repeats, out_rate, out_ch)?;
    }

    // Track the active curve gain separately from the song's own gain factor so that a
    // subsequent change's `leave.gain` starts from `cur_curve_gain` and multiplies by
    // `cur_song_gain` only (never double-multiplying by the prior change's `enter.gain`).
    let mut cur_curve_gain = 1.0_f64;
    let mut cur_song_gain = sheet.songs[0].gain;
    let mut cur_effective_gain = cur_curve_gain * cur_song_gain;
    let mut mixer = mixer_at_gain(MixerFormat { rate: out_rate, channels: out_ch }, cur_effective_gain.min(4.0))?;
    let mut cur = DeckReader::new(first_src, out_rate, out_ch);
    if let Some(pace) = Pace::of_song(sheet, 0, 0, out_rate, out_ch)? {
        cur.set_pace(pace)?;
    }
    let mut total_frames = 0u64;
    let mut peak = 0.0_f64;
    let mut carry_guard: Option<PeakGuard> = None;
    let mut reports = Vec::with_capacity(sheet.changes.len());

    let mut a_buf = vec![0.0_f64; BLOCK_FRAMES * out_ch];
    let mut b_buf = vec![0.0_f64; BLOCK_FRAMES * out_ch];
    let mut out_buf = vec![0.0_f64; BLOCK_FRAMES * out_ch];
    let rate_f = f64::from(out_rate);
    let failover_frames = ((rate_f * FAILOVER_FADE_MS / 1000.0).round() as usize).max(2);

    for (idx, change) in sheet.changes.iter().enumerate() {
        let next_song = &sheet.songs[idx + 1];
        let next_gain = next_song.gain;
        let leave_frame = (change.leave.begin * rate_f).round().max(0.0) as u64;
        // How long the old song is heard from there on. At another speed that is not what goes by in its file.
        let in_file = change.leave.end - change.leave.begin;
        let old_seconds = leave_seconds(idx.checked_sub(1).and_then(|i| sheet.changes.get(i)), change)?;
        let end = if old_seconds == in_file { change.leave.end } else { change.leave.begin + old_seconds };
        let length_frames = ((end * rate_f).round().max(0.0) as u64).saturating_sub(leave_frame);
        let enter_from_frame = (change.enter.from * rate_f).round().max(0.0) as u64;
        let mut capture = RepeatCapture::new(idx, &change.repeats, out_rate, out_ch)?;

        // 1. Stream current song cleanly up to `leave.begin`, keeping a short failover reserve
        //    in the buffer if the source stops, fails, or times out before reaching `begin_frame`.
        let mut early = false;
        while cur.pos_frames() < cur.leaves_at(leave_frame) {
            // Filled first: behind a change of speed the place is only known once it is in the buffer.
            cur.fill_to_with_reserve(cur.lookahead_frames(), failover_frames);
            let begin_frame = cur.leaves_at(leave_frame);
            if begin_frame <= cur.pos_frames() {
                break;
            }
            let mut need = (begin_frame - cur.pos_frames()).min(BLOCK_FRAMES as u64) as usize;
            let avail = cur.buffered_frames();
            let finishes_before_begin = cur.pos_frames() + (avail as u64) < begin_frame;
            if finishes_before_begin {
                if cur.is_exhausted() && avail <= failover_frames {
                    early = true;
                    break;
                }
                // Never consume the failover reserve while the source may still end or time out.
                need = need.min(avail.saturating_sub(failover_frames));
                if need == 0 {
                    continue;
                }
            }
            let got = cur.pull_buffered_frames(&mut a_buf[..need * out_ch]);
            if got == 0 {
                early = true;
                break;
            }
            if let (false, Some(next_frame)) = (capture.is_empty(), cur.song_frame()) {
                capture.push(&a_buf[..got * out_ch], next_frame);
            }
            if cur_effective_gain == 1.0 && carry_guard.is_none() {
                let slice = &a_buf[..got * out_ch];
                mixer.process(slice, &[], &mut out_buf[..got * out_ch]);
                let out_slice = &out_buf[..got * out_ch];
                for &s in out_slice {
                    peak = peak.max(s.abs());
                }
                sink.write_samples(out_slice)?;
            } else {
                let out_slice = &mut out_buf[..got * out_ch];
                for (o, &s) in out_slice.iter_mut().zip(&a_buf[..got * out_ch]) {
                    *o = s * cur_effective_gain;
                }
                apply_carry_guard(&mut carry_guard, out_slice, out_ch);
                for &v in out_slice.iter() {
                    peak = peak.max(v.abs());
                }
                sink.write_samples(out_slice)?;
            }
            total_frames += got as u64;
        }

        // Open the next song right before its change runs, then drop the old deck afterwards.
        let next_src = open_source(idx + 1, &next_song.file)?;
        let mut next = DeckReader::new(next_src, out_rate, out_ch);
        next.skip_to(enter_from_frame);
        if let Some(pace) = Pace::of_song(sheet, idx + 1, next.pos_frames(), out_rate, out_ch)? {
            next.set_pace(pace)?;
        }

        // 2. Render the change.
        let used_mixer = can_use_mixer_crossfade(change, old_seconds, early) && cur_effective_gain <= 4.0;

        if early {
            let (wrote, g) = render_failover(
                &mut cur,
                &mut next,
                cur_effective_gain,
                next_gain,
                out_rate,
                out_ch,
                carry_guard.take(),
                &mut *sink,
                &mut peak,
            )?;
            total_frames += wrote;
            carry_guard = g.is_active().then_some(g);
        } else if used_mixer {
            mixer.cue(MixerFormat { rate: out_rate, channels: out_ch }, next_gain)
                .map_err(|e| Error::Mixer(e.to_string()))?;
            mixer.crossfade(0, length_frames).map_err(|e| Error::Mixer(e.to_string()))?;
            let mut remaining = length_frames;
            while remaining > 0 {
                let block = remaining.min(BLOCK_FRAMES as u64) as usize;
                let need = mixer.needed(block);
                let (need_old, need_new) = match mixer.live() {
                    Deck::A => (need.a, need.b),
                    Deck::B => (need.b, need.a),
                };
                let got_old = cur.pull_frames(&mut a_buf[..need_old * out_ch]);
                let got_new = next.pull_frames(&mut b_buf[..need_new * out_ch]);
                // Stop writing silence once both songs are completely exhausted.
                if got_old == 0 && got_new == 0 && cur.is_done() && next.is_done() {
                    break;
                }
                let emit_frames = if cur.is_done() && next.is_done() {
                    block.min(got_old.max(got_new))
                } else {
                    block
                };
                if got_old < need_old {
                    a_buf[got_old * out_ch..need_old * out_ch].fill(0.0);
                }
                if got_new < need_new {
                    b_buf[got_new * out_ch..need_new * out_ch].fill(0.0);
                }
                let out_slice = &mut out_buf[..emit_frames * out_ch];
                match mixer.live() {
                    Deck::A => {
                        mixer.process(&a_buf[..need_old * out_ch], &b_buf[..need_new * out_ch], out_slice);
                    }
                    Deck::B => {
                        mixer.process(&b_buf[..need_new * out_ch], &a_buf[..need_old * out_ch], out_slice);
                    }
                }
                apply_carry_guard(&mut carry_guard, out_slice, out_ch);
                for &s in out_slice.iter() {
                    peak = peak.max(s.abs());
                }
                sink.write_samples(out_slice)?;
                total_frames += emit_frames as u64;
                if emit_frames < block {
                    break;
                }
                remaining -= block as u64;
            }
        } else {
            let (wrote, g) = render_change_clock(
                change,
                old_seconds,
                length_frames,
                &mut cur,
                &mut next,
                &mut capture,
                cur_curve_gain,
                cur_song_gain,
                next_gain,
                out_rate,
                out_ch,
                carry_guard.take(),
                &mut *sink,
                &mut peak,
            )?;
            total_frames += wrote;
            carry_guard = g.is_active().then_some(g);
        }

        reports.push(ChangeReport {
            index: idx,
            kind: change.kind,
            reason: change.reason.clone(),
            leave_begin: change.leave.begin,
            leave_end: change.leave.end,
            enter_after: change.enter.after,
            enter_from: change.enter.from,
            fallback_early: early,
            used_mixer_crossfade: used_mixer,
        });

        // Carry the new song's curve gain and song gain separately until the next change.
        cur_curve_gain = change.enter.gain.last().map(|p| p.value).unwrap_or(1.0);
        cur_song_gain = next_song.gain;
        cur_effective_gain = cur_curve_gain * cur_song_gain;
        mixer = mixer_at_gain(MixerFormat { rate: out_rate, channels: out_ch }, cur_effective_gain.min(4.0))?;
        // Release the old song immediately before moving on.
        cur = next;
    }

    // 3. Stream the remainder of the last song through to its end.
    loop {
        let got = cur.pull_frames(&mut a_buf);
        if got == 0 {
            break;
        }
        if cur_effective_gain == 1.0 && carry_guard.is_none() {
            let slice = &a_buf[..got * out_ch];
            mixer.process(slice, &[], &mut out_buf[..got * out_ch]);
            let out_slice = &out_buf[..got * out_ch];
            for &s in out_slice {
                peak = peak.max(s.abs());
            }
            sink.write_samples(out_slice)?;
        } else {
            let out_slice = &mut out_buf[..got * out_ch];
            for (o, &s) in out_slice.iter_mut().zip(&a_buf[..got * out_ch]) {
                *o = s * cur_effective_gain;
            }
            apply_carry_guard(&mut carry_guard, out_slice, out_ch);
            for &v in out_slice.iter() {
                peak = peak.max(v.abs());
            }
            sink.write_samples(out_slice)?;
        }
        total_frames += got as u64;
    }

    sink.finish()?;
    Ok(RenderReport { rate: out_rate, channels: out_ch, total_frames, peak, changes: reports })
}

/// True only when the sheet explicitly asks for what `Mixer::crossfade` does:
/// an overlap >= 1 s, no repeats, `enter.after == 0`, old song fading to 0 at the end,
/// no custom `enter.gain`, and a bass handover near the middle.
fn can_use_mixer_crossfade(change: &Change, length: f64, early: bool) -> bool {
    if early || !change.repeats.is_empty() || change.enter.after > 0.0 {
        return false;
    }
    if length < f64::from(SHORTEST_SECONDS) {
        return false;
    }
    let fades_old_out = change.leave.gain.len() == 1
        && change.leave.gain[0].value == 0.0
        && (change.leave.gain[0].at - length).abs() < 0.05;
    let simple_enter = change.enter.gain.is_empty();
    let mid_bass = change.bass.is_some_and(|b| (b - length * 0.5).abs() <= length * 0.2);
    fades_old_out && simple_enter && mid_bass
}

/// Continues releasing a carried [`PeakGuard`] onto solo output frames until unity is reached.
fn apply_carry_guard(carry_guard: &mut Option<PeakGuard>, samples: &mut [f64], ch: usize) {
    let Some(ref mut g) = carry_guard else { return };
    for frame in samples.chunks_exact_mut(ch) {
        if g.is_active() {
            g.apply(frame);
        } else {
            break;
        }
    }
    if !g.is_active() {
        *carry_guard = None;
    }
}

/// Renders one frame-exact transition on the change clock (supports `joined`, `last_hit`,
/// `clean_cut`, `echo_and_drop`, arbitrary `gain` curves, plain overlaps without bass swap,
/// `bass` handover with smooth edge blending, and early failover inside a change).
#[allow(clippy::too_many_arguments)]
fn render_change_clock(
    change: &Change,
    old_seconds: f64,
    old_frames: u64,
    old: &mut DeckReader,
    new: &mut DeckReader,
    capture: &mut RepeatCapture,
    old_curve_gain: f64,
    old_song_gain: f64,
    new_song_gain: f64,
    rate: u32,
    ch: usize,
    initial_guard: Option<PeakGuard>,
    sink: &mut dyn StreamSink,
    peak: &mut f64,
) -> Result<(u64, PeakGuard)> {
    let rate_f = f64::from(rate);
    // `old_frames` is the distance of two rounded places. When the new song comes in just as the old one ends, take that
    // place: rounded by itself it can be one frame off, which is a frame of silence or of both songs.
    let meets_end = (change.enter.after - old_seconds).abs() * rate_f < 0.5;
    let mut actual_enter_at =
        if meets_end { old_frames } else { (change.enter.after.max(0.0) * rate_f).round() as u64 };
    let enter_rest = change
        .enter
        .gain
        .last()
        .map(|p| (p.at.max(0.0) * rate_f).round() as u64)
        .unwrap_or(0);
    let final_enter_gain = change.enter.gain.last().map(|p| p.value).unwrap_or(1.0);
    let old_effective_gain = old_curve_gain * old_song_gain;
    let repeats = capture.finalize(old_effective_gain, old_frames);
    let mut echo = EchoBus::new(repeats, rate, ch, change.bass.is_some());
    // The old song goes on for a few milliseconds where a piece of it takes over.
    let old_until = old_frames + echo.joint_frames();
    let silent_at = old_frames.max(echo.end_frame());
    let mut guard = initial_guard.unwrap_or_else(|| PeakGuard::new(rate));

    // Nothing to overlap, echo, or ramp (e.g. `joined` or exact `clean_cut` with enter.after == 0):
    // return immediately so the next song starts bit-for-bit on the very next sample.
    if old_frames == 0 && actual_enter_at == 0 && echo.is_empty() && enter_rest == 0 {
        return Ok((0, guard));
    }

    let bass_at = change.bass.map(|b| (b.max(0.0) * rate_f).round() as u64);
    let swap_half = (rate_f * 0.05).round() as u64; // 100 ms total swap window matching mixer
    let max_edge = (rate_f * BASS_EDGE_MS / 1000.0).round() as u64;
    let failover_frames = ((rate_f * FAILOVER_FADE_MS / 1000.0).round() as usize).max(2);
    let mut old_lp = Lr4Lowpass::new(BASS_HZ, rate, ch);
    let mut old_hp = Lr4Highpass::new(BASS_HZ, rate, ch);
    let mut new_lp = Lr4Lowpass::new(BASS_HZ, rate, ch);
    let mut new_hp = Lr4Highpass::new(BASS_HZ, rate, ch);

    // The change runs until the old song and repeats are over AND the new song has come to rest.
    let end_clock = silent_at.max(actual_enter_at).max(enter_rest);
    let old_edge = bass_at.map(|_| silent_at.div_ceil(4).min(max_edge)).unwrap_or(0);
    let overlap_span = end_clock.saturating_sub(actual_enter_at);
    let new_edge = bass_at.map(|_| overlap_span.div_ceil(4).min(max_edge)).unwrap_or(0);
    // Keep the bass swap and the dry-blend tail strictly inside `[actual_enter_at, end_clock]`
    // so even a `clean_cut` with `bass` at its very end finishes smoothly with no phase click.
    let swap_budget = overlap_span.saturating_sub(new_edge);
    let swap_len = (2 * swap_half).min(swap_budget);
    let max_swap_start = actual_enter_at.saturating_add(swap_budget.saturating_sub(swap_len));
    let (swap_start, swap_end) = match bass_at {
        Some(b) => {
            let s = b.saturating_sub(swap_len / 2).clamp(actual_enter_at, max_swap_start);
            (s, s.saturating_add(swap_len))
        }
        None => (0, 0),
    };

    let mut old_frame = vec![0.0_f64; ch];
    let mut old_dry = vec![0.0_f64; ch];
    let mut new_frame = vec![0.0_f64; ch];
    let mut new_dry = vec![0.0_f64; ch];
    let mut old_lo = vec![0.0_f64; ch];
    let mut new_lo = vec![0.0_f64; ch];
    let mut mix_frame = vec![0.0_f64; ch];
    let mut full_frame = vec![0.0_f64; ch];
    let mut out_chunk = Vec::with_capacity(BLOCK_FRAMES * ch);
    let mut written = 0u64;
    let mut early_fade: Option<(u64, u64)> = None; // (start_t, len_frames)

    let mut t = 0u64;
    while t < end_clock {
        let sec = t as f64 / rate_f;
        mix_frame.fill(0.0);

        let old_active = t < old_until && !old.is_done();

        // If the old song breaks off strictly before `enter.after` (and before `leave.end`)
        // and no repeat bridges the gap, start the new song right now with a short crossfade
        // instead of emitting silence. A song ending cleanly at `leave.end == enter.after` is
        // NOT broken off.
        if early_fade.is_none() && t < actual_enter_at && t < old_frames {
            if old.buffered_frames() <= failover_frames && !old.is_exhausted() {
                old.fill_to_with_reserve(old.lookahead_frames(), failover_frames);
            }
            if old.is_exhausted() {
                let rem = old.buffered_frames();
                let next_t = t + rem as u64;
                let echo_bridges = !echo.is_empty() && echo.covers_frame(next_t);
                if rem <= failover_frames
                    && next_t.saturating_add(1) < actual_enter_at
                    && next_t.saturating_add(1) < old_frames
                    && !echo_bridges
                {
                    actual_enter_at = t;
                    let fade_len = rem.max(2) as u64;
                    early_fade = Some((t, fade_len));
                }
            }
        }

        let new_active = t >= actual_enter_at;
        let echo_active = !echo.is_empty() && t < echo.end_frame();

        // Stop immediately once both decks and any repeats have finished (never pad silence).
        if !old_active && !echo_active && new_active && new.is_done() {
            break;
        }
        if let Some((start, len)) = early_fade {
            if t >= start + len && !echo_active {
                break;
            }
        }

        let mut has_old = if old_active && old.pull_one_frame(&mut old_frame) {
            let joint = t.checked_sub(old_frames).map_or(1.0, |at| echo.old_in_joint(at));
            let g = eval_curve(&change.leave.gain, sec, old_curve_gain) * old_song_gain * joint;
            for s in &mut old_frame {
                *s *= g;
            }
            true
        } else {
            old_frame.fill(0.0);
            false
        };
        let has_new = if new_active && new.pull_one_frame(&mut new_frame) {
            let curve_g = if early_fade.is_some() {
                final_enter_gain
            } else {
                eval_enter_curve(&change.enter.gain, sec, change.enter.after)
            };
            let g = curve_g * new_song_gain;
            for s in &mut new_frame {
                *s *= g;
            }
            true
        } else {
            new_frame.fill(0.0);
            false
        };

        if echo_active {
            // A piece that keeps its bass belongs to the old song: it loses the bass when that changes over.
            if bass_at.is_some() && early_fade.is_none() {
                echo.mix_frame(t, &mut mix_frame, &mut old_frame);
                has_old = true;
            } else {
                echo.mix_frame(t, &mut mix_frame, &mut full_frame);
            }
        }

        if let Some((start, len)) = early_fade {
            let pos = t.saturating_sub(start);
            let frac = (pos + 1) as f64 / (len + 1) as f64;
            let (s, c) = (core::f64::consts::FRAC_PI_2 * frac.clamp(0.0, 1.0)).sin_cos();
            for c_idx in 0..ch {
                let a = if has_old { old_frame[c_idx] * c } else { 0.0 };
                let b = if has_new { new_frame[c_idx] * s } else { 0.0 };
                mix_frame[c_idx] += a + b;
            }
        } else if bass_at.is_some() {
            let (old_bass_g, new_bass_g) = if t >= swap_end {
                (0.0, 1.0)
            } else if t <= swap_start {
                (1.0, 0.0)
            } else {
                let frac = (t - swap_start) as f64 / (swap_end - swap_start).max(1) as f64;
                let (s, c) = (core::f64::consts::FRAC_PI_2 * frac.clamp(0.0, 1.0)).sin_cos();
                (c, s)
            };
            if has_old {
                old_dry.copy_from_slice(&old_frame);
                old_lo.copy_from_slice(&old_frame);
                old_lp.process_frame(&mut old_lo);
                old_hp.process_frame(&mut old_frame);
                // Blend old song from dry to filtered over `old_edge` so frame 0 has no phase step.
                let inside_old = if old_edge > 0 {
                    (t as f64 / old_edge as f64).min(1.0)
                } else {
                    1.0
                };
                for c in 0..ch {
                    let wet = old_frame[c] + old_lo[c] * old_bass_g;
                    mix_frame[c] += if inside_old < 1.0 {
                        old_dry[c] + (wet - old_dry[c]) * inside_old
                    } else {
                        wet
                    };
                }
            }
            if has_new {
                new_dry.copy_from_slice(&new_frame);
                new_lo.copy_from_slice(&new_frame);
                new_lp.process_frame(&mut new_lo);
                new_hp.process_frame(&mut new_frame);
                // Blend new song back from filtered to dry over the last `new_edge` frames
                // so the handover to solo playback has no phase click.
                let to_end = end_clock.saturating_sub(t);
                let inside_new = if new_edge > 0 && to_end <= new_edge && new_bass_g >= 1.0 - 1e-12 {
                    (to_end.saturating_sub(1) as f64 / new_edge as f64).min(1.0)
                } else {
                    1.0
                };
                for c in 0..ch {
                    let wet = new_frame[c] + new_lo[c] * new_bass_g;
                    mix_frame[c] += if inside_new < 1.0 {
                        new_dry[c] + (wet - new_dry[c]) * inside_new
                    } else {
                        wet
                    };
                }
            }
        } else {
            if has_old {
                for c in 0..ch {
                    mix_frame[c] += old_frame[c];
                }
            }
            if has_new {
                for c in 0..ch {
                    mix_frame[c] += new_frame[c];
                }
            }
        }

        for (o, s) in mix_frame.iter_mut().zip(&mut full_frame) {
            *o += std::mem::take(s);
        }

        // Guard against clipping whenever two signals can sum (overlap or echo),
        // and keep releasing smoothly afterwards so solo playback never jumps back up.
        let overlap = (has_old && has_new) || echo_active;
        if overlap || guard.is_active() {
            guard.apply(&mut mix_frame);
        }
        for &s in &mix_frame {
            *peak = (*peak).max(s.abs());
        }
        out_chunk.extend_from_slice(&mix_frame);
        written += 1;
        if out_chunk.len() >= BLOCK_FRAMES * ch {
            sink.write_samples(&out_chunk)?;
            out_chunk.clear();
        }
        t += 1;
    }

    if !out_chunk.is_empty() {
        sink.write_samples(&out_chunk)?;
    }
    Ok((written, guard))
}

/// Emergency failover when a source ends or stalls before its scheduled transition.
/// Drains whatever remains in the lookahead buffer while fading smoothly into `next` — no gap.
#[allow(clippy::too_many_arguments)]
fn render_failover(
    old: &mut DeckReader,
    new: &mut DeckReader,
    old_gain: f64,
    new_gain: f64,
    rate: u32,
    ch: usize,
    initial_guard: Option<PeakGuard>,
    sink: &mut dyn StreamSink,
    peak: &mut f64,
) -> Result<(u64, PeakGuard)> {
    let mut guard = initial_guard.unwrap_or_else(|| PeakGuard::new(rate));
    let avail = old.buffered_frames();
    if avail == 0 {
        return Ok((0, guard));
    }
    let fade_len = avail.min(((f64::from(rate) * FAILOVER_FADE_MS / 1000.0).round() as usize).max(2));
    let mut old_f = vec![0.0_f64; ch];
    let mut new_f = vec![0.0_f64; ch];
    let mut mix = vec![0.0_f64; ch];
    let mut out = Vec::with_capacity(fade_len * ch);
    for i in 0..fade_len {
        let frac = (i + 1) as f64 / (fade_len + 1) as f64;
        let (s, c) = (core::f64::consts::FRAC_PI_2 * frac).sin_cos();
        let has_old = old.pull_one_frame(&mut old_f);
        let has_new = new.pull_one_frame(&mut new_f);
        for c_idx in 0..ch {
            let a = if has_old { old_f[c_idx] * old_gain * c } else { 0.0 };
            let b = if has_new { new_f[c_idx] * new_gain * s } else { 0.0 };
            mix[c_idx] = a + b;
        }
        guard.apply(&mut mix);
        for &v in &mix {
            *peak = (*peak).max(v.abs());
        }
        out.extend_from_slice(&mix);
    }
    sink.write_samples(&out)?;
    Ok((fade_len as u64, guard))
}

/// Renders one song straight through (for `audioproof` `program {input} {output}`).
///
/// When `gain == 1.0` and `rate` matches the input (or is `None`), samples pass through
/// untouched (bit-for-bit identical). Preserves input channel count unless overridden.
pub fn render_pass(
    source: Box<dyn AudioSource>,
    rate: Option<u32>,
    gain: f64,
    mut sink: Box<dyn StreamSink + '_>,
) -> Result<RenderReport> {
    if !gain.is_finite() || !(0.0..=4.0).contains(&gain) {
        return Err(Error::BadGain(gain));
    }
    let fmt: AudioFormat = source.format();
    let out_rate = rate.unwrap_or(fmt.rate);
    if !(8_000..=768_000).contains(&out_rate) {
        return Err(Error::BadRate(out_rate));
    }
    let out_ch = fmt.channels;
    let mut reader = DeckReader::new(source, out_rate, out_ch);
    let mut buf = vec![0.0_f64; BLOCK_FRAMES * out_ch];
    let mut out_buf = vec![0.0_f64; BLOCK_FRAMES * out_ch];
    let mut mixer = mixer_at_gain(MixerFormat { rate: out_rate, channels: out_ch }, gain)?;

    let mut total_frames = 0u64;
    let mut peak = 0.0_f64;
    loop {
        let got = reader.pull_frames(&mut buf);
        if got == 0 {
            break;
        }
        let slice = if gain == 1.0 {
            mixer.process(&buf[..got * out_ch], &[], &mut out_buf[..got * out_ch]);
            &out_buf[..got * out_ch]
        } else {
            let out_slice = &mut out_buf[..got * out_ch];
            for (o, &s) in out_slice.iter_mut().zip(&buf[..got * out_ch]) {
                *o = s * gain;
            }
            &out_buf[..got * out_ch]
        };
        for &s in slice {
            peak = peak.max(s.abs());
        }
        sink.write_samples(slice)?;
        total_frames += got as u64;
    }
    sink.finish()?;
    Ok(RenderReport { rate: out_rate, channels: out_ch, total_frames, peak, changes: Vec::new() })
}
