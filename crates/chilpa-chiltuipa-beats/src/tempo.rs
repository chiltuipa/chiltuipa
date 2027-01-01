//! The tempo along the piece: how well the hits repeat after each length of a beat, in windows of 8 s, and the
//! smoothest way through them. A drummer who speeds up is followed.
use crate::maths::{mean, peak};
use crate::spectrum::FRAMES;

/// The lengths of a beat that are tried: from 0.27 s (222 a minute) in steps of 1.5 % to 1.19 s (50 a minute).
const LENGTHS: usize = 100;
const SHORTEST: f64 = 0.27;
const STEP: f64 = 0.015;
/// Seconds of a window; there is one every second.
const WINDOW: f64 = 8.0;
/// The least that is looked at for a tempo, in frames.
const LEAST: usize = 200;
/// What a rival tempo would be: the half, the double, and the 3 to 4 and 2 to 3 mistakes.
const RIVALS: [f64; 6] = [0.5, 2.0, 0.75, 4.0 / 3.0, 2.0 / 3.0, 1.5];

fn seconds(length: usize) -> f64 { SHORTEST * (length as f64 * STEP).exp() }

/// Of two lengths that repeat equally well, the one nearer to 120 beats a minute is what people tap.
fn liking(length: usize) -> f64 { (-0.5 * (seconds(length) / 0.5).log2().powi(2)).exp() }

struct Window {
    /// How well the hits repeat at each length, from 0 to 1.
    repeats: Vec<f64>,
    chosen: usize,
}

impl Window {
    fn liked(&self, length: usize) -> f64 { self.repeats[length] * liking(length) }
}

pub struct Tempo(Vec<Window>);

pub fn follow(hits: &[f64]) -> Tempo {
    let count = (hits.len() as f64 / FRAMES - WINDOW).ceil().max(0.0) as usize + 1;
    let mut windows: Vec<Window> = (0..count).map(|w| {
        let from = (w * FRAMES as usize).min(hits.len());
        let to = (from + (WINDOW * FRAMES) as usize).min(hits.len());
        let echo = echo(&hits[from..to]);
        Window { repeats: (0..LENGTHS).map(|l| repeats(&echo, seconds(l) * FRAMES)).collect(), chosen: 0 }
    }).collect();

    // The best way through the windows: a change of tempo costs, more so the larger it is.
    let mut score: Vec<f64> = (0..LENGTHS).map(|l| windows[0].liked(l)).collect();
    let mut came_from: Vec<Vec<usize>> = Vec::new();
    for window in &windows[1..] {
        let best: Vec<(usize, f64)> = (0..LENGTHS)
            .filter_map(|to| peak(score.iter().enumerate().map(|(from, s)| s - (0.02 * from.abs_diff(to) as f64).min(1.0))))
            .collect();
        score = best.iter().enumerate().map(|(l, (_, s))| s + window.liked(l)).collect();
        came_from.push(best.iter().map(|(from, _)| *from).collect());
    }
    let mut chosen = peak(score).map_or(0, |(l, _)| l);
    for w in (0..windows.len()).rev() {
        windows[w].chosen = chosen;
        if w > 0 { chosen = came_from[w - 1][chosen]; }
    }
    Tempo(windows)
}

/// How like itself a stretch is when it is moved by 0, 1, 2 ... frames; 1 is the same.
fn echo(hits: &[f64]) -> Vec<f64> {
    let most = (seconds(LENGTHS - 1) * 4.0 * FRAMES) as usize + 2;
    let mut echo = vec![0.0; most + 1];
    let usual = mean(hits);
    let v: Vec<f64> = hits.iter().map(|h| h - usual).collect();
    let whole: f64 = v.iter().map(|x| x * x).sum();
    if whole <= 1e-9 || v.len() < LEAST { return echo; }
    for (lag, e) in echo.iter_mut().enumerate().take(v.len() - 50) {
        let sum: f64 = v.iter().zip(&v[lag..]).map(|(a, b)| a * b).sum();
        *e = sum / whole * v.len() as f64 / (v.len() - lag) as f64;
    }
    echo
}

/// The mean of the echo after one, two, three and four beats, as far as the window holds enough of them.
fn repeats(echo: &[f64], beat: f64) -> f64 {
    let at = |x: f64| {
        let (i, part) = (x as usize, x.fract());
        if i + 1 < echo.len() { echo[i] * (1.0 - part) + echo[i + 1] * part } else { 0.0 }
    };
    let far: Vec<f64> = (1..=4)
        .map(|beats| beats as f64 * beat)
        .take_while(|x| *x <= WINDOW * FRAMES * 0.6)
        .map(|x| at(x - 1.0).max(at(x)).max(at(x + 1.0)))
        .collect();
    mean(&far).max(0.0)
}

impl Tempo {
    /// The length of a beat around a frame, in frames.
    pub fn beat_at(&self, frame: usize) -> f64 {
        let at = (frame as f64 / FRAMES - WINDOW / 2.0).clamp(0.0, (self.0.len() - 1) as f64);
        let (window, part) = (at as usize, at.fract());
        let next = (window + 1).min(self.0.len() - 1);
        seconds(self.0[window].chosen).powf(1.0 - part) * seconds(self.0[next].chosen).powf(part) * FRAMES
    }

    /// How well the hits around a frame repeat at the chosen tempo (0 to 1), and how near the best rival comes to
    /// it (1 is as good).
    pub fn sure_at(&self, frame: usize) -> (f64, f64) {
        let at = (frame as f64 / FRAMES - WINDOW / 2.0).round().clamp(0.0, (self.0.len() - 1) as f64);
        let window = &self.0[at as usize];
        let own = window.liked(window.chosen);
        if own <= 0.0 { return (0.0, 1.0); }
        let rival = RIVALS.iter()
            .map(|times| (window.chosen as f64 + times.ln() / STEP).round())
            .filter(|l| (0.0..LENGTHS as f64).contains(l))
            .flat_map(|l| (l as usize).saturating_sub(2)..(l as usize + 3).min(LENGTHS))
            .map(|l| window.liked(l))
            .fold(0.0, f64::max);
        (window.repeats[window.chosen], rival / own)
    }
}
