//! Extracts sung or rapped lines worth lifting from two separated parts (`vocal`, `music`).
//!
//! Without word times, every line starts and ends in a real breath (`>= BREATH_MIN_S`) or a clear
//! pause near a confident bar boundary (`>= BAR_PAUSE_MIN_S`), keeping quiet consonants until the
//! voice falls by `WORD_FALL_DB`. With word times, no line cuts strictly inside any supplied
//! [`WordTime`], and voice outside a word edge is kept until it falls by `WORD_FALL_DB` (at most
//! `WORD_TAIL_MAX_S`). When beats are steady and confident, hooks are compared on whole-bar
//! offsets; when beats are drifting, doubtful, or missing, the analysis still works using
//! 2-second stretches and reports lower confidence.

use crate::error::Result;
use crate::grid::BeatTrack;
use crate::mashup::slice_db;
use crate::sound::{clean_words, PreparedStems, TwoStems, WordTime};
use crate::vocals::{self, compute_from_prepared, smoothstep, FrameActivity, PhraseScore, VocalMap, SILENT_STEM_DB};
use chilpa_chiltuipa_beats::Beat;

/// Step size for silence-boundary detection, in seconds (20 ms, per `#518`).
pub const SILENCE_STEP_S: f64 = 0.020;

/// Default minimum voice RMS over source music RMS, in dB (refuses weak/leaked voices).
pub const MIN_VOICE_OVER_MUSIC_DB: f32 = -8.0;

/// Below this source-music RMS (dBFS), the backing counts as silent for the weak-voice check.
pub(crate) const SILENT_MUSIC_DB: f32 = -75.0;

/// Preferred shortest duration of a whole line or hook, in seconds.
pub const PREFERRED_MIN_S: f64 = 4.0;

/// Preferred longest duration of a whole line or hook, in seconds.
pub const PREFERRED_MAX_S: f64 = 12.0;

/// Minimum quiet run length (seconds) to count as a breath or pause when no word times are given.
/// Ten 20 ms steps (0.20 s) sits at the dip-duration valley measured on 40 CC-BY ccmixter voices
/// (119 min), excluding 20-180 ms consonant and syllable dips while keeping real breaths.
pub const BREATH_MIN_S: f64 = 0.20;

/// Minimum clear pause length (seconds) accepted at a confident bar boundary without word times.
pub const BAR_PAUSE_MIN_S: f64 = 0.12;

/// Minimum level drop (dB) below the nearby voice peak before an edge outside a word counts as
/// fallen away (above typical 18 dB syllable dips).
pub const WORD_FALL_DB: f32 = 20.0;

/// Maximum time (seconds) to keep voice outside a word edge while waiting for it to fall away.
pub const WORD_TAIL_MAX_S: f64 = 0.40;

const BAR_EDGE_TOL_S: f64 = 0.10;
const BAR_PAUSE_DIP_DB: f32 = 15.0;
const EDGE_REF_WINDOW_S: f64 = 0.30;

/// Options controlling which lines are kept.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineOptions {
    /// Minimum duration of a lifted line, in seconds.
    pub min_seconds: f64,
    /// Maximum duration of a lifted line, in seconds.
    pub max_seconds: f64,
    /// Maximum silence gap inside a line before splitting into two separate lines, in seconds.
    pub max_inner_silence: f64,
    /// Minimum mean non-leaked singing certainty across the line (`0..1`).
    pub min_cover: f32,
    /// Minimum `hook` similarity score (`0..1`) to mark a line as a repeating hook.
    pub hook_threshold: f32,
    /// Minimum overall quality (`0..1`) to include a line in the output.
    pub min_quality: f32,
    /// Maximum number of lines returned (highest quality first).
    pub max_lines: usize,
    /// Require a clean silent boundary at both start and end.
    pub require_silent_edges: bool,
    /// Minimum voice RMS minus source music RMS (dB) required to keep a line (ignored when
    /// source music is below `-75` dBFS).
    pub min_voice_over_music_db: f32,
}

impl Default for LineOptions {
    fn default() -> Self {
        Self {
            min_seconds: 0.40,
            max_seconds: 16.0,
            max_inner_silence: 0.30,
            min_cover: 0.35,
            hook_threshold: 0.55,
            min_quality: 0.15,
            max_lines: 12,
            require_silent_edges: true,
            min_voice_over_music_db: MIN_VOICE_OVER_MUSIC_DB,
        }
    }
}

/// Structured reasons why a line was picked (allows future translation without parsing text).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineReason {
    /// Starts and ends in silence (or a reverb dip).
    SilentEdges,
    /// Matches a repeated phrase elsewhere in the stretch.
    RepeatsAsHook,
    /// Does not repeat every bar or two like a loop or leaked riff.
    NotALoop,
    /// Respected supplied word boundaries without cutting inside a word.
    RespectsWords,
    /// Beats were steady and confident.
    OnBeat,
    /// Beats were drifting (e.g. a live drummer).
    DriftingBeat,
    /// No confident beat was available; fixed 2-second stretches were used.
    NoSteadyBeat,
    /// Voice stayed clearly distinct from the music stem.
    DistinctFromMusic,
}

/// One vocal line worth lifting, with times relative to the song (`begins_at` included).
#[derive(Debug, Clone, PartialEq)]
pub struct LiftedLine {
    /// Start time in seconds (at a silent edge, never inside a word).
    pub from: f64,
    /// End time in seconds (at a silent edge, never inside a word).
    pub to: f64,
    /// Overall certainty that this is a clean, liftable vocal line (`0..1`).
    pub confidence: f64,
    /// True when the line comes back elsewhere in the stretch.
    pub is_hook: bool,
    /// Continuous repetition score (`0..1`).
    pub hook_score: f32,
    /// ClubCraft phrase score breakdown.
    pub score: PhraseScore,
    /// Mean non-leaked singing certainty across the line (`0..1`).
    pub vocal_surety: f32,
    /// Structured reason tags.
    pub tags: Vec<LineReason>,
    /// Plain-word explanation for listeners and logs.
    pub reason: String,
}

impl LiftedLine {
    /// Duration of the line in seconds.
    pub fn duration(&self) -> f64 {
        (self.to - self.from).max(0.0)
    }
}

/// Full output of [`find_lines`] / [`find_lines_with`].
#[derive(Debug, Clone, PartialEq)]
pub struct FoundLines {
    /// Lifted lines, best first (never overlapping each other heavily).
    pub lines: Vec<LiftedLine>,
    /// Underlying ClubCraft-compatible vocal map.
    pub vocal_map: VocalMap,
    /// Whether real beats were confident enough to use.
    pub used_beats: bool,
    /// Mean certainty of usable beats (`0.0` when none were used).
    pub beat_certainty: f64,
    /// True when beat intervals were steady (e.g. dance/pop); false for live drift or fallback.
    pub steady_beat: bool,
    /// Plain-word note if no lines were found or if fallback mode was used.
    pub note: Option<String>,
}

/// Fine-grained 20 ms silence/voice activity grid.
pub(crate) struct FineGrid {
    pub step_s: f64,
    pub duration: f64,
    pub sung: Vec<f32>,
    pub levels_db: Vec<f32>,
    pub silent: Vec<bool>,
    pub loud_db: f32,
}

impl FineGrid {
    /// Builds a 20 ms grid by resampling frame-level STFT vocal activity.
    pub(crate) fn from_prepared(prep: &PreparedStems) -> Self {
        let frames = vocals::analyze_frames(prep, 40.0, 2);
        Self::from_frames(&frames, prep.duration)
    }

    pub(crate) fn from_frames(frames: &FrameActivity, duration: f64) -> Self {
        let step_s = SILENCE_STEP_S;
        if duration <= 0.0 || frames.sung.is_empty() || frames.loud_db < SILENT_STEM_DB {
            let n = if duration > 0.0 {
                (duration / step_s).ceil().clamp(0.0, 200_000.0) as usize
            } else {
                0
            };
            return Self {
                step_s,
                duration: duration.max(0.0),
                sung: vec![0.0; n],
                levels_db: vec![-120.0; n],
                silent: vec![true; n],
                loud_db: frames.loud_db,
            };
        }
        let n = (duration / step_s).ceil().clamp(1.0, 200_000.0) as usize;
        let frame_s = frames.hop as f64 / frames.sr.max(1.0);
        let mut sung = Vec::with_capacity(n);
        let mut levels_db = Vec::with_capacity(n);
        for k in 0..n {
            let t = (k as f64 + 0.5) * step_s;
            let f_pos = if frame_s > 0.0 { t / frame_s } else { 0.0 };
            let i = (f_pos.floor() as usize).min(frames.sung.len() - 1);
            let i2 = (i + 1).min(frames.sung.len() - 1);
            let frac = (f_pos - i as f64).clamp(0.0, 1.0) as f32;
            let sv = frames.sung[i] * (1.0 - frac) + frames.sung[i2] * frac;
            let lv = frames.levels_db[i] * (1.0 - frac) + frames.levels_db[i2] * frac;
            sung.push(sv);
            levels_db.push(lv);
        }
        // Reverb-aware silence check: non-sung OR dipped >= 9 dB below surrounding ~0.3 s window.
        let half_win = (0.15 / step_s).round() as usize;
        let mut silent = Vec::with_capacity(n);
        for k in 0..n {
            if sung[k] < 0.25 {
                silent.push(true);
                continue;
            }
            let a = k.saturating_sub(half_win);
            let b = (k + half_win + 1).min(n);
            let around = levels_db[a..b].iter().copied().fold(-90.0_f32, f32::max);
            silent.push(levels_db[k] < around - 9.0);
        }
        Self { step_s, duration, sung, levels_db, silent, loud_db: frames.loud_db }
    }

    pub(crate) fn step_time(&self, idx: usize) -> f64 {
        (idx as f64 * self.step_s).clamp(0.0, self.duration)
    }

    /// Returns the maximal silent run `[rs, re)` containing `idx`, if `idx` is silent.
    pub(crate) fn silent_run_bounds(&self, idx: usize) -> Option<(usize, usize)> {
        let n = self.silent.len();
        if idx >= n || !self.silent[idx] {
            return None;
        }
        let mut rs = idx;
        while rs > 0 && self.silent[rs - 1] {
            rs -= 1;
        }
        let mut re = idx + 1;
        while re < n && self.silent[re] {
            re += 1;
        }
        Some((rs, re))
    }

    /// Returns peak level (dB) over `[from, to)`, falling back to `self.loud_db`.
    fn peak_db_in(&self, from: usize, to: usize) -> f32 {
        let n = self.levels_db.len();
        let a = from.min(n);
        let b = to.min(n);
        if b <= a {
            return self.loud_db;
        }
        self.levels_db[a..b].iter().copied().fold(-120.0_f32, f32::max)
    }

    /// True when silent run `[rs, re)` is a clear pause near a confident bar boundary.
    fn is_bar_end_pause(&self, bt: &BeatTrack, rs: usize, re: usize) -> bool {
        if !bt.has_beats || !bt.steady || bt.downbeat_certainty < 0.25 {
            return false;
        }
        let min_steps = (BAR_PAUSE_MIN_S / self.step_s).round().max(1.0) as usize;
        if re.saturating_sub(rs) < min_steps {
            return false;
        }
        let t0 = self.step_time(rs);
        let t1 = self.step_time(re);
        let mid = 0.5 * (t0 + t1);
        let near_bar = [t0, mid, t1].iter().any(|&t| {
            let bar_t = bt.time_of_bar(bt.bar_at(t).round());
            (t - bar_t).abs() <= BAR_EDGE_TOL_S
        });
        if !near_bar {
            return false;
        }
        let ref_steps = (EDGE_REF_WINDOW_S / self.step_s).round() as usize;
        let around = self
            .peak_db_in(rs.saturating_sub(ref_steps), rs)
            .max(self.peak_db_in(re, re.saturating_add(ref_steps)));
        (rs..re).any(|k| self.sung[k] < 0.25 || self.levels_db[k] <= around - BAR_PAUSE_DIP_DB)
    }

    /// True when silent run `[rs, re)` is long enough to be a breath or a bar-end clear pause.
    pub(crate) fn is_valid_pause_run(&self, bt: &BeatTrack, rs: usize, re: usize) -> bool {
        let breath_steps = (BREATH_MIN_S / self.step_s).round().max(1.0) as usize;
        re.saturating_sub(rs) >= breath_steps || self.is_bar_end_pause(bt, rs, re)
    }
}

/// Finds vocal lines worth lifting using default options.
pub fn find_lines(
    stems: &TwoStems<'_>,
    beats: &[Beat],
    words: &[WordTime],
) -> Result<FoundLines> {
    find_lines_with(stems, beats, words, &LineOptions::default())
}

/// Finds vocal lines worth lifting with explicit [`LineOptions`].
pub fn find_lines_with(
    stems: &TwoStems<'_>,
    beats: &[Beat],
    words: &[WordTime],
    options: &LineOptions,
) -> Result<FoundLines> {
    let prep = stems.prepare()?;
    let bt = BeatTrack::from_beats(beats, prep.begins_at, prep.duration);
    let vocal_map = compute_from_prepared(&prep, &bt);
    let fine = FineGrid::from_prepared(&prep);
    let local_words = localise_words(words, prep.begins_at, prep.duration);
    let note = if !bt.has_beats {
        Some("No steady beat was found; timing uses fixed 2-second stretches.".to_string())
    } else if !bt.steady {
        Some("Beat tempo drifts (live feel); line edges follow silence.".to_string())
    } else {
        None
    };

    if fine.silent.is_empty() || fine.loud_db < SILENT_STEM_DB {
        return Ok(FoundLines {
            lines: Vec::new(),
            vocal_map,
            used_beats: bt.has_beats,
            beat_certainty: bt.certainty,
            steady_beat: bt.steady,
            note: Some("No voice was detected above the silence floor.".to_string()),
        });
    }

    let raw_spans = collect_active_spans(&fine, options.max_inner_silence);
    let max_steps = (options.max_seconds.max(options.min_seconds) / fine.step_s).floor().max(1.0) as usize;
    let min_steps = (options.min_seconds.max(0.0) / fine.step_s).ceil().max(1.0) as usize;
    let mut spans = Vec::new();
    for (s_idx, e_idx) in raw_spans {
        split_long_span(&fine, &bt, s_idx, e_idx, max_steps, min_steps, &local_words, &mut spans);
    }
    let mut lines: Vec<LiftedLine> = Vec::new();
    for (s_idx, e_idx) in spans {
        let Some((from, to, start_silent, end_silent)) =
            snap_to_safe_bounds(&fine, &bt, s_idx, e_idx, &local_words, options.require_silent_edges)
        else {
            continue;
        };
        let len_s = to - from;
        if len_s < options.min_seconds || len_s > options.max_seconds {
            continue;
        }
        if let Some(line) = score_line(&prep, &fine, &vocal_map, &bt, from, to, start_silent, end_silent, !local_words.is_empty(), options) {
            lines.push(line);
        }
    }

    lines.sort_by(|a, b| b.confidence.total_cmp(&a.confidence).then_with(|| a.from.total_cmp(&b.from)));
    dedup_overlapping_lines(&mut lines);
    lines.truncate(options.max_lines);

    let final_note = if lines.is_empty() {
        Some("No clean vocal line met the silence, clarity and loudness rules.".to_string())
    } else {
        note
    };

    Ok(FoundLines {
        lines,
        vocal_map,
        used_beats: bt.has_beats,
        beat_certainty: bt.certainty,
        steady_beat: bt.steady,
        note: final_note,
    })
}

fn dedup_overlapping_lines(lines: &mut Vec<LiftedLine>) {
    let mut kept: Vec<LiftedLine> = Vec::with_capacity(lines.len());
    for cand in lines.drain(..) {
        let c_dur = cand.duration();
        let heavy_overlap = kept.iter().any(|k| {
            let ov = (cand.to.min(k.to) - cand.from.max(k.from)).max(0.0);
            let shorter = c_dur.min(k.duration());
            shorter <= 1e-6 || ov >= 0.5 * shorter
        });
        if !heavy_overlap {
            kept.push(cand);
        }
    }
    *lines = kept;
}

fn localise_words(words: &[WordTime], begins_at: f64, duration: f64) -> Vec<WordTime> {
    let shifted: Vec<WordTime> = words
        .iter()
        .map(|w| WordTime { from: w.from - begins_at, to: w.to - begins_at })
        .collect();
    clean_words(&shifted, duration)
}

/// Groups active 20 ms steps into contiguous spans, bridging brief internal dips up to `max_gap_s`.
fn collect_active_spans(fine: &FineGrid, max_gap_s: f64) -> Vec<(usize, usize)> {
    let max_gap_steps = (max_gap_s.max(0.0) / fine.step_s).round() as usize;
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    let n = fine.silent.len();
    while i < n {
        if fine.silent[i] {
            i += 1;
            continue;
        }
        let start = i;
        let mut last_active = i;
        i += 1;
        while i < n {
            if !fine.silent[i] {
                last_active = i;
                i += 1;
            } else if i - last_active <= max_gap_steps {
                i += 1;
            } else {
                break;
            }
        }
        // End index is exclusive: last_active + 1.
        spans.push((start, (last_active + 1).min(n)));
    }
    spans
}

/// Splits an active span exceeding `max_steps` at a real breath gap (or bar-end clear pause when
/// steady beats are known). Without word times, short syllable dips are never chosen: if no valid
/// pause exists, the span is returned unsplit and dropped for exceeding `max_seconds`.
#[allow(clippy::too_many_arguments)]
fn split_long_span(
    fine: &FineGrid,
    bt: &BeatTrack,
    s_idx: usize,
    e_idx: usize,
    max_steps: usize,
    min_steps: usize,
    words: &[WordTime],
    out: &mut Vec<(usize, usize)>,
) {
    if e_idx.saturating_sub(s_idx) <= max_steps {
        out.push((s_idx, e_idx));
        return;
    }
    let lo = s_idx.saturating_add(min_steps);
    let hi = e_idx.saturating_sub(min_steps);
    if lo >= hi {
        out.push((s_idx, e_idx));
        return;
    }
    let mid = s_idx + (e_idx - s_idx) / 2;
    let span_len = (e_idx - s_idx).max(1) as f64;
    let mut best: Option<(usize, usize, bool, f64)> = None;
    let mut i = lo;
    while i < hi {
        if !fine.silent[i] {
            i += 1;
            continue;
        }
        // Expand to the full silent run inside [s_idx, e_idx) so runs crossing lo or hi are
        // measured at their true duration rather than truncated.
        let mut rs = i;
        while rs > s_idx && fine.silent[rs - 1] {
            rs -= 1;
        }
        let mut re = i;
        while re < e_idx && fine.silent[re] {
            re += 1;
        }
        i = re.max(i + 1);

        let valid_pause = fine.is_valid_pause_run(bt, rs, re);
        if words.is_empty() && !valid_pause {
            continue;
        }
        // Pick a step inside the silent run that does not lie strictly inside any word
        // (preferring the midpoint of the run, falling back to any safe step such as a shared
        // boundary between touching words).
        let mid_run = rs + (re - rs) / 2;
        let is_safe = |idx: usize| {
            let t = fine.step_time(idx);
            enclosing_word(words, t).is_none()
        };
        let split_at = if is_safe(mid_run) {
            Some(mid_run)
        } else {
            (rs..re).filter(|&idx| is_safe(idx)).min_by_key(|&idx| idx.abs_diff(mid_run))
        };
        let Some(split_at) = split_at else {
            continue;
        };
        let run_len = (re - rs) as f64;
        let dist = (split_at as f64 - mid as f64).abs() / span_len;
        let score = run_len - dist * 4.0;
        let better = match best {
            None => true,
            Some((_, _, bv, bs)) => (valid_pause && !bv) || (valid_pause == bv && score > bs),
        };
        if better {
            best = Some((rs, re, valid_pause, score));
        }
    }
    let Some((left_end, right_start, _, _)) = best else {
        out.push((s_idx, e_idx));
        return;
    };
    if left_end <= s_idx || right_start >= e_idx || (left_end == s_idx && right_start == e_idx) {
        out.push((s_idx, e_idx));
        return;
    }
    if left_end.saturating_sub(s_idx) < e_idx.saturating_sub(s_idx) {
        split_long_span(fine, bt, s_idx, left_end, max_steps, min_steps, words, out);
    }
    if e_idx.saturating_sub(right_start) < e_idx.saturating_sub(s_idx) {
        split_long_span(fine, bt, right_start, e_idx, max_steps, min_steps, words, out);
    }
}

/// Walks forward from `from_idx` up to `cap_idx` until voice has fallen by `WORD_FALL_DB` below
/// `ref_db`. Returns `(idx, fell_away)`.
fn walk_end_to_fall(fine: &FineGrid, from_idx: usize, cap_idx: usize, ref_db: f32) -> (usize, bool) {
    let n = fine.levels_db.len();
    if n == 0 {
        return (from_idx, false);
    }
    let lo = from_idx.min(n - 1);
    let hi = cap_idx.clamp(lo, n - 1);
    let target = ref_db - WORD_FALL_DB;
    for (k, &lv) in fine.levels_db.iter().enumerate().take(hi + 1).skip(lo) {
        if lv <= target {
            return (k, true);
        }
    }
    (hi, false)
}

/// Walks backward from `from_idx` down to `floor_idx` until voice has fallen by `WORD_FALL_DB`
/// below `ref_db`. Returns `(idx, fell_away)`.
fn walk_start_to_fall(fine: &FineGrid, from_idx: usize, floor_idx: usize, ref_db: f32) -> (usize, bool) {
    let n = fine.levels_db.len();
    if n == 0 {
        return (from_idx, false);
    }
    let hi = from_idx.min(n - 1);
    let lo = floor_idx.min(hi);
    let target = ref_db - WORD_FALL_DB;
    let mut k = hi;
    loop {
        if fine.levels_db[k] <= target {
            return (k, true);
        }
        if k == lo {
            return (lo, false);
        }
        k -= 1;
    }
}

/// Finds a valid breath or bar-end pause at or before `start_idx`, backing past short syllable
/// dips and quiet initial consonants that have not yet fallen by `WORD_FALL_DB`.
fn find_valid_start(fine: &FineGrid, bt: &BeatTrack, s_idx: usize, e_idx: usize) -> Option<usize> {
    let n = fine.silent.len();
    let ref_steps = (EDGE_REF_WINDOW_S / fine.step_s).round() as usize;
    let tail_steps = (WORD_TAIL_MAX_S / fine.step_s).round() as usize;
    let mut cur = s_idx.min(n.saturating_sub(1));
    loop {
        let probe = if cur > 0 && fine.silent[cur - 1] {
            Some(cur - 1)
        } else if fine.silent[cur] {
            Some(cur)
        } else {
            None
        };
        if let Some(p) = probe {
            if let Some((rs, re)) = fine.silent_run_bounds(p) {
                if fine.is_valid_pause_run(bt, rs, re) {
                    let ref_db = fine.peak_db_in(re, (re + ref_steps).min(e_idx.max(re)));
                    let floor = rs.max(re.saturating_sub(1).saturating_sub(tail_steps));
                    let (idx, fell) = walk_start_to_fall(fine, re - 1, floor, ref_db);
                    if fell {
                        return Some(idx);
                    }
                    // If the whole pause sits within 20 dB of the onset (e.g. loud inhale/room),
                    // pick its quietest point within [floor, re - 1].
                    let best = (floor..re)
                        .min_by(|&a, &b| fine.levels_db[a].total_cmp(&fine.levels_db[b]))
                        .unwrap_or(re - 1);
                    return Some(best);
                }
                if rs == 0 {
                    return None;
                }
                cur = rs - 1;
                continue;
            }
        }
        if cur == 0 {
            return None;
        }
        cur -= 1;
    }
}

/// Finds a valid breath or bar-end pause at or after `end_idx`, stepping past short syllable
/// dips and quiet final consonants that have not yet fallen by `WORD_FALL_DB`.
fn find_valid_end(fine: &FineGrid, bt: &BeatTrack, s_idx: usize, e_idx: usize) -> Option<usize> {
    let n = fine.silent.len();
    if n == 0 {
        return None;
    }
    let ref_steps = (EDGE_REF_WINDOW_S / fine.step_s).round() as usize;
    let tail_steps = (WORD_TAIL_MAX_S / fine.step_s).round() as usize;
    let mut cur = e_idx.min(n - 1);
    loop {
        if fine.silent[cur] {
            if let Some((rs, re)) = fine.silent_run_bounds(cur) {
                if fine.is_valid_pause_run(bt, rs, re) {
                    let ref_db = fine.peak_db_in(rs.saturating_sub(ref_steps).max(s_idx.min(rs)), rs);
                    let cap = re.saturating_sub(1).min(rs.saturating_add(tail_steps));
                    let (idx, fell) = walk_end_to_fall(fine, rs, cap, ref_db);
                    if fell {
                        return Some(idx);
                    }
                    // Pick the quietest point within [rs, cap] when the breath/tail stays loud.
                    let best = (rs..=cap)
                        .min_by(|&a, &b| fine.levels_db[a].total_cmp(&fine.levels_db[b]))
                        .unwrap_or(rs);
                    return Some(best);
                }
                if re >= n {
                    return None;
                }
                cur = re;
                continue;
            }
        }
        if cur + 1 >= n {
            return None;
        }
        cur += 1;
    }
}

/// Returns the index of the cleaned word strictly enclosing `t` (`w.from < t < w.to`), if any.
/// Requires `words` to be sorted and non-overlapping (as produced by [`clean_words`]).
fn enclosing_word(words: &[WordTime], t: f64) -> Option<usize> {
    let idx = words.partition_point(|w| w.to <= t);
    let w = words.get(idx)?;
    (t > w.from && t < w.to).then_some(idx)
}

/// True when every 20 ms step lying wholly inside `[from_t, to_t]` is marked silent.
fn is_silent_between(fine: &FineGrid, from_t: f64, to_t: f64) -> bool {
    let n = fine.silent.len();
    if !from_t.is_finite() || !to_t.is_finite() {
        return false;
    }
    if n == 0 || to_t <= from_t {
        return true;
    }
    let a = ((from_t / fine.step_s - 1e-6).ceil().max(0.0) as usize).min(n);
    let b = ((to_t / fine.step_s + 1e-6).floor().max(0.0) as usize).min(n);
    if b <= a {
        return true;
    }
    fine.silent[a..b].iter().all(|&s| s)
}

/// True when edge time `t` is silent on an adjacent whole 20 ms step (including the whole step
/// immediately before and after the step holding `t` when `t` lies between step boundaries) or
/// has fallen by `WORD_FALL_DB` below the nearby voice peak.
fn edge_is_silent(fine: &FineGrid, t: f64, is_start: bool, ref_steps: usize) -> bool {
    let n = fine.silent.len();
    if n == 0 || !t.is_finite() {
        return false;
    }
    let (step_left, step_mid, step_right) = if t <= 1e-6 {
        (0, 0, 0)
    } else {
        let sr = ((t / fine.step_s + 1e-6).floor().max(0.0) as usize).min(n - 1);
        let sl = (((t - 1e-6) / fine.step_s).floor().max(0.0) as usize).min(n - 1);
        if sl == sr {
            // t falls strictly inside step `sr`; also accept the whole step on either side so a
            // voice starting or ending at `t` inside step `sr` keeps its silent edge.
            (sr.saturating_sub(1), sr, (sr + 1).min(n - 1))
        } else {
            (sl, sr, sr)
        }
    };
    if fine.silent[step_left] || fine.silent[step_mid] || fine.silent[step_right] {
        return true;
    }
    let ref_db = if is_start {
        fine.peak_db_in(step_mid, (step_mid + ref_steps).min(n))
    } else {
        fine.peak_db_in(step_left.saturating_sub(ref_steps), step_left + 1)
    };
    let edge_db = fine.levels_db[step_left]
        .min(fine.levels_db[step_mid])
        .min(fine.levels_db[step_right]);
    edge_db <= ref_db - WORD_FALL_DB
}

/// Adjusts a raw active span `[s_idx, e_idx)` so both edges are safe:
/// - Without word times: each edge must lie in a breath (`>= BREATH_MIN_S`) or a clear bar-end
///   pause, keeping quiet initial/final consonants until the voice falls by `WORD_FALL_DB`.
/// - With word times: neither edge lies strictly inside any word, and voice outside a word edge
///   is kept until it has fallen by `WORD_FALL_DB` (at most `WORD_TAIL_MAX_S`). When a found
///   silent step lies inside a word and stays silent to the closer boundary after/before the line,
///   the edge rests on that boundary instead of absorbing the neighbouring word.
fn snap_to_safe_bounds(
    fine: &FineGrid,
    bt: &BeatTrack,
    s_idx: usize,
    e_idx: usize,
    words: &[WordTime],
    require_silent_edges: bool,
) -> Option<(f64, f64, bool, bool)> {
    let n = fine.silent.len();
    if n == 0 || s_idx >= e_idx || e_idx > n {
        return None;
    }

    if words.is_empty() {
        let start_opt = find_valid_start(fine, bt, s_idx, e_idx);
        let end_opt = find_valid_end(fine, bt, s_idx, e_idx);
        let start_silent = start_opt.is_some();
        let end_silent = end_opt.is_some();
        if require_silent_edges && (!start_silent || !end_silent) {
            return None;
        }
        let from = start_opt.map(|k| fine.step_time(k)).unwrap_or(0.0);
        let to = end_opt.map(|k| fine.step_time(k)).unwrap_or(fine.duration);
        if to <= from {
            return None;
        }
        return Some((from, to, start_silent, end_silent));
    }

    let ref_steps = (EDGE_REF_WINDOW_S / fine.step_s).round() as usize;
    let tail_steps = (WORD_TAIL_MAX_S / fine.step_s).round() as usize;

    // Start: step backward to the nearest silent step and keep any quiet onset before it.
    let mut start_idx = s_idx;
    let mut start_found = false;
    if start_idx > 0 && fine.silent[start_idx - 1] {
        start_idx -= 1;
        start_found = true;
    } else if fine.silent[start_idx] {
        start_found = true;
    } else {
        let mut k = start_idx;
        while k > 0 {
            k -= 1;
            if fine.silent[k] {
                start_idx = k;
                start_found = true;
                break;
            }
        }
    }
    let mut from = fine.step_time(start_idx);
    if start_found {
        let mut s_t = fine.step_time(start_idx);
        let mut snapped_to_word = false;
        if let Some(wi) = enclosing_word(words, s_t) {
            let w = words[wi];
            s_t = if is_silent_between(fine, s_t, w.to) {
                w.to.clamp(0.0, fine.duration)
            } else {
                w.from.clamp(0.0, fine.duration)
            };
            snapped_to_word = true;
        }
        let k_edge = if snapped_to_word {
            ((s_t / fine.step_s + 1e-6).floor().max(0.0) as usize).min(n - 1)
        } else {
            start_idx
        };
        let prev_pos = words.partition_point(|w| w.to <= s_t + 1e-9);
        let prev_limit = prev_pos
            .checked_sub(1)
            .map(|p| (words[p].to / fine.step_s - 1e-6).ceil().max(0.0) as usize)
            .unwrap_or(0);
        if snapped_to_word && prev_limit >= k_edge {
            from = s_t;
        } else {
            let ref_db = fine.peak_db_in(k_edge, (k_edge + ref_steps).min(n));
            let floor = k_edge.saturating_sub(tail_steps).max(prev_limit);
            let (k, _) = walk_start_to_fall(fine, k_edge, floor, ref_db);
            from = if snapped_to_word && k == k_edge {
                s_t
            } else {
                fine.step_time(k)
            };
        }
    }

    // End: step forward to the nearest silent step.
    let mut end_idx = e_idx;
    let mut end_found = false;
    if end_idx < n && fine.silent[end_idx] {
        end_found = true;
    } else {
        let mut k = end_idx;
        while k < n {
            if fine.silent[k] {
                end_idx = k;
                end_found = true;
                break;
            }
            k += 1;
        }
    }
    let mut to = if end_idx >= n {
        fine.duration
    } else {
        fine.step_time(end_idx)
    };
    if end_found {
        let mut e_t = fine.step_time(end_idx);
        let mut snapped_to_word = false;
        if let Some(wi) = enclosing_word(words, e_t) {
            let w = words[wi];
            e_t = if is_silent_between(fine, w.from, e_t) {
                w.from.clamp(0.0, fine.duration)
            } else {
                w.to.clamp(0.0, fine.duration)
            };
            snapped_to_word = true;
        }
        let k_edge = if snapped_to_word {
            ((e_t / fine.step_s - 1e-6).ceil().max(0.0) as usize).min(n - 1)
        } else {
            end_idx
        };
        let next_pos = words.partition_point(|w| w.from < e_t - 1e-9);
        let next_limit = words
            .get(next_pos)
            .map(|w| (w.from / fine.step_s + 1e-6).floor().max(0.0) as usize)
            .unwrap_or(n - 1);
        if snapped_to_word && next_limit <= k_edge {
            to = e_t;
        } else {
            let ref_db = fine.peak_db_in(k_edge.saturating_sub(ref_steps), k_edge);
            let cap = k_edge.saturating_add(tail_steps).min(next_limit).min(n - 1);
            let (k, _) = walk_end_to_fall(fine, k_edge, cap, ref_db);
            to = if snapped_to_word && k == k_edge {
                e_t
            } else {
                fine.step_time(k)
            };
        }
    }

    // Respect word times: push edges outward past any enclosing word (or to the closer silent
    // edge of that word), then keep voice outside that word until it falls by WORD_FALL_DB (at
    // most WORD_TAIL_MAX_S) without entering a neighbouring word.
    for _ in 0..words.len().saturating_add(1) {
        let mut moved = false;
        if let Some(wi) = enclosing_word(words, from) {
            let w = words[wi];
            if is_silent_between(fine, from, w.to) {
                from = w.to.clamp(0.0, fine.duration);
            } else {
                from = w.from.clamp(0.0, fine.duration);
                let k_edge = ((from / fine.step_s + 1e-6).floor().max(0.0) as usize).min(n - 1);
                let prev_limit = wi
                    .checked_sub(1)
                    .map(|p| (words[p].to / fine.step_s - 1e-6).ceil().max(0.0) as usize)
                    .unwrap_or(0);
                if prev_limit < k_edge && !fine.silent[k_edge] {
                    let ref_db = fine.peak_db_in(k_edge, (k_edge + ref_steps).min(n));
                    let floor = k_edge.saturating_sub(tail_steps).max(prev_limit);
                    let (k, _) = walk_start_to_fall(fine, k_edge, floor, ref_db);
                    if k != k_edge {
                        from = fine.step_time(k);
                    }
                }
            }
            moved = true;
        }
        if let Some(wi) = enclosing_word(words, to) {
            let w = words[wi];
            if is_silent_between(fine, w.from, to) {
                to = w.from.clamp(0.0, fine.duration);
            } else {
                to = w.to.clamp(0.0, fine.duration);
                let k_check = ((to / fine.step_s + 1e-6).floor().max(0.0) as usize).min(n - 1);
                let k_start = ((to / fine.step_s - 1e-6).ceil().max(0.0) as usize).min(n - 1);
                let next_limit = words
                    .get(wi + 1)
                    .map(|p| (p.from / fine.step_s + 1e-6).floor().max(0.0) as usize)
                    .unwrap_or(n - 1);
                if next_limit > k_start && !fine.silent[k_check] {
                    let ref_db = fine.peak_db_in(k_start.saturating_sub(ref_steps), k_start);
                    let cap = k_start.saturating_add(tail_steps).min(next_limit).min(n - 1);
                    let (k, _) = walk_end_to_fall(fine, k_start, cap, ref_db);
                    if k != k_start {
                        to = fine.step_time(k);
                    }
                }
            }
            moved = true;
        }
        if !moved {
            break;
        }
    }

    from = from.clamp(0.0, fine.duration);
    to = to.clamp(0.0, fine.duration);
    if to <= from {
        return None;
    }

    // Final invariant: never land strictly inside any cleaned word span.
    if enclosing_word(words, from).is_some() || enclosing_word(words, to).is_some() {
        return None;
    }

    // Set silence flags from the actual level at the final edges (silent on either adjacent
    // 20 ms step or fallen by WORD_FALL_DB), never from hitting a search limit in full voice.
    let start_silent = edge_is_silent(fine, from, true, ref_steps);
    let end_silent = edge_is_silent(fine, to, false, ref_steps);

    if require_silent_edges && (!start_silent || !end_silent) {
        return None;
    }

    Some((from, to, start_silent, end_silent))
}

/// Returns a `0..1` preference weight favouring whole lines and hooks of 4 to 12 seconds over
/// shorter fragments and longer rambling spans.
fn duration_weight(len_s: f32) -> f32 {
    let min_p = PREFERRED_MIN_S as f32;
    let max_p = PREFERRED_MAX_S as f32;
    if len_s < min_p {
        0.35 + 0.65 * smoothstep((len_s - 0.4) / (min_p - 0.4))
    } else if len_s <= max_p {
        1.0
    } else {
        1.0 - 0.35 * smoothstep((len_s - max_p) / 4.0)
    }
}

#[allow(clippy::too_many_arguments)]
fn score_line(
    prep: &PreparedStems,
    fine: &FineGrid,
    vm: &VocalMap,
    bt: &BeatTrack,
    from: f64,
    to: f64,
    start_silent: bool,
    end_silent: bool,
    had_words: bool,
    options: &LineOptions,
) -> Option<LiftedLine> {
    let begins_at = prep.begins_at;
    let sa = ((from * prep.rate).floor() as usize).min(prep.vocal.len());
    let sb = ((to * prep.rate).ceil() as usize).clamp(sa, prep.vocal.len());
    let voice_db = slice_db(&prep.vocal[sa..sb]);
    let mb = sb.min(prep.music.len());
    let ma = sa.min(mb);
    let music_db = slice_db(&prep.music[ma..mb]);
    if voice_db < SILENT_MUSIC_DB
        || (music_db > SILENT_MUSIC_DB && voice_db - music_db < options.min_voice_over_music_db)
    {
        return None;
    }

    let i0 = ((from / fine.step_s).floor() as usize).min(fine.sung.len());
    let i1 = ((to / fine.step_s).ceil() as usize).clamp(i0, fine.sung.len());
    if i1 <= i0 {
        return None;
    }
    let slice = &fine.sung[i0..i1];
    let cover = slice.iter().sum::<f32>() / slice.len().max(1) as f32;
    let active_vals: Vec<f32> = slice.iter().copied().filter(|&v| v >= 0.25).collect();
    if active_vals.is_empty() {
        return None;
    }
    let vocal_surety = active_vals.iter().sum::<f32>() / active_vals.len() as f32;
    if vocal_surety < options.min_cover {
        return None;
    }

    let step_s = (bt.beat_at(from) * f64::from(vocals::STEPS_PER_BEAT)).floor() as i32;
    let step_e = (bt.beat_at(to) * f64::from(vocals::STEPS_PER_BEAT)).ceil() as i32;
    let step_len = step_e.saturating_sub(step_s).max(1);
    let align = if bt.has_beats && bt.steady {
        vm.steps_per_bar()
    } else {
        vocals::STEPS_PER_BEAT
    };
    let hook = vm.hook_between(step_s, step_len, align);
    let lyrical = vm.lyrical_span(step_s, step_len);
    let start_score = if start_silent { 1.0 } else { 0.0 };
    let end_score = if end_silent { 1.0 } else { 0.0 };
    // Strongly favour whole lines and hooks of 4 to 12 seconds over shorter fragments.
    let len_s = (to - from) as f32;
    let dur_factor = duration_weight(len_s);
    let quality = smoothstep(cover / 0.5)
        * (0.25 + 0.75 * lyrical)
        * (0.2 + 0.8 * start_score)
        * (0.5 + 0.5 * end_score)
        * (0.45 + 0.55 * hook)
        * dur_factor;

    if quality < options.min_quality {
        return None;
    }

    // Beat certainty gently scales confidence (still works when beats are missing/doubtful).
    let beat_factor = if !bt.has_beats {
        0.82
    } else if !bt.steady {
        0.92
    } else {
        0.92 + 0.08 * bt.certainty
    };
    let confidence = (f64::from(quality) * beat_factor).clamp(0.0, 1.0);
    let is_hook = hook >= options.hook_threshold;

    let mut tags = Vec::new();
    let mut parts = Vec::new();
    if is_hook {
        tags.push(LineReason::RepeatsAsHook);
        parts.push("repeats as a hook");
    }
    if start_silent && end_silent {
        tags.push(LineReason::SilentEdges);
        parts.push("starts and ends in silence");
    }
    if vocal_surety >= 0.7 {
        tags.push(LineReason::DistinctFromMusic);
        parts.push("clear voice distinct from music");
    }
    if lyrical >= 0.6 {
        tags.push(LineReason::NotALoop);
    } else {
        parts.push("sounds somewhat repetitive");
    }
    if had_words {
        tags.push(LineReason::RespectsWords);
        parts.push("respects word boundaries");
    }
    if !bt.has_beats {
        tags.push(LineReason::NoSteadyBeat);
        parts.push("no steady beat found");
    } else if !bt.steady {
        tags.push(LineReason::DriftingBeat);
        parts.push("tempo drifts");
    } else {
        tags.push(LineReason::OnBeat);
    }

    let reason = if parts.is_empty() {
        "Sung line".to_string()
    } else {
        let mut s = parts.join(", ");
        if let Some(first) = s.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        s
    };

    let from_out = (begins_at + from).clamp(begins_at, begins_at + fine.duration);
    let to_out = (begins_at + to).clamp(from_out, begins_at + fine.duration);

    Some(LiftedLine {
        from: from_out,
        to: to_out,
        confidence,
        is_hook,
        hook_score: hook,
        score: PhraseScore { cover, start: start_score, end: end_score, lyrical, hook, quality },
        vocal_surety,
        tags,
        reason,
    })
}
