//! Places a lifted vocal line over a stretch of the next song.
//!
//! Enforces the rules from `#445` section 1 and `#518`:
//! - Pitch shifts of `-1`, `0`, or `+1` semitone only (never `±2` or more).
//! - Tempo change free up to `±5 %`, allowed with cost up to `±10 %`, rejected above `±10 %`
//!   when both songs have confident beats.
//! - When the next song has a singer, the lifted line ends `0.4` to `1.0` seconds before the new
//!   singer starts; never two singers at once.
//! - If nothing fits (tempo gap, no room before the new singer, harmony clash, heavy masking,
//!   or no real voice), returns [`PlacementResult::NoFit`] with a plain-word reason.

use crate::error::Result;
use crate::grid::BeatTrack;
use crate::lines::{FineGrid, LiftedLine};
use crate::mashup::{
    consonance_kernel, dot12, frame_chroma_flatness_median, harmony01, instrumental_chroma, rotate,
    slice_chroma_raw_and_norm, slice_db, tempo_cost, tempo_ratio, MashupFeatures, KEY_RANGE_MAX,
    TEMPO_FREE, TEMPO_TOLERANCE, TWO_STEM_BASS_WEIGHT,
};
use crate::sound::{clean_words, TwoStems, WordTime};
use chilpa_chiltuipa_beats::Beat;

/// Minimum silence gap before the next song's singer starts, in seconds (`#518`).
pub const GAP_MIN_S: f64 = 0.4;
/// Maximum silence gap before the next song's singer starts, in seconds (`#518`).
pub const GAP_MAX_S: f64 = 1.0;

/// Options controlling how a lifted line is matched onto the next song.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatchOptions {
    /// Allowed key shift in semitones (clamped to `0..=1` per `#518`).
    pub key_range: i32,
    /// Tempo change allowed without cost (default `0.05` = `±5 %`).
    pub tempo_free: f64,
    /// Maximum tempo change allowed when carrying a voice over (default `0.10` = `±10 %`).
    pub tempo_tolerance: f64,
    /// Weight of the bass band (`30–260 Hz`) versus upper music (`260–4000 Hz`).
    pub bass_weight: f32,
    /// Minimum overall harmony score (`0..1`) required for pitched singing over harmonic music.
    pub min_harmony: f32,
    /// Maximum vocal-band masking (`0..1`) tolerated before reporting `TooMasked`.
    pub max_masking: f32,
    /// Loudness adjustment (dB) applied to the vocal song (0.0 when already normalised).
    pub vocal_gain_db: f32,
    /// Loudness adjustment (dB) applied to the next song (0.0 when already normalised).
    pub next_gain_db: f32,
    /// Penalty per semitone of key shift (ClubCraft uses `0.06`).
    pub key_shift_cost: f32,
}

impl Default for MatchOptions {
    fn default() -> Self {
        Self {
            key_range: KEY_RANGE_MAX,
            tempo_free: TEMPO_FREE,
            tempo_tolerance: TEMPO_TOLERANCE,
            bass_weight: TWO_STEM_BASS_WEIGHT,
            min_harmony: 0.42,
            max_masking: 0.85,
            vocal_gain_db: 0.0,
            next_gain_db: 0.0,
            key_shift_cost: 0.06,
        }
    }
}

/// Bar-by-bar harmony and masking breakdown for a placed line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarMatch {
    /// Start time (s) within the next song.
    pub from: f64,
    /// End time (s) within the next song.
    pub to: f64,
    /// Harmony score (`0..1`), or `0.5` when the backing bar has only silence/drums.
    pub harmony: f32,
    /// Masking in the vocal band (`0..1`).
    pub masking: f32,
}

/// Why a line could not be laid over the next song.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoFitReason {
    /// The line contains no clear voice energy.
    NoVoice,
    /// The next song stretch is shorter than the line.
    TooShort,
    /// Tempos differ by more than the allowed tolerance (even half/double time).
    NoTempoMatch,
    /// The line cannot end 0.4 to 1.0 s before the next singer starts.
    NoRoomBeforeSinger,
    /// Notes clash too badly at -1, 0, and +1 semitone.
    HarmonyClash,
    /// The next song's music covers the vocal band too heavily.
    TooMasked,
}

impl NoFitReason {
    /// Plain-word description of the refusal.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoVoice => "no clear voice found in the lifted line",
            Self::TooShort => "next song stretch is shorter than the line",
            Self::NoTempoMatch => "tempo difference exceeds the 10% limit",
            Self::NoRoomBeforeSinger => "no room to end 0.4 to 1 s before the next singer starts",
            Self::HarmonyClash => "notes clash even one semitone up or down",
            Self::TooMasked => "next song's music covers the vocal band too heavily",
        }
    }
}

/// Summary figures reported alongside a refusal.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MatchDiagnostics {
    pub best_harmony: Option<f32>,
    pub best_masking: Option<f32>,
    pub tempo_ratio: Option<f64>,
    pub next_singer_at: Option<f64>,
}

/// Successful placement of a vocal line onto the next song.
#[derive(Debug, Clone, PartialEq)]
pub struct Placement {
    /// Time (s, including `next.begins_at`) where the lifted line starts in the next song.
    pub at: f64,
    /// Time (s) where the lifted line ends in the next song.
    pub ends_at: f64,
    /// Silence gap (s) before the next singer starts (`0.4..=1.0`), or `None` if no singer.
    pub gap_before_next_singer: Option<f64>,
    /// Key shift in semitones (`-1`, `0`, or `+1`).
    pub key_shift: i32,
    /// Tempo ratio applied to the vocal line (`next_bpm / src_bpm`, folded half/double time).
    pub tempo_ratio: f64,
    /// True when both songs had confident beats to measure tempo.
    pub tempo_known: bool,
    /// Overall score (`0..1`) after tempo and key shift cost.
    pub score: f32,
    /// Fit score (`0..1`) combining harmony, weakest bar and masking.
    pub fit: f32,
    /// Weighted mean harmony across the placement (`0..1`).
    pub harmony: f32,
    /// Weakest bar harmony (`0..1`).
    pub harmony_min: f32,
    /// Mean masking by the next song's vocal-band music (`0..1`).
    pub masking: f32,
    /// Combined tempo and key-shift cost.
    pub cost: f32,
    /// Bar-by-bar breakdown over the placement.
    pub per_bar: Vec<BarMatch>,
    /// True when the line was treated as unpitched rap/speech (distinct from bleed).
    pub unpitched_rap: bool,
    /// Plain-word explanation of why this spot was chosen.
    pub reason: String,
}

/// Outcome of trying to lay a lifted line over a stretch of the next song.
#[derive(Debug, Clone, PartialEq)]
pub enum PlacementResult {
    Fit(Placement),
    NoFit {
        reason: NoFitReason,
        message: String,
        diagnostics: MatchDiagnostics,
    },
}

fn no_fit(reason: NoFitReason, diagnostics: MatchDiagnostics) -> PlacementResult {
    PlacementResult::NoFit {
        reason,
        message: reason.as_str().to_string(),
        diagnostics,
    }
}

/// Evaluates where `line` fits over `next` using default [`MatchOptions`].
pub fn place_line(
    line: &LiftedLine,
    source: &TwoStems<'_>,
    source_beats: &[Beat],
    next: &TwoStems<'_>,
    next_beats: &[Beat],
    next_words: &[WordTime],
) -> Result<PlacementResult> {
    place_line_with(
        line,
        source,
        source_beats,
        next,
        next_beats,
        next_words,
        &MatchOptions::default(),
    )
}

/// Evaluates where `line` fits over `next` with explicit [`MatchOptions`].
pub fn place_line_with(
    line: &LiftedLine,
    source: &TwoStems<'_>,
    source_beats: &[Beat],
    next: &TwoStems<'_>,
    next_beats: &[Beat],
    next_words: &[WordTime],
    options: &MatchOptions,
) -> Result<PlacementResult> {
    let src_prep = source.prepare()?;
    let next_prep = next.prepare()?;
    let src_bt = BeatTrack::from_beats(source_beats, src_prep.begins_at, src_prep.duration);
    let next_bt = BeatTrack::from_beats(next_beats, next_prep.begins_at, next_prep.duration);

    let local_from = (line.from - src_prep.begins_at).clamp(0.0, src_prep.duration);
    let local_to = (line.to - src_prep.begins_at).clamp(local_from, src_prep.duration);
    let a = ((local_from * src_prep.rate).floor() as usize).min(src_prep.vocal.len());
    let b = ((local_to * src_prep.rate).ceil() as usize).clamp(a, src_prep.vocal.len());
    let vocal_slice = &src_prep.vocal[a..b];
    let vocal_db = slice_db(vocal_slice);
    if vocal_slice.is_empty() || vocal_db < -75.0 || line.vocal_surety < 0.2 {
        return Ok(no_fit(NoFitReason::NoVoice, MatchDiagnostics::default()));
    }

    let (ratio, tempo_known) = match (src_bt.bpm(), next_bt.bpm()) {
        (Some(vb), Some(ib)) => match tempo_ratio(vb, ib, options.tempo_tolerance) {
            Some(r) => (r, true),
            None => {
                return Ok(no_fit(
                    NoFitReason::NoTempoMatch,
                    MatchDiagnostics::default(),
                ));
            }
        },
        _ => (1.0, false),
    };

    let line_len = (local_to - local_from).max(0.0);
    let placed_len = line_len / ratio.max(0.1);
    if placed_len <= 0.0 || placed_len > next_prep.duration + 1e-9 {
        return Ok(no_fit(
            NoFitReason::TooShort,
            MatchDiagnostics { tempo_ratio: Some(ratio), ..Default::default() },
        ));
    }

    let next_fine = FineGrid::from_prepared(&next_prep);
    let local_next_words: Vec<WordTime> = next_words
        .iter()
        .map(|w| WordTime { from: w.from - next_prep.begins_at, to: w.to - next_prep.begins_at })
        .collect();
    let cleaned_next_words = clean_words(&local_next_words, next_prep.duration);
    let next_singer_at = find_next_singer_start(&next_fine, &cleaned_next_words);

    let (win_lo, win_hi) = match next_singer_at {
        Some(t_singer) => {
            let lo = (t_singer - GAP_MAX_S - placed_len).max(0.0);
            let hi = (t_singer - GAP_MIN_S - placed_len).min(next_prep.duration - placed_len);
            if lo > hi + 1e-6 {
                return Ok(no_fit(
                    NoFitReason::NoRoomBeforeSinger,
                    MatchDiagnostics {
                        tempo_ratio: Some(ratio),
                        next_singer_at: Some(next_prep.begins_at + t_singer),
                        ..Default::default()
                    },
                ));
            }
            (lo, hi.max(lo))
        }
        None => (0.0, (next_prep.duration - placed_len).max(0.0)),
    };

    let (_, v_chroma) = slice_chroma_raw_and_norm(vocal_slice, src_prep.rate, 100.0, 2000.0);
    let v_flatness = frame_chroma_flatness_median(vocal_slice, src_prep.rate, 100.0, 2000.0);
    // Gate unpitched-rap bypass on per-frame power-chroma entropy and non-leaked voice certainty
    // so multi-note sung melodies still undergo harmony and key-shift checks.
    let unpitched_rap = v_flatness >= 0.65 && line.vocal_surety >= 0.55;

    let inst_features = MashupFeatures::compute(&next_prep, &next_bt, options.next_gain_db);
    let max_key = options.key_range.clamp(0, KEY_RANGE_MAX);
    let starts = candidate_starts(win_lo, win_hi, &next_bt, next_singer_at);

    let t_cost = if tempo_known {
        tempo_cost(ratio, options.tempo_free, options.tempo_tolerance)
    } else {
        0.04
    };

    let mut best_fit: Option<Placement> = None;
    let mut best_raw_harmony: Option<f32> = None;
    let mut best_raw_masking: Option<f32> = None;

    for &start in &starts {
        let gap = next_singer_at.map(|ts| ts - (start + placed_len));
        // Double-check the hard 0.4..=1.0 s window against floating-point edge drift.
        if let Some(g) = gap {
            if !(GAP_MIN_S - 1e-6..=GAP_MAX_S + 1e-6).contains(&g) {
                continue;
            }
        }
        for key_shift in -max_key..=max_key {
            let eval = evaluate_slot(
                &inst_features,
                &next_bt,
                &v_chroma,
                vocal_db,
                start,
                placed_len,
                key_shift,
                unpitched_rap,
                options,
            );
            best_raw_harmony = Some(best_raw_harmony.map_or(eval.harmony, |h| h.max(eval.harmony)));
            best_raw_masking = Some(best_raw_masking.map_or(eval.masking, |m| m.min(eval.masking)));

            if !unpitched_rap && eval.harmony < options.min_harmony {
                continue;
            }
            if eval.masking > options.max_masking {
                continue;
            }

            let k_cost = key_shift.unsigned_abs() as f32 * options.key_shift_cost;
            let cost = t_cost + k_cost;
            let fit = (0.7 * eval.harmony + 0.3 * eval.harmony_min - 0.18 * eval.masking).clamp(0.0, 1.0);
            let score = (fit - cost).clamp(0.0, 1.0);
            let candidate = Placement {
                at: next_prep.begins_at + start,
                ends_at: next_prep.begins_at + start + placed_len,
                gap_before_next_singer: gap.map(|g| g.clamp(GAP_MIN_S, GAP_MAX_S)),
                key_shift,
                tempo_ratio: ratio,
                tempo_known,
                score,
                fit,
                harmony: eval.harmony,
                harmony_min: eval.harmony_min,
                masking: eval.masking,
                cost,
                per_bar: eval.per_bar,
                unpitched_rap,
                reason: describe_placement(key_shift, ratio, tempo_known, gap, eval.harmony, eval.masking, unpitched_rap),
            };
            if best_fit.as_ref().is_none_or(|cur| candidate.score > cur.score) {
                best_fit = Some(candidate);
            }
        }
    }

    if let Some(p) = best_fit {
        return Ok(PlacementResult::Fit(p));
    }

    let diag = MatchDiagnostics {
        best_harmony: best_raw_harmony,
        best_masking: best_raw_masking,
        tempo_ratio: Some(ratio),
        next_singer_at: next_singer_at.map(|t| next_prep.begins_at + t),
    };
    let reason = if !unpitched_rap && best_raw_harmony.is_some_and(|h| h < options.min_harmony) {
        NoFitReason::HarmonyClash
    } else if best_raw_masking.is_some_and(|m| m > options.max_masking) {
        NoFitReason::TooMasked
    } else {
        NoFitReason::NoRoomBeforeSinger
    };
    Ok(no_fit(reason, diag))
}

struct SlotEval {
    harmony: f32,
    harmony_min: f32,
    masking: f32,
    per_bar: Vec<BarMatch>,
}

#[allow(clippy::too_many_arguments)]
fn evaluate_slot(
    inst: &MashupFeatures,
    bt: &BeatTrack,
    v_chroma: &[f32; 12],
    vocal_db: f32,
    start: f64,
    placed_len: f64,
    key_shift: i32,
    unpitched_rap: bool,
    options: &MatchOptions,
) -> SlotEval {
    let shifted = rotate(v_chroma, key_shift);
    let kern = consonance_kernel(&shifted);
    let end = start + placed_len;
    let b0 = bt.bar_at(start).floor() as i32;
    let b1 = (bt.bar_at(end).ceil() as i32).max(b0 + 1);
    let mut per_bar = Vec::new();
    let mut hs = 0.0_f32;
    let mut ms = 0.0_f32;
    let mut ws = 0.0_f32;
    let mut hmin = 1.0_f32;

    for b in b0..b1 {
        let bt0 = bt.time_of_bar(f64::from(b)).max(start);
        let bt1 = bt.time_of_bar(f64::from(b + 1)).min(end);
        let ov = (bt1 - bt0).max(0.0) as f32;
        if ov <= 1e-4 {
            continue;
        }
        let bar_idx = if inst.bars.len() == 1 {
            inst.first_bar
        } else {
            b.clamp(inst.first_bar, inst.last_bar().saturating_sub(1))
        };
        let (h, m) = match inst.bar(bar_idx) {
            Some(bf) => {
                let h = if unpitched_rap {
                    0.6
                } else {
                    match instrumental_chroma(bf, options.bass_weight) {
                        Some(u) => harmony01(dot12(&kern, &u)),
                        None => 0.5,
                    }
                };
                let m = ((bf.other_vband_db + options.next_gain_db)
                    - (vocal_db + options.vocal_gain_db)
                    + 3.0)
                    / 12.0;
                (h, m.clamp(0.0, 1.0))
            }
            None => (0.5, 0.0),
        };
        per_bar.push(BarMatch { from: bt0, to: bt1, harmony: h, masking: m });
        hs += ov * h;
        ms += ov * m;
        ws += ov;
        hmin = hmin.min(h);
    }

    if ws <= 0.0 {
        return SlotEval { harmony: 0.5, harmony_min: 0.5, masking: 0.0, per_bar };
    }
    SlotEval {
        harmony: hs / ws,
        harmony_min: hmin,
        masking: ms / ws,
        per_bar,
    }
}

/// Finds when the next song's singer starts (8 consecutive active 20 ms steps = 160 ms, or
/// earliest word) so brief percussion/bleed ticks do not block an instrumental intro.
fn find_next_singer_start(fine: &FineGrid, words: &[WordTime]) -> Option<f64> {
    let mut audio_start: Option<f64> = None;
    let mut run = 0usize;
    for (i, &s) in fine.silent.iter().enumerate() {
        if !s {
            run += 1;
            if run >= 8 {
                audio_start = Some(fine.step_time(i + 1 - run));
                break;
            }
        } else {
            run = 0;
        }
    }
    let word_start = words.first().map(|w| w.from);
    match (audio_start, word_start) {
        (Some(a), Some(w)) => Some(a.min(w)),
        (Some(a), None) => Some(a),
        (None, Some(w)) => Some(w),
        (None, None) => None,
    }
}

/// Picks candidate start times inside `[lo, hi]`, including beat/bar snaps when available.
fn candidate_starts(lo: f64, hi: f64, bt: &BeatTrack, next_singer_at: Option<f64>) -> Vec<f64> {
    let mut out = Vec::new();
    if let Some(bar_t) = bt.snap_in_range(lo, hi, f64::from(bt.grid.beats_per_bar.max(1))) {
        out.push(bar_t);
    }
    if let Some(beat_t) = bt.snap_in_range(lo, hi, 1.0) {
        out.push(beat_t);
    }
    if next_singer_at.is_some() {
        // Sample the 0.6 s window (preferring ~0.7 s gap in the middle).
        let mid = 0.5 * (lo + hi);
        out.push(mid);
        let span = (hi - lo).max(0.0);
        if span > 1e-4 {
            for k in 0..=4 {
                out.push(lo + span * f64::from(k) / 4.0);
            }
        }
    } else {
        let span = (hi - lo).max(0.0);
        let steps = (span / 1.0).ceil().clamp(1.0, 24.0) as usize;
        for k in 0..=steps {
            out.push(lo + span * k as f64 / steps as f64);
        }
    }
    out.sort_by(|a, b| a.total_cmp(b));
    out.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    out
}

fn describe_placement(
    key_shift: i32,
    ratio: f64,
    tempo_known: bool,
    gap: Option<f64>,
    harmony: f32,
    masking: f32,
    unpitched_rap: bool,
) -> String {
    let mut parts = Vec::new();
    if unpitched_rap {
        parts.push("unpitched rap line over the music".to_string());
    } else if harmony >= 0.7 {
        parts.push("notes fit well".to_string());
    } else {
        parts.push("notes fit acceptably".to_string());
    }
    match key_shift {
        1 => parts.push("shifted one semitone up".to_string()),
        -1 => parts.push("shifted one semitone down".to_string()),
        _ => parts.push("kept in original key".to_string()),
    }
    if !tempo_known {
        parts.push("beat uncertain so tempo was left unchanged".to_string());
    } else if (ratio - 1.0).abs() <= TEMPO_FREE + 1e-6 {
        parts.push("tempo matches within 5%".to_string());
    } else {
        parts.push(format!("tempo adjusted by {:.1}%", (ratio - 1.0) * 100.0));
    }
    if let Some(g) = gap {
        parts.push(format!("ends {g:.2} s before the next singer starts"));
    } else {
        parts.push("no next singer in this stretch".to_string());
    }
    if masking >= 0.5 {
        parts.push("music is somewhat busy under the voice".to_string());
    }
    let mut s = parts.join(", ");
    if let Some(first) = s.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    s
}
