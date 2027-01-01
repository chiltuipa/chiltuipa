//! The notes of two songs that sound at once, and how much they rub.
use crate::heard::Heard;
use crate::share::{self, Shares, Song};

/// The seconds that are compared at once.
const WINDOW: f64 = 2.0;
/// The notes that are looked at: the frequencies of [`Heard::deep`] from 130 Hz to 2 kHz.
const BINS: (usize, usize) = (27, 410);
const BIN_HZ: f64 = 4.882_812_5;

/// How strong each of the 12 notes is in one row. Only what stands out is a note; the noise of drums does not.
fn notes(row: &[f32], out: &mut [f64; 12]) {
    let mut near = [0.0f32; 25];
    for k in BINS.0..BINS.1 {
        let p = row[k];
        if p <= row[k - 1] || p < row[k + 1] || p < 1e-3 { continue; }
        near.copy_from_slice(&row[k - 12..k + 13]);
        near.sort_unstable_by(f32::total_cmp);
        if p < 8.0 * near[12] { continue; }
        // Between two frequencies, by the curve through the neighbours.
        let (a, b, c) = (row[k - 1].max(1e-9).ln(), p.ln(), row[k + 1].max(1e-9).ln());
        let bend = (0.5 * (a - c) / (a - 2.0 * b + c).min(-1e-6)).clamp(-0.5, 0.5);
        let hz = (k as f64 + f64::from(bend)) * BIN_HZ;
        let note = (12.0 * (hz / 261.63).log2()).round().rem_euclid(12.0) as usize % 12;
        out[note] += f64::from(p).sqrt();
    }
}

/// The part of the sound of a row that is notes and not noise.
fn tonal(row: &[f32]) -> f64 {
    let whole: f64 = row[BINS.0..BINS.1].iter().map(|p| f64::from(*p)).sum();
    let mut held = 0.0;
    for k in BINS.0..BINS.1 {
        let near = &row[k - 12..k + 13];
        if row[k] > row[k - 1] && row[k] >= row[k + 1] && f64::from(row[k]) > 6.0 * near.iter().map(|p| f64::from(*p)).sum::<f64>() / 25.0 {
            held += row[k - 2..k + 3].iter().map(|p| f64::from(*p)).sum::<f64>();
        }
    }
    if whole > 1e-3 { held / whole } else { 0.0 }
}

/// Whether instruments hold notes on the record between two times.
pub fn held(song: &Heard, from: f64, to: f64) -> bool {
    let step = song.deep.step();
    let rows: Vec<f64> = (0..((to - from) / step) as usize).filter_map(|i| song.deep.at(from + i as f64 * step)).map(tonal).collect();
    !rows.is_empty() && rows.iter().sum::<f64>() / rows.len() as f64 >= 0.3
}

/// How much of the notes of both songs lies a half tone beside a note of the other one, where it is worst, and when.
/// 0 is not at all; two equal chords a half tone apart are at 0.33. It counts less when one song is much quieter.
pub fn rub(songs: &[Song; 2], shares: &[Shares]) -> Option<(f64, f64)> {
    let steps = (WINDOW / share::STEP).round() as usize;
    let mut worst: Option<(f64, f64)> = None;
    for begin in (0..(shares.len() + 1).saturating_sub(steps)).step_by(5) {
        let window = &shares[begin..begin + steps];
        if window.iter().filter(|s| s.heard(0) && s.heard(1)).count() * 10 < steps * 8 { continue; }
        let part = |song: usize| window.iter().map(|s| s.of(song)).sum::<f64>() / steps as f64;
        let balance = (4.0 * part(0) * part(1)).min(1.0);
        let from = begin as f64 * share::STEP;
        let strengths = [0, 1].map(|song: usize| {
            let mut sum = [0.0; 12];
            for i in 0..(WINDOW / 0.05) as usize {
                let at = songs[song].track.at(from + i as f64 * 0.05);
                if let Some(row) = songs[song].heard.deep.at(at) { notes(row, &mut sum); }
            }
            let whole: f64 = sum.iter().sum();
            (whole > 0.0).then(|| sum.map(|s| s / whole))
        });
        let [Some(old), Some(new)] = strengths else { continue };
        let beside: f64 = (0..12).map(|n| old[n] * (new[(n + 1) % 12] + new[(n + 11) % 12])).sum();
        let rub = beside * balance;
        if worst.is_none_or(|w| rub > w.0) { worst = Some((rub, from)); }
    }
    worst
}
