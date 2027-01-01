// SPDX-License-Identifier: MPL-2.0
// Origin: mixless (https://github.com/backrunner/mixless, commit 5896796a49b47b9653c969c724ac32d120c64621), crates/mixless-protocol/src/{analysis.rs,buildup.rs,fx/kind.rs,fx/capabilities.rs,mixplan.rs,stems.rs}
// Changes: Kept only the types and functions needed by the selected building blocks; removed serde derives, IDs, waveforms, cues, library records, unused strategy/FX variants, and six-stem fields; added drums_measured to TrackAnalysis so unmeasured adapter outputs stay unknown.

//! Minimal protocol types and build-evidence helper used by the MPL-2.0 DJ blocks.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SectionLabel {
    Silence,
    Intro,
    Verse,
    BuildUp,
    Drop,
    Break,
    Breakdown,
    Chorus,
    Bridge,
    Outro,
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TempoSegment {
    pub start_beat: f32,
    pub end_beat: f32,
    pub bpm: f32,
    pub confidence: f32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TempoMap {
    pub global_bpm: f32,
    pub meter_num: u8,
    pub meter_den: u8,
    pub segments: Vec<TempoSegment>,
    pub beats: Vec<f32>,
    pub downbeats: Vec<f32>,
    /// Beat-phase evidence per segment, independent of bar-one accent ambiguity.
    pub pulse_confidence: Vec<f32>,
}

impl TempoMap {
    #[inline]
    pub fn bpm_at_beat(&self, beat: f32) -> f32 {
        self.segments
            .iter()
            .find(|s| beat >= s.start_beat && beat < s.end_beat)
            .map(|s| s.bpm)
            .filter(|b| *b > 0.0)
            .unwrap_or(self.global_bpm)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub start_sec: f32,
    pub end_sec: f32,
    pub label: SectionLabel,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BarFeature {
    pub bar_index: u32,
    pub start_sec: f32,
    pub end_sec: f32,
    pub rms: f32,
    pub crest: f32,
    pub low_db: f32,
    pub mid_db: f32,
    pub high_db: f32,
    pub chroma: [f32; 12],
    pub chord: Option<String>,
    pub local_key: Option<String>,
    pub onset_density: f32,
    pub kick_salience: f32,
    pub hat_salience: f32,
    pub vocal_presence: f32,
    /// Optional model evidence for human voice. `vocal_presence` also includes
    /// sustained instruments and remains the conservative overlap risk.
    pub vocal_confidence: Option<f32>,
    /// Estimate for live organic instruments (guitar, live kit, piano).
    pub acoustic_live: f32,
    /// Estimate for beatless ambient, pad, or orchestral sustain.
    pub ambient_sustained: f32,
    pub energy_slope: f32,
    pub section: SectionLabel,
}

impl Default for BarFeature {
    fn default() -> Self {
        Self {
            bar_index: 0,
            start_sec: 0.0,
            end_sec: 0.0,
            rms: 0.0,
            crest: 0.0,
            low_db: -120.0,
            mid_db: -120.0,
            high_db: -120.0,
            chroma: [0.0; 12],
            chord: None,
            local_key: None,
            onset_density: 0.0,
            kick_salience: 0.0,
            hat_salience: 0.0,
            vocal_presence: 0.0,
            vocal_confidence: None,
            acoustic_live: 0.0,
            ambient_sustained: 0.0,
            energy_slope: 0.0,
            section: SectionLabel::Unknown,
        }
    }
}

/// Measured structural change or a phrase inferred relative to that change.
/// Confidence describes the boundary, not a claim that a section label is exact.
#[derive(Debug, Clone, PartialEq)]
pub struct PhraseBoundary {
    pub time_sec: f32,
    pub confidence: f32,
    /// Zero for a metrical subdivision; positive for measured timbral change.
    pub novelty: f32,
}

/// Fifty-millisecond spectral observations. These describe the mixture, not
/// separated instruments or a transcribed score. Missing voice evidence is unknown.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MusicalMoment {
    pub start_sec: f32,
    pub end_sec: f32,
    pub rms: f32,
    pub band_db: [f32; 3],
    pub chroma: [f32; 12],
    pub onset: f32,
    /// Strongest low-band attack within this observation (source seconds).
    pub attack_sec: f32,
    pub low_onset: f32,
    /// Persistence of pitched energy across adjacent observations.
    pub sustain: f32,
    /// Strongest spectral ridge in MIDI-note units; it can be a harmonic.
    pub pitch_midi: Option<f32>,
    pub vocal_confidence: Option<f32>,
}

/// Minimal separated-part frame needed by `regime`, `progression`, and `send_fx`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StemFrame {
    pub start_sec: f32,
    pub end_sec: f32,
    /// In vocals / drums / instruments order. No independent normalization.
    pub rms: [f32; 3],
    pub vocal_activity: f32,
    pub note_chroma: [f32; 12],
}

/// Optional separated-part observations. Missing means unknown, not silent.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StemAnalysis {
    pub frames: Vec<StemFrame>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrackAnalysis {
    pub duration_sec: f32,
    pub tempo: TempoMap,
    pub sections: Vec<Section>,
    pub phrase_boundaries: Vec<PhraseBoundary>,
    pub bars: Vec<BarFeature>,
    pub moments: Vec<MusicalMoment>,
    pub stems: Option<StemAnalysis>,
    /// True when bar-level drum and onset features (`kick_salience`,
    /// `hat_salience`, `onset_density`, `acoustic_live`, `ambient_sustained`)
    /// were measured rather than left at default zero.
    pub drums_measured: bool,
}

/// Shared measured build evidence for classification and transition eligibility.
/// A bass retreat followed by a loud section alone is a break, not a buildup.
pub fn has_buildup(bars: &[BarFeature], start: f32, end: f32) -> bool {
    let first = bars.partition_point(|b| b.end_sec <= start + 0.01);
    let last = bars.partition_point(|b| b.start_sec < end - 0.01);
    let Some(part) = bars.get(first..last) else {
        return false;
    };
    // A final breath belongs to the build's resolution. Only trim at most
    // two trailing silent bars; an internal or extended silence is not a roll.
    let sounding = part
        .iter()
        .rposition(|b| b.rms > 0.001)
        .map_or(0, |i| i + 1);
    if part.len() - sounding > 2 {
        return false;
    }
    let part = &part[..sounding];
    if part.len() < 3 || part.iter().any(|b| b.rms <= 0.001) {
        return false;
    }
    let width = (part.len() / 4).clamp(2, 4).min(part.len() / 2);
    let mean = |slice: &[BarFeature], f: fn(&BarFeature) -> f32| {
        slice.iter().map(f).sum::<f32>() / slice.len().max(1) as f32
    };
    let head = &part[..width];
    // A one-bar breath/fill immediately before the drop can lower the final
    // average; require a sustained rise in the latter half, not a final spike.
    let tail_start = (part.len() / 2).min(part.len() - width - 1);
    let Some(tail) = part[tail_start..part.len() - 1]
        .windows(width)
        .max_by(|a, b| mean(a, |b| b.rms).total_cmp(&mean(b, |b| b.rms)))
    else {
        return false;
    };
    let level = |b: &BarFeature| b.rms;
    let attacks = |b: &BarFeature| b.onset_density;
    let bright = |b: &BarFeature| b.high_db - b.low_db;
    let consistent = |f: fn(&BarFeature) -> f32| {
        part.windows(2)
            .filter(|w| f(&w[1]) >= f(&w[0]) * 0.95)
            .count()
            * 3
            >= (part.len() - 1) * 2
    };
    let rises = part
        .windows(2)
        .filter(|w| w[1].rms > w[0].rms * 1.05)
        .count();
    let swell = mean(tail, level) > mean(head, level) * 1.3
        && consistent(level)
        && rises >= 2
        && tail.iter().all(|b| b.rms > mean(head, level) * 1.15);
    let roll = mean(tail, attacks) > mean(head, attacks).max(0.1) * 1.5
        && consistent(attacks)
        && (mean(tail, bright) > mean(head, bright) + 2.
            || mean(tail, level) > mean(head, level) * 1.1);
    // A sustained roll may start abruptly after a breakdown and hold its
    // intensity. Compare with the preceding bars, not with the next drop.
    let previous = &bars[first.saturating_sub(3)..first];
    let sustained_roll = previous.len() >= 2
        && part.len() <= 16
        && mean(head, attacks) > mean(previous, attacks).max(0.1) * 1.5
        && (mean(head, level) > mean(previous, level).max(0.001) * 1.25
            || (mean(head, bright) > mean(previous, bright) + 2.
                && mean(tail, bright) > mean(head, bright) + 1.5))
        && mean(tail, attacks) >= mean(head, attacks) * 0.85
        && mean(tail, level) >= mean(head, level) * 0.85;
    // Limited electronic builds can lose bass without rising in RMS or
    // attack count. Require sustained treble growth as well as bass retreat;
    // one returning kick after a quiet pause cannot establish this ramp.
    let Some(bright_tail) = part[tail_start..part.len() - 1]
        .windows(width)
        .max_by(|a, b| mean(a, |b| b.high_db).total_cmp(&mean(b, |b| b.high_db)))
    else {
        return false;
    };
    let spectral_riser = mean(bright_tail, bright) > mean(head, bright) + 6.
        && mean(bright_tail, |b| b.high_db) > mean(head, |b| b.high_db) + 3.
        && mean(bright_tail, attacks) >= mean(head, attacks).max(1.) * 0.8
        && part
            .windows(2)
            .filter(|w| bright(&w[1]) >= bright(&w[0]) - 1.)
            .count()
            * 3
            >= (part.len() - 1) * 2;
    swell || roll || sustained_roll || spectral_riser
}

/// Crossfader response curves used by `dsp::xfader_gains`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XfCurve {
    Linear,
    EqualPower,
    Cut,
    Scratch,
}

/// Transition kind subset referenced by `naturalness`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StrategyId {
    DryCut,
    PhraseBlend,
    BassSwap,
    DropCut,
    EchoOut,
    FilterSweep,
    FallbackSwapFilter,
    BreakToIntro,
    EnergyHold,
}

/// Tail-effect kinds referenced by `send_fx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FxKind {
    Echo,
    Reverb,
    PingPong,
    DubEcho,
    Delay,
    EchoOut,
    SpaceEcho,
    LowCutEcho,
    Space,
    TapeEcho,
    PatternDelay,
    ReverseDelay,
    FreezeVerb,
    PitchDelay,
}

impl FxKind {
    pub fn is_delay(self) -> bool {
        matches!(
            self,
            Self::Echo
                | Self::PingPong
                | Self::DubEcho
                | Self::Delay
                | Self::EchoOut
                | Self::SpaceEcho
                | Self::LowCutEcho
                | Self::TapeEcho
                | Self::PatternDelay
                | Self::ReverseDelay
                | Self::PitchDelay
        )
    }
}

/// Coordinates are outgoing master bars; filter lanes interpolate in log Hz.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Polyline {
    pub nodes: Vec<(f32, f32)>,
}

impl Polyline {
    pub fn constant(value: f32) -> Self {
        Self {
            nodes: vec![(0.0, value)],
        }
    }

    #[inline]
    pub fn sample(&self, bar: f32) -> f32 {
        self.interpolate(bar, false)
    }

    pub fn sample_log(&self, bar: f32) -> f32 {
        self.interpolate(bar, true)
    }

    #[inline]
    fn interpolate(&self, bar: f32, logarithmic: bool) -> f32 {
        let Some(&(first, value)) = self.nodes.first() else {
            return 0.0;
        };
        if self.nodes.len() == 1 || bar <= first {
            return value;
        }
        let next = self.nodes.partition_point(|(u, _)| *u <= bar);
        if next > 0 && next < self.nodes.len() {
            let (a, x) = self.nodes[next - 1];
            let (b, y) = self.nodes[next];
            let span = b - a;
            let t = if span.abs() > 0.0 {
                ((bar - a) / span).clamp(0.0, 1.0)
            } else {
                0.0
            };
            return if logarithmic {
                (x.max(1.0).ln() + t * (y.max(1.0).ln() - x.max(1.0).ln())).exp()
            } else {
                x + t * (y - x)
            };
        }
        self.nodes.last().map_or(value, |p| p.1)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct FilterLane {
    pub lp_hz: Polyline,
    pub hp_hz: Polyline,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PerformanceOffset {
    pub rate: f32,
    pub pitch_semitones: f32,
}

impl Default for PerformanceOffset {
    fn default() -> Self {
        Self {
            rate: 1.0,
            pitch_semitones: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AutomationLanes {
    pub xfader: Polyline,
    pub gain_a: Polyline,
    pub gain_b: Polyline,
    pub filter_a: FilterLane,
    pub filter_b: FilterLane,
    pub fx_send_a: Polyline,
    pub fx_send_b: Polyline,
    pub rate_a: Polyline,
    pub rate_b: Polyline,
    pub has_loop_a: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MixPlanSummary {
    pub strategy: StrategyId,
    pub score: f32,
    pub length_bars: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MixStage {
    pub start_bar: f32,
    pub end_bar: f32,
    pub label: String,
}

/// A tail effect for the transition's FX send lanes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SendFx {
    pub kind: FxKind,
    pub beats: f32,
    pub feedback: f32,
    pub decay_seconds: f32,
    /// Seconds the tail keeps ringing after the plan ends.
    pub tail_seconds: f32,
}

impl SendFx {
    pub fn valid(&self) -> bool {
        let tail = (self.kind.is_delay()
            && !matches!(self.kind, FxKind::EchoOut | FxKind::ReverseDelay))
            || matches!(
                self.kind,
                FxKind::Reverb | FxKind::Space | FxKind::FreezeVerb
            );
        tail && (0.0625..=4.0).contains(&self.beats)
            && (0.0..=0.88).contains(&self.feedback)
            && (0.1..=20.0).contains(&self.decay_seconds)
            && (0.0..=30.0).contains(&self.tail_seconds)
    }
}

/// Minimal transition description consumed by `naturalness` and `send_fx`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MixPlan {
    pub summary: Option<MixPlanSummary>,
    pub stages: Vec<MixStage>,
    pub outgoing_offset: PerformanceOffset,
    pub incoming_offset_end: PerformanceOffset,
    pub t_in_a: f32,
    pub t_out_a: f32,
    pub t_in_b: f32,
    pub t_end_b: f32,
    pub clock: Polyline,
    pub outgoing_source: Polyline,
    pub incoming_source: Polyline,
    pub incoming_start_bar: f32,
    pub lanes: AutomationLanes,
    pub send_fx: Option<SendFx>,
}
