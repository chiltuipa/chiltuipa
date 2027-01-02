//! Places a lifted vocal line over a stretch of the next song.
//!
//! Enforces the rules from `#445` section 1 and `#518`:
//! - Pitch shifts of `-1`, `0`, or `+1` semitone only (never `±2` or more).
//! - Tempo change free up to `±5 %`, allowed with cost up to `±6 %`, rejected above `±6 %`
//!   (rule 17) when both songs have confident beats.
//! - Bars of the next song without notes (silence, drums only) say nothing about harmony and are left
//!   out of it; over such bars alone the line fits in its own key.
//! - When the next song has a singer, the lifted line ends `0.4` to `1.0` seconds before the new
//!   singer starts; never two singers at once.
//! - If nothing fits (tempo gap, no room before the new singer, harmony clash, heavy masking,
//!   or no real voice), returns [`PlacementResult::NoFit`] with a plain-word reason.

use crate::error::Result;
use crate::grid::BeatTrack;
use crate::lines::{FineGrid, LiftedLine, MIN_VOICE_OVER_MUSIC_DB, SILENT_MUSIC_DB};
use crate::mashup::{
    consonance_kernel, dot12, frame_chroma_flatness_median, harmony01, instrumental_chroma, rotate,
    slice_chroma_raw_and_norm, slice_db, tempo_cost, tempo_ratio_and_fold, MashupFeatures,
    KEY_RANGE_MAX, TEMPO_FREE, TEMPO_TOLERANCE, TWO_STEM_BASS_WEIGHT,
};
use crate::sound::{clean_words, TwoStems, WordTime};
use chilpa_chiltuipa_beats::Beat;

/// Minimum silence gap before the next song's singer starts, in seconds (`#518`).
pub const GAP_MIN_S: f64 = 0.4;
/// Maximum silence gap before the next song's singer starts, in seconds (`#518`).
pub const GAP_MAX_S: f64 = 1.0;
/// Default minimum weighted harmony score (`0..1`) for a pitched sung line ("notes fit well").
/// Chosen in the measured gap between out-of-tune/borderline lines (`0.42..=0.58`) and well-fitting
/// lines (`0.68..=0.77+`).
pub const MIN_HARMONY_DEFAULT: f32 = 0.65;
/// Default minimum weakest-bar harmony score (`0..1`) so one clashing bar cannot hide behind a
/// strong average.
pub const MIN_HARMONY_BAR_DEFAULT: f32 = 0.50;

/// Options controlling how a lifted line is matched onto the next song.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatchOptions {
    /// Allowed key shift in semitones (clamped to `0..=1` per `#518`).
    pub key_range: i32,
    /// Tempo change allowed without cost (default `0.05` = `±5 %`).
    pub tempo_free: f64,
    /// Maximum tempo change allowed when carrying a voice over (default and at most `0.06` = `±6 %`).
    pub tempo_tolerance: f64,
    /// Weight of the bass band (`30–260 Hz`) versus upper music (`260–4000 Hz`).
    pub bass_weight: f32,
    /// Minimum overall harmony score (`0..1`) required for pitched singing over harmonic music.
    /// Bars without notes do not count, here and in `min_harmony_bar`.
    pub min_harmony: f32,
    /// Minimum weakest-bar harmony score (`0..1`) required for pitched singing (clamped to
    /// `<= min_harmony`).
    pub min_harmony_bar: f32,
    /// Minimum voice RMS minus source music RMS (dB) required to place a line (ignored when
    /// source music is below `-75` dBFS).
    pub min_voice_over_music_db: f32,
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
            min_harmony: MIN_HARMONY_DEFAULT,
            min_harmony_bar: MIN_HARMONY_BAR_DEFAULT,
            min_voice_over_music_db: MIN_VOICE_OVER_MUSIC_DB,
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
    /// Harmony score (`0..1`), or `0.5` when the backing bar has only silence/drums. A bar that could
    /// not be measured counts as notes that do not fit (`0.0`).
    pub harmony: f32,
    /// False when the backing bar has only silence/drums, so its harmony counts for nothing.
    pub has_notes: bool,
    /// Masking in the vocal band (`0..1`).
    pub masking: f32,
}

/// Why a line could not be laid over the next song.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoFitReason {
    /// The line contains no clear voice energy.
    NoVoice,
    /// The separated voice is too weak against the source music to lift cleanly.
    WeakVoice,
    /// One or both songs lack certain beats, so the line cannot be laid over a beat.
    UncertainBeat,
    /// The next song stretch is shorter than the line.
    TooShort,
    /// Tempos differ by more than the allowed tolerance (even half/double time).
    NoTempoMatch,
    /// The line cannot end 0.4 to 1.0 s before the next singer starts.
    NoRoomBeforeSinger,
    /// No matching beat position fits in the available window.
    NoBeatInWindow,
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
            Self::WeakVoice => "voice is too weak against the source music to lift cleanly",
            Self::UncertainBeat => "beats are not certain enough to place the line on the beat",
            Self::TooShort => "next song stretch is shorter than the line",
            Self::NoTempoMatch => "tempo difference exceeds the 6% limit",
            Self::NoRoomBeforeSinger => "no room to end 0.4 to 1 s before the next singer starts",
            Self::NoBeatInWindow => "no matching beat fits in the available window",
            Self::HarmonyClash => "notes do not fit cleanly even one semitone up or down",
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
    /// Weighted mean harmony over the bars with notes (`0..1`), or `0.5` when none has any.
    pub harmony: f32,
    /// Weakest harmony of a bar with notes (`0..1`), or `0.5` when none has any.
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
    if !line.from.is_finite() || !line.to.is_finite() || !line.vocal_surety.is_finite() {
        return Ok(no_fit(NoFitReason::NoVoice, MatchDiagnostics::default()));
    }
    let src_bt = BeatTrack::from_beats(source_beats, src_prep.begins_at, src_prep.duration);
    let next_bt = BeatTrack::from_beats(next_beats, next_prep.begins_at, next_prep.duration);

    let local_from = (line.from - src_prep.begins_at).clamp(0.0, src_prep.duration);
    let local_to = (line.to - src_prep.begins_at).clamp(local_from, src_prep.duration);
    let a = ((local_from * src_prep.rate).floor() as usize).min(src_prep.vocal.len());
    let b = ((local_to * src_prep.rate).ceil() as usize).clamp(a, src_prep.vocal.len());
    let vocal_slice = &src_prep.vocal[a..b];
    let vocal_db = slice_db(vocal_slice);
    if vocal_slice.is_empty() || vocal_db < SILENT_MUSIC_DB || line.vocal_surety < 0.2 {
        return Ok(no_fit(NoFitReason::NoVoice, MatchDiagnostics::default()));
    }
    let mb = b.min(src_prep.music.len());
    let ma = a.min(mb);
    let src_music_db = slice_db(&src_prep.music[ma..mb]);
    if src_music_db > SILENT_MUSIC_DB
        && vocal_db - src_music_db < options.min_voice_over_music_db
    {
        return Ok(no_fit(NoFitReason::WeakVoice, MatchDiagnostics::default()));
    }

    let tempo_tol = if options.tempo_tolerance.is_finite() {
        options.tempo_tolerance.clamp(0.0, TEMPO_TOLERANCE)
    } else {
        0.0
    };
    let (vb, ib) = match (src_bt.bpm(), next_bt.bpm()) {
        (Some(vb), Some(ib)) => (vb, ib),
        _ => {
            return Ok(no_fit(
                NoFitReason::UncertainBeat,
                MatchDiagnostics::default(),
            ));
        }
    };
    let (ratio, fold) = match tempo_ratio_and_fold(vb, ib, tempo_tol) {
        Some(pair) => pair,
        None => {
            return Ok(no_fit(
                NoFitReason::NoTempoMatch,
                MatchDiagnostics::default(),
            ));
        }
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
    let pos = src_bt.beat_at(local_from);
    let (beat_phases, bar_phase) = if (fold - 1.0).abs() < 1e-9 {
        let bp = pos.rem_euclid(1.0);
        let barp = if src_bt.downbeat_certainty >= 0.25
            && next_bt.downbeat_certainty >= 0.25
            && src_bt.grid.beats_per_bar == next_bt.grid.beats_per_bar
        {
            Some(pos.rem_euclid(f64::from(src_bt.grid.beats_per_bar.max(1))))
        } else {
            None
        };
        (vec![bp], barp)
    } else if fold > 1.0 {
        // Slow to fast (e.g. 70 to 140 BPM): one source beat spans two next beats; bars do not
        // correspond 1:1.
        (vec![(pos * fold).rem_euclid(1.0)], None)
    } else {
        // Fast to slow (e.g. 140 to 70 BPM): both halves of the longer beat keep the subdivision.
        let bp0 = (pos * fold).rem_euclid(1.0);
        let bp1 = (bp0 + 0.5).rem_euclid(1.0);
        (vec![bp0, bp1], None)
    };
    let starts = candidate_starts(win_lo, win_hi, &next_bt, &beat_phases, bar_phase);
    if starts.is_empty() {
        return Ok(no_fit(
            NoFitReason::NoBeatInWindow,
            MatchDiagnostics {
                tempo_ratio: Some(ratio),
                next_singer_at: next_singer_at.map(|t| next_prep.begins_at + t),
                ..Default::default()
            },
        ));
    }
    let mid_gap = 0.5 * (GAP_MIN_S + GAP_MAX_S);

    let t_cost = tempo_cost(ratio, options.tempo_free, tempo_tol);

    let mut best_fit: Option<(f32, f64, Placement)> = None;
    let mut best_raw_harmony: Option<f32> = None;
    let mut best_raw_masking: Option<f32> = None;
    let mut harmony_refusals = 0usize;
    let mut mask_refusals = 0usize;

    let min_harmony_bar = options.min_harmony_bar.min(options.min_harmony);
    for &(start, align_tier) in &starts {
        let gap = next_singer_at.map(|ts| ts - (start + placed_len));
        // Double-check the hard 0.4..=1.0 s window against floating-point edge drift.
        if let Some(g) = gap {
            if !(GAP_MIN_S - 1e-6..=GAP_MAX_S + 1e-6).contains(&g) {
                continue;
            }
        }
        let align_bonus = if align_tier == 2 { 0.04_f32 } else { 0.0_f32 };
        let gap_dist = gap.map_or(0.0, |g| (g - mid_gap).abs());
        let mut slot_harmonized = false;
        let mut slot_masked = false;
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
            // Without notes below there is nothing to shift the key towards.
            if !eval.has_notes && key_shift != 0 {
                continue;
            }
            if eval.has_notes {
                best_raw_harmony = Some(best_raw_harmony.map_or(eval.harmony, |h| h.max(eval.harmony)));
            }
            best_raw_masking = Some(best_raw_masking.map_or(eval.masking, |m| m.min(eval.masking)));

            if eval.has_notes
                && !unpitched_rap
                && (eval.harmony < options.min_harmony || eval.harmony_min < min_harmony_bar)
            {
                continue;
            }
            slot_harmonized = true;
            if eval.masking > options.max_masking {
                slot_masked = true;
                continue;
            }

            let k_cost = key_shift.unsigned_abs() as f32 * options.key_shift_cost;
            let cost = t_cost + k_cost;
            let fit = (0.7 * eval.harmony + 0.3 * eval.harmony_min - 0.18 * eval.masking).clamp(0.0, 1.0);
            let score = (fit - cost).clamp(0.0, 1.0);
            let rank = score + align_bonus;
            let candidate = Placement {
                at: next_prep.begins_at + start,
                ends_at: next_prep.begins_at + start + placed_len,
                gap_before_next_singer: gap.map(|g| g.clamp(GAP_MIN_S, GAP_MAX_S)),
                key_shift,
                tempo_ratio: ratio,
                tempo_known: true,
                score,
                fit,
                harmony: eval.harmony,
                harmony_min: eval.harmony_min,
                masking: eval.masking,
                cost,
                unpitched_rap,
                reason: describe_placement(&eval, key_shift, ratio, gap, unpitched_rap),
                per_bar: eval.per_bar,
            };
            let better = match best_fit.as_ref() {
                None => true,
                Some(&(br, bg, _)) => {
                    rank > br + 1e-6 || ((rank - br).abs() <= 1e-6 && gap_dist + 1e-6 < bg)
                }
            };
            if better {
                best_fit = Some((rank, gap_dist, candidate));
            }
        }
        // Count refusal reason per position so two clashing side shifts (±1) do not outvote a
        // harmonizing shift (0) that was rejected for masking.
        if !slot_harmonized {
            harmony_refusals += 1;
        } else if slot_masked {
            mask_refusals += 1;
        }
    }

    if let Some((_, _, p)) = best_fit {
        return Ok(PlacementResult::Fit(p));
    }

    let diag = MatchDiagnostics {
        best_harmony: best_raw_harmony,
        best_masking: best_raw_masking,
        tempo_ratio: Some(ratio),
        next_singer_at: next_singer_at.map(|t| next_prep.begins_at + t),
    };
    let reason = if harmony_refusals == 0 && mask_refusals == 0 {
        NoFitReason::NoRoomBeforeSinger
    } else if harmony_refusals >= mask_refusals {
        NoFitReason::HarmonyClash
    } else {
        NoFitReason::TooMasked
    };
    Ok(no_fit(reason, diag))
}

struct SlotEval {
    /// False when only silence or drums lie below the line.
    has_notes: bool,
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
    let mut ms = 0.0_f32;
    let mut ws = 0.0_f32;
    let min_bar_ov = (0.25 * bt.grid.beat_len()).max(1e-3) as f32;

    for b in b0..b1 {
        let bt0 = bt.time_of_bar(f64::from(b)).max(start);
        let bt1 = bt.time_of_bar(f64::from(b + 1)).min(end);
        let ov = (bt1 - bt0).max(0.0) as f32;
        if ov <= 1e-4 {
            continue;
        }
        // A bar that was not measured may hold any notes, so it counts as notes that do not fit.
        // It never takes over what was measured in another bar.
        let (notes, m) = match inst.bar(b).filter(|bf| bf.measured) {
            Some(bf) => {
                let notes = instrumental_chroma(bf, options.bass_weight)
                    .map(|u| harmony01(dot12(&kern, &u)));
                let m = ((bf.other_vband_db + options.next_gain_db)
                    - (vocal_db + options.vocal_gain_db)
                    + 3.0)
                    / 12.0;
                (notes, m.clamp(0.0, 1.0))
            }
            None => (Some(0.0), 0.0),
        };
        let h = if unpitched_rap { 0.6 } else { notes.unwrap_or(0.5) };
        per_bar.push(BarMatch { from: bt0, to: bt1, harmony: h, has_notes: notes.is_some(), masking: m });
        ms += ov * m;
        ws += ov;
    }

    if ws <= 0.0 {
        // A line without length fits nowhere: keep the harmony limits on.
        return SlotEval { has_notes: true, harmony: 0.5, harmony_min: 0.5, masking: 0.0, per_bar };
    }
    // Leave bars without notes out of the harmony, and bars touched only by a silent lead-in or
    // < 1/4 beat unless no other bar has a significant overlap.
    let overlap = |b: &BarMatch| (b.to - b.from) as f32;
    let any_long = per_bar.iter().any(|b| overlap(b) >= min_bar_ov);
    let mut hs = 0.0_f32;
    let mut hw = 0.0_f32;
    let mut hmin = 1.0_f32;
    for b in &per_bar {
        let ov = overlap(b);
        if b.has_notes && (ov >= min_bar_ov || !any_long) {
            hs += ov * b.harmony;
            hw += ov;
            hmin = hmin.min(b.harmony);
        }
    }
    let has_notes = hw > 0.0;
    let (harmony, harmony_min) = if has_notes {
        (hs / hw, hmin)
    } else if unpitched_rap {
        (0.6, 0.6)
    } else {
        (0.5, 0.5)
    };
    SlotEval { has_notes, harmony, harmony_min, masking: ms / ws, per_bar }
}

/// Finds when the next song's singer starts (either >= 160 ms of active voice inside a 0.50 s
/// window so short syllables with short gaps are caught, or >= 100 ms in a row so a single short
/// opening word before a pause is caught, or the earliest word time). Isolated blips <= 80 ms
/// are ignored so brief bleed ticks do not block an intro.
fn find_next_singer_start(fine: &FineGrid, words: &[WordTime]) -> Option<f64> {
    const WIN_STEPS: usize = 25; // 0.50 s at 20 ms/step
    const WIN_ACTIVE_MIN: usize = 8; // 160 ms inside 0.50 s
    const RUN_MIN: usize = 5; // 100 ms contiguous short word

    let n = fine.silent.len();
    let mut win_active = 0usize;
    let mut win_start: Option<f64> = None;
    for i in 0..n {
        if !fine.silent[i] {
            win_active += 1;
        }
        if i >= WIN_STEPS && !fine.silent[i - WIN_STEPS] {
            win_active -= 1;
        }
        if win_active >= WIN_ACTIVE_MIN {
            let lo = (i + 1).saturating_sub(WIN_STEPS);
            if let Some(first) = (lo..=i).find(|&k| !fine.silent[k]) {
                win_start = Some(fine.step_time(first));
                break;
            }
        }
    }

    let mut run = 0usize;
    let mut run_start: Option<f64> = None;
    for (i, &s) in fine.silent.iter().enumerate() {
        if !s {
            run += 1;
            if run >= RUN_MIN {
                run_start = Some(fine.step_time(i + 1 - run));
                break;
            }
        } else {
            run = 0;
        }
    }

    let audio_start = match (win_start, run_start) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    let word_start = words.first().map(|w| w.from);
    match (audio_start, word_start) {
        (Some(a), Some(w)) => Some(a.min(w)),
        (Some(a), None) => Some(a),
        (None, Some(w)) => Some(w),
        (None, None) => None,
    }
}

/// Picks phase-aligned candidate `(start_time, align_tier)` pairs inside `[lo, hi]`.
///
/// `align_tier` is `2` for matching the source bar+beat phase and `1` for matching the source
/// beat phase. Off-beat positions are never emitted. At most `1024` positions per phase are tried
/// (about 8.5 minutes at 120 BPM) so hostile beat tracks stay bounded.
fn candidate_starts(
    lo: f64,
    hi: f64,
    bt: &BeatTrack,
    beat_phases: &[f64],
    bar_phase: Option<f64>,
) -> Vec<(f64, u8)> {
    const MAX_CANDS_PER_PHASE: usize = 1024;
    let mut out: Vec<(f64, u8)> = Vec::new();
    let push_phase = |out: &mut Vec<(f64, u8)>, step: f64, phase: f64, tier: u8| {
        if !bt.has_beats || !lo.is_finite() || !hi.is_finite() || hi < lo || step <= 0.0 {
            return;
        }
        let b0 = ((bt.beat_at(lo) - phase) / step).floor();
        let b1 = ((bt.beat_at(hi) - phase) / step).ceil();
        let mut k = b0;
        let mut guard = 0usize;
        while k <= b1 && guard < MAX_CANDS_PER_PHASE {
            let t = bt.time_of_beat(k * step + phase);
            if t >= lo - 1e-6 && t <= hi + 1e-6 {
                out.push((t.clamp(lo, hi), tier));
            }
            k += 1.0;
            guard += 1;
        }
    };
    if let Some(bp) = bar_phase {
        push_phase(&mut out, f64::from(bt.grid.beats_per_bar.max(1)), bp, 2);
    }
    for &bp in beat_phases {
        push_phase(&mut out, 1.0, bp, 1);
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
    let mut deduped: Vec<(f64, u8)> = Vec::with_capacity(out.len());
    for cand in out {
        if let Some(last) = deduped.last_mut() {
            if (cand.0 - last.0).abs() < 1e-3 {
                if cand.1 > last.1 {
                    *last = cand;
                }
                continue;
            }
        }
        deduped.push(cand);
    }
    deduped
}

fn describe_placement(
    eval: &SlotEval,
    key_shift: i32,
    ratio: f64,
    gap: Option<f64>,
    unpitched_rap: bool,
) -> String {
    let mut parts = Vec::new();
    if !eval.has_notes && unpitched_rap {
        parts.push("unpitched rap line over only rhythm or silence".to_string());
    } else if !eval.has_notes {
        parts.push("only rhythm or silence below the line".to_string());
    } else if unpitched_rap {
        parts.push("unpitched rap line over the music".to_string());
    } else if eval.harmony >= MIN_HARMONY_DEFAULT {
        parts.push("notes fit well".to_string());
    } else {
        parts.push("notes meet requested harmony limit".to_string());
    }
    match key_shift {
        1 => parts.push("shifted one semitone up".to_string()),
        -1 => parts.push("shifted one semitone down".to_string()),
        _ => parts.push("kept in original key".to_string()),
    }
    if (ratio - 1.0).abs() <= TEMPO_FREE + 1e-6 {
        parts.push("tempo matches within 5%".to_string());
    } else {
        parts.push(format!("tempo adjusted by {:.1}%", (ratio - 1.0) * 100.0));
    }
    if let Some(g) = gap {
        parts.push(format!("ends {g:.2} s before the next singer starts"));
    } else {
        parts.push("no next singer in this stretch".to_string());
    }
    if eval.masking >= 0.5 {
        parts.push("music is somewhat busy under the voice".to_string());
    }
    let mut s = parts.join(", ");
    if let Some(first) = s.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mashup::BarFeatures;

    #[test]
    fn candidate_starts_reaches_past_128_beats() {
        let beats: Vec<Beat> = (0..400)
            .map(|i| Beat {
                time: i as f64 * 0.5,
                place: (i % 4 + 1) as u8,
                certainty: 0.8,
                place_certainty: 0.7,
                stretch_certainty: 0.0,
            })
            .collect();
        let bt = BeatTrack::from_beats(&beats, 0.0, 200.0);
        let cands = candidate_starts(0.0, 195.0, &bt, &[0.0], None);
        assert!(
            cands.iter().any(|&(t, _)| t > 150.0),
            "expected candidates beyond 128 beats (64 s), got last={:?}",
            cands.last()
        );
    }

    #[test]
    fn bar_without_measurement_is_neither_rhythm_nor_its_neighbour() {
        let beats: Vec<Beat> = (0..8)
            .map(|i| Beat {
                time: i as f64 * 0.5,
                place: (i % 4 + 1) as u8,
                certainty: 0.8,
                place_certainty: 0.7,
                stretch_certainty: 0.0,
            })
            .collect();
        let bt = BeatTrack::from_beats(&beats, 0.0, 4.0);
        let drums = BarFeatures { measured: true, other_vband_db: -90.0, ..Default::default() };
        let options = MatchOptions::default();
        let eval = |second: Option<BarFeatures>| {
            let inst = MashupFeatures { bars: [Some(drums), second].into_iter().flatten().collect(), ..Default::default() };
            evaluate_slot(&inst, &bt, &[1.0 / 12.0; 12], -20.0, 0.0, 4.0, 0, false, &options)
        };
        assert!(!eval(Some(drums)).has_notes);
        for second in [None, Some(BarFeatures::default())] {
            let e = eval(second);
            assert!(e.has_notes && e.harmony_min < options.min_harmony_bar, "{second:?}: {:?}", e.per_bar);
            assert!(!e.per_bar[0].has_notes && e.per_bar[1].has_notes, "{second:?}: {:?}", e.per_bar);
        }
    }
}
