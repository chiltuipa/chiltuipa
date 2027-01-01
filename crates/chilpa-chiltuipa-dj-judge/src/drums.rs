//! The hits of drums on a record, and how far those of two songs are apart.
use crate::heard::{Heard, BANDS, RISE_STEP};
use crate::take::RATE;

/// The bands of the bass drum, up to 180 Hz, and the first band of snare, clap and hats, from 3.4 kHz. What rises
/// only between them is a voice or an instrument.
const LOW: usize = 4;
const HIGH: usize = 13;
/// How many decibels a hit rises at least in 10 ms.
const RISE_LEAST: f64 = 6.0;
/// The seconds that are compared at once.
const WINDOW: f64 = 6.0;
/// Fewer hits than this in a window are no beat.
const HITS_LEAST: usize = 6;

/// The seconds of the hits.
pub fn hits(song: &Heard) -> Vec<f64> {
    let strength = |i: usize| song.rises.rows.row(i).map_or(0.0, |row| {
        let mean = |bands: &[f32]| bands.iter().map(|r| f64::from(r.clamp(0.0, 20.0))).sum::<f64>() / bands.len() as f64;
        mean(&row[..LOW]).max(mean(&row[HIGH..BANDS]))
    });
    let strengths: Vec<f64> = (0..song.rises.rows.len()).map(strength).collect();
    let peaks: Vec<(usize, f64)> = strengths.iter().copied().enumerate().filter(|(i, s)| {
        let near = &strengths[i.saturating_sub(8)..(i + 9).min(strengths.len())];
        *s >= RISE_LEAST && near.iter().all(|n| n <= s)
    }).collect();
    let mut sorted: Vec<f64> = peaks.iter().map(|p| p.1).collect();
    sorted.sort_by(f64::total_cmp);
    let usual = sorted.get(sorted.len() * 9 / 10).copied().unwrap_or(0.0);
    let mut hits: Vec<f64> = peaks.iter().filter(|p| p.1 >= 0.4 * usual).map(|p| exact(&song.mono, p.0 as f64 * RISE_STEP - 0.005)).collect();
    hits.dedup_by(|a, b| *a - *b < 0.02);
    hits
}

/// The millisecond near a time at which the sound jumps up most. The steps between the samples are looked at and not
/// the samples: a bass note below the drum swings slowly and would move the place about.
fn exact(mono: &[f32], time: f64) -> f64 {
    let ms = (RATE / 1000.0) as i64;
    let begin = (time * RATE) as i64 - 25 * ms;
    let energy = |m: i64| {
        let from = (begin + m * ms).clamp(0, mono.len() as i64) as usize;
        let to = (begin + (m + 1) * ms).clamp(0, mono.len() as i64) as usize;
        mono[from..to].windows(2).map(|w| f64::from(w[1] - w[0]).powi(2)).sum::<f64>()
    };
    let energies: Vec<f64> = (0..50).map(energy).collect();
    let sum = |from: usize, to: usize| energies[from..to].iter().sum::<f64>();
    let floor = 0.02 * (5..45).map(|m| sum(m, m + 5)).fold(0.0, f64::max) + 1e-9;
    let jump = |m: usize| (sum(m, m + 5) + floor) / (sum(m - 5, m) + floor);
    let best = (6..45).max_by(|a, b| jump(*a).total_cmp(&jump(*b))).unwrap_or(25);
    (begin + best as i64 * ms) as f64 / RATE
}

/// The greatest distance between the hits of two songs in any 6 s between `from` and `to`, in milliseconds, and
/// when. In each window the song with fewer hits is asked, and one hit in four may stand alone, as a song may have
/// hits where the other has none.
pub fn apart(old: &[f64], new: &[f64], (from, to): (f64, f64)) -> Option<(f64, f64)> {
    let count = ((to - from - WINDOW) / 0.5).max(0.0) as usize + 1;
    let windows = (0..count).filter_map(|n| {
        let begin = from + n as f64 * 0.5;
        let end = (begin + WINDOW).min(to);
        let within = |hits: &[f64]| hits.iter().copied().filter(|h| (begin..end).contains(h)).collect::<Vec<f64>>();
        let (a, b) = (within(old), within(new));
        if a.len() < HITS_LEAST || b.len() < HITS_LEAST { return None; }
        Some((far(&a, new).min(far(&b, old)), begin))
    });
    windows.max_by(|a, b| a.0.total_cmp(&b.0)).map(|(far, at)| (far * 1000.0, at))
}

/// Three of four hits are nearer to one of the others than this.
fn far(hits: &[f64], others: &[f64]) -> f64 {
    let mut far: Vec<f64> = hits.iter().map(|h| others.iter().map(|o| (o - h).abs()).fold(f64::MAX, f64::min)).collect();
    far.sort_by(f64::total_cmp);
    far[(far.len() * 3 / 4).min(far.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_beat_that_runs_away_is_found_behind_a_good_start() {
        let old: Vec<f64> = (0..40).map(|i| f64::from(i) * 0.5).collect();
        let same: Vec<f64> = old.iter().map(|t| t + 0.012).collect();
        assert!((apart(&old, &same, (0.0, 20.0)).unwrap().0 - 12.0).abs() < 1e-6);
        // Together for 10 s, then 1 % faster.
        let away: Vec<f64> = old.iter().map(|t| t + (t - 10.0).max(0.0) * 0.01).collect();
        let (ms, at) = apart(&old, &away, (0.0, 20.0)).unwrap();
        assert!(ms > 60.0 && at >= 12.0, "{ms} ms at {at} s");
        // A song with twice as many hits is not apart.
        let double: Vec<f64> = (0..80).map(|i| f64::from(i) * 0.25).collect();
        assert!(apart(&old, &double, (0.0, 20.0)).unwrap().0 < 1e-6);
        assert_eq!(apart(&old, &[], (0.0, 20.0)), None);
    }
}
