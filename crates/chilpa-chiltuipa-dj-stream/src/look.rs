//! Streaming analysis of one song into `chilpa_chiltuipa_dj::SongNotes`.
//!
//! Loudness, the four marks and the ending kind come from a single bounded-memory streaming
//! pass over the source. Beats, bars, phrases and notes (via `chilpa-chiltuipa-beats`) and
//! voices (via `chilpa-chiltuipa-voices`) are optional and run on bounded windows so memory
//! never grows with song length.
use crate::error::{Error, Result};
use crate::loudness::{marks_and_ending, Meter};
use crate::source::{downmix_mono_f32, AudioSource, FileSource, ReadState};
use chilpa_chiltuipa_beats::{look as look_beats, Model as BeatsModel, STRETCH};
use chilpa_chiltuipa_dj::{Beat, Chroma, Mark, SongNotes, Stretch, Voice};
use chilpa_chiltuipa_voices::{Model as VoicesModel, Sound as VoiceSound};
use std::path::Path;

/// Frames read per streaming chunk (about 0.1 s at 44.1–48 kHz).
const READ_FRAMES: usize = 4096;
/// Length of the head/tail analysis window in seconds for optional beats/voices lookup.
const WINDOW_SECONDS: f64 = 45.0;
/// Maximum wall-clock wait when a source repeatedly reports `Waiting`.
const LOOK_STALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// Options controlling which analyzers run in [`look_source`] and [`look_file`].
#[derive(Default)]
pub struct LookOptions<'a> {
    /// Run `chilpa-chiltuipa-beats` (without model unless `beats_model` is provided).
    pub beats: bool,
    /// Optional Beat This! `small0` model already verified via `BeatsModel::read`.
    pub beats_model: Option<&'a BeatsModel>,
    /// Optional PretrainedSED `frame_mn10` model already verified via `VoicesModel::read`.
    pub voices_model: Option<&'a VoicesModel>,
}

/// Analyzes a local audio file into `SongNotes`.
pub fn look_file(path: &Path, opts: &LookOptions<'_>) -> Result<SongNotes> {
    let mut source = FileSource::open(path)?;
    look_source(&mut source, opts)
}

/// Analyzes any [`AudioSource`] in a single streaming pass with bounded memory.
///
/// Only the first and last 45 s mono buffers are retained, and only when
/// beat or voice analysis is enabled; loudness-only mode keeps no audio samples at all.
pub fn look_source(source: &mut dyn AudioSource, opts: &LookOptions<'_>) -> Result<SongNotes> {
    let fmt = source.format();
    let rate = fmt.rate;
    let ch = fmt.channels;
    let need_windows = opts.beats || opts.beats_model.is_some() || opts.voices_model.is_some();
    let win_max = (f64::from(rate) * WINDOW_SECONDS).round() as usize;

    let mut meter = Meter::new(rate, ch);
    let mut buf = vec![0.0_f64; READ_FRAMES * ch];
    let mut head_mono: Vec<f32> = if need_windows { Vec::with_capacity(win_max.min(rate as usize * 10)) } else { Vec::new() };
    let mut tail_mono: std::collections::VecDeque<f32> = std::collections::VecDeque::new();
    let mut total_frames = 0u64;
    let mut wait_start: Option<std::time::Instant> = None;

    loop {
        match source.read_frames(&mut buf) {
            ReadState::Frames(0) => break,
            ReadState::Frames(n) => {
                wait_start = None;
                let slice = &buf[..n * ch];
                meter.push_interleaved(slice);
                if need_windows {
                    let mono = downmix_mono_f32(slice, ch);
                    if head_mono.len() < win_max {
                        let room = win_max - head_mono.len();
                        let take = room.min(mono.len());
                        head_mono.extend_from_slice(&mono[..take]);
                    }
                    tail_mono.extend(mono);
                    if tail_mono.len() > win_max {
                        let excess = tail_mono.len() - win_max;
                        tail_mono.drain(0..excess);
                    }
                }
                total_frames += n as u64;
            }
            ReadState::Waiting => {
                let start = *wait_start.get_or_insert_with(std::time::Instant::now);
                if start.elapsed() >= LOOK_STALL_TIMEOUT {
                    return Err(Error::Decode("source timed out waiting for audio".to_string()));
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            ReadState::Ended => break,
            ReadState::Failed(msg) => return Err(Error::Decode(msg)),
        }
    }

    let res = meter.finish();
    let duration = total_frames as f64 / f64::from(rate);
    let (marks, ending) = marks_and_ending(&res.level, duration, res.integrated_lufs);

    let mut notes = SongNotes {
        duration: Some(duration),
        rate: Some(rate),
        loudness: Some(res.integrated_lufs),
        level: Some(res.level),
        marks,
        ending: Some(ending),
        ..SongNotes::default()
    };

    if opts.beats || opts.beats_model.is_some() {
        let mut beats = Vec::new();
        let mut stretches = Vec::new();
        let mut phrases = Vec::new();
        let mut chroma = Vec::new();
        let tail_start = duration - (tail_mono.len() as f64 / f64::from(rate));
        let head_end = head_mono.len() as f64 / f64::from(rate);

        // Analyze head window.
        let head_found = match opts.beats_model {
            Some(m) => m.look(&head_mono, rate, 0.0),
            None => look_beats(&head_mono, rate, 0.0),
        }
        .map_err(|e| Error::Beats(e.to_string()))?;
        append_stretches(&head_found, 0.0, head_end.min(duration), &mut stretches);
        append_beats_found(&head_found, 0.0, head_end.min(duration), duration, &mut beats, &mut phrases, &mut chroma);

        // Analyze tail window only when it covers beyond the head window.
        if tail_start > head_end - 1.0 && tail_mono.len() > rate as usize * 2 {
            let tail_vec: Vec<f32> = tail_mono.iter().copied().collect();
            let tail_found = match opts.beats_model {
                Some(m) => m.look(&tail_vec, rate, tail_start.max(0.0)),
                None => look_beats(&tail_vec, rate, tail_start.max(0.0)),
            }
            .map_err(|e| Error::Beats(e.to_string()))?;
            let min_time = beats.last().map(|b: &Beat| b.time + 0.15).unwrap_or(head_end);
            append_stretches(&tail_found, min_time, duration, &mut stretches);
            append_beats_found(&tail_found, min_time, duration, duration, &mut beats, &mut phrases, &mut chroma);
        }

        notes.beats = Some(beats);
        notes.stretches = Some(stretches);
        notes.phrases = Some(phrases);
        if !chroma.is_empty() {
            notes.notes = Some(chroma);
        }
    }

    if let Some(model) = opts.voices_model {
        let mut voices = Vec::new();
        let head_end = head_mono.len() as f64 / f64::from(rate);
        let tail_start = (duration - tail_mono.len() as f64 / f64::from(rate)).max(0.0);

        let head_curve = model
            .listen(VoiceSound { samples: &head_mono, channels: 1, rate })
            .map_err(|e| Error::Voices(e.to_string()))?;
        for v in head_curve.look().voices {
            if v.to > v.from && v.from >= 0.0 {
                voices.push(Voice { from: v.from.min(duration), to: v.to.min(duration), certainty: v.certainty.clamp(0.0, 1.0) });
            }
        }
        if tail_start > head_end - 1.0 && tail_mono.len() > rate as usize {
            let tail_vec: Vec<f32> = tail_mono.iter().copied().collect();
            let tail_curve = model
                .listen(VoiceSound { samples: &tail_vec, channels: 1, rate })
                .map_err(|e| Error::Voices(e.to_string()))?;
            let min_from = voices.last().map(|v| v.from).unwrap_or(0.0);
            for v in tail_curve.look().voices {
                let from = (tail_start + v.from).clamp(0.0, duration);
                let to = (tail_start + v.to).clamp(0.0, duration);
                if to > from && from >= min_from && from >= head_end {
                    voices.push(Voice { from, to, certainty: v.certainty.clamp(0.0, 1.0) });
                }
            }
        }
        notes.voices = Some(voices);
    }

    notes.check().map_err(|e| Error::Format(e.to_string()))?;
    Ok(notes)
}

/// The least certainty of a place in the bar that goes into the notes. Whoever reads them takes the place for true.
const PLACE_SURE: f64 = 0.4;

/// The stretches whose beats are all kept by [`append_beats_found`]. The ones that claim nothing are left out.
fn append_stretches(found: &chilpa_chiltuipa_beats::Found, min_time: f64, max_time: f64, stretches: &mut Vec<Stretch>) {
    stretches.extend(found.beats.windows(STRETCH).filter_map(|beats| {
        let (first, last) = (beats.first()?, beats.last()?);
        let kept = first.stretch_certainty > 0.0 && first.time >= min_time && last.time <= max_time;
        kept.then(|| Stretch { from: first.time, to: last.time, certainty: first.stretch_certainty.clamp(0.0, 1.0) })
    }));
}

fn append_beats_found(
    found: &chilpa_chiltuipa_beats::Found,
    min_time: f64,
    max_time: f64,
    duration: f64,
    beats: &mut Vec<Beat>,
    phrases: &mut Vec<Mark>,
    chroma: &mut Vec<Chroma>,
) {
    let mut prev_beat = beats.last().map(|b| b.time);
    for b in &found.beats {
        if b.time < min_time || b.time > max_time || b.time > duration {
            continue;
        }
        if prev_beat.is_some_and(|p| b.time <= p) {
            continue;
        }
        // The notes have one certainty for a beat, so a place that is hardly more than a guess is left out of them.
        let place = if b.place_certainty >= PLACE_SURE { b.place } else { 0 };
        beats.push(Beat { time: b.time, place, certainty: b.certainty.clamp(0.0, 1.0) });
        prev_beat = Some(b.time);
    }
    let mut prev_phrase = phrases.last().map(|p| p.time);
    for p in &found.phrases {
        if p.time < min_time || p.time > max_time || p.time > duration {
            continue;
        }
        if prev_phrase.is_some_and(|prev| p.time <= prev) {
            continue;
        }
        phrases.push(Mark { time: p.time, certainty: p.certainty.clamp(0.0, 1.0) });
        prev_phrase = Some(p.time);
    }
    let mut prev_end = chroma.last().map(|c| c.to).unwrap_or(0.0);
    for n in &found.notes {
        let from = n.from.max(prev_end).min(duration);
        let to = n.to.min(duration);
        if to <= from || from < min_time {
            continue;
        }
        let mut strength = n.strength;
        for s in &mut strength {
            *s = if s.is_finite() { s.clamp(0.0, 1.0) } else { 0.0 };
        }
        chroma.push(Chroma { from, to, strength, certainty: 0.7 });
        prev_end = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_in_the_bar_that_is_a_guess_does_not_go_into_the_notes() {
        let beat = |time: f64, place: u8, place_certainty: f64| chilpa_chiltuipa_beats::Beat { time, place, certainty: 0.8, place_certainty, stretch_certainty: 0.0 };
        let found = chilpa_chiltuipa_beats::Found { beats: vec![beat(1.0, 1, 0.39), beat(1.5, 2, 0.4), beat(2.0, 0, 0.0)], ..Default::default() };
        let mut beats = Vec::new();
        append_beats_found(&found, 0.0, 10.0, 10.0, &mut beats, &mut Vec::new(), &mut Vec::new());
        // The beat itself stays, as sure as it is.
        assert_eq!(beats.iter().map(|b| (b.time, b.place, b.certainty)).collect::<Vec<_>>(), [(1.0, 0, 0.8), (1.5, 2, 0.8), (2.0, 0, 0.8)]);
    }
}
