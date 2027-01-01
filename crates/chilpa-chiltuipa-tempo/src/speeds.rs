//! How fast a song is played at each moment.
use crate::{Error, Result, SPEED_LEAST, SPEED_MOST};

/// A speed at a time of what is heard, in seconds from the beginning of the change. 1 is as recorded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub at: f64,
    pub value: f64,
}

/// How long the speed takes to go over from one beat to the next, in seconds. Half of it lies before the beat and half
/// behind it, so what the one half is late the other makes good.
const TURN: f64 = 0.004;

/// Straight lines from point to point: the speed of the first point until there, that of the last one after it.
#[derive(Debug, Clone, PartialEq)]
pub struct Speeds {
    points: Vec<Point>,
    /// The second of the song that is heard at each point, counted from where the change begins.
    song: Vec<f64>,
}

impl Speeds {
    /// The points of a mix sheet. No point: as recorded.
    pub fn new(points: &[Point]) -> Result<Speeds> {
        let mut song = Vec::with_capacity(points.len());
        let mut last: Option<Point> = None;
        let mut passed = 0.0;
        for (n, p) in points.iter().enumerate() {
            if !(SPEED_LEAST..=SPEED_MOST).contains(&p.value) { return Err(Error::Speed(p.value)); }
            if !p.at.is_finite() || p.at < 0.0 || last.is_some_and(|l| p.at <= l.at) { return Err(Error::Time(n)); }
            passed += last.map_or(p.at * p.value, |l| (p.at - l.at) * (l.value + p.value) / 2.0);
            song.push(passed);
            last = Some(*p);
        }
        Ok(Speeds { points: points.to_vec(), song })
    }

    /// One speed all the time.
    pub fn steady(speed: f64) -> Result<Speeds> { Speeds::new(&[Point { at: 0.0, value: speed }]) }

    /// Beat on beat: `song[i]`, a beat of this song, is heard at the moment `heard[i]`. The first pair is the beginning
    /// of the change, the clock is 0 there. Each beat gets a speed of its own, so two drummers who both move stay
    /// together. After the last beat the last speed goes on; [`Speeds::and_then`] leads back to the song's own.
    pub fn beats(heard: &[f64], song: &[f64]) -> Result<Speeds> {
        if heard.len() != song.len() || heard.len() < 2 { return Err(Error::Beats { heard: heard.len(), song: song.len() }); }
        for beats in [heard, song] {
            let wrong = |w: &[f64]| !(w[0].is_finite() && w[1].is_finite() && w[1] > w[0]);
            if let Some(n) = beats.windows(2).position(wrong) { return Err(Error::Time(n + 1)); }
        }
        let steps: Vec<(f64, f64)> = heard.windows(2).zip(song.windows(2)).map(|(h, s)| (h[1] - h[0], (s[1] - s[0]) / (h[1] - h[0]))).collect();
        let mut points = vec![Point { at: 0.0, value: steps[0].1 }];
        for (n, pair) in steps.windows(2).enumerate() {
            let ((before, old), (after, new)) = (pair[0], pair[1]);
            let (at, half) = (heard[n + 1] - heard[0], (TURN / 2.0).min(before / 4.0).min(after / 4.0));
            points.push(Point { at: at - half, value: old });
            points.push(Point { at: at + half, value: new });
        }
        // The last beat is a point too: the way back begins there and not before it.
        points.push(Point { at: heard[heard.len() - 1] - heard[0], value: steps[steps.len() - 1].1 });
        Speeds::new(&points)
    }

    /// From the last point on (after [`Speeds::beats`] that is the last beat), `over` seconds later, another speed: back
    /// to 1 after a change, or on to the next tempo. `hold` seconds pass before it begins to move.
    pub fn and_then(&self, hold: f64, over: f64, speed: f64) -> Result<Speeds> {
        let last = self.points.last().copied().unwrap_or(Point { at: 0.0, value: 1.0 });
        let mut points = self.points.clone();
        if points.is_empty() { points.push(last); }
        if hold > 0.0 { points.push(Point { at: last.at + hold, value: last.value }); }
        points.push(Point { at: last.at + hold + over, value: speed });
        Speeds::new(&points)
    }

    /// As points, for a mix sheet.
    pub fn points(&self) -> &[Point] { &self.points }

    /// The speed at a moment.
    pub fn speed(&self, at: f64) -> f64 {
        let next = self.points.partition_point(|p| p.at <= at);
        match (next.checked_sub(1).map(|i| self.points[i]), self.points.get(next)) {
            (Some(a), Some(b)) => a.value + (b.value - a.value) * (at - a.at) / (b.at - a.at),
            (Some(p), None) => p.value,
            (None, Some(p)) => p.value,
            (None, None) => 1.0,
        }
    }

    /// The second of the song that is heard at a moment, counted from where the change begins.
    pub fn song_at(&self, at: f64) -> f64 {
        let next = self.points.partition_point(|p| p.at <= at);
        match next.checked_sub(1) {
            Some(i) => self.song[i] + (at - self.points[i].at) * (self.points[i].value + self.speed(at)) / 2.0,
            None => at * self.speed(at),
        }
    }

    /// The moment a second of the song is heard.
    pub fn heard_at(&self, song: f64) -> f64 {
        let next = self.song.partition_point(|s| *s <= song);
        let Some(i) = next.checked_sub(1) else { return song / self.speed(0.0) };
        let (from, left) = (self.points[i], song - self.song[i]);
        let bend = self.points.get(next).map_or(0.0, |to| (to.value - from.value) / (to.at - from.at));
        // left = value * t + bend / 2 * t * t, solved without a difference of near numbers.
        from.at + 2.0 * left / (from.value + (from.value * from.value + 2.0 * bend * left).max(0.0).sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64, by: f64) { assert!((a - b).abs() <= by, "{a} is not {b}"); }

    #[test]
    fn a_moment_and_its_place_in_the_song_agree() {
        let points = [Point { at: 1.0, value: 1.0 }, Point { at: 4.0, value: 1.1 }, Point { at: 10.0, value: 0.9 }];
        let speeds = Speeds::new(&points).unwrap();
        near(speeds.song_at(4.0), 4.15, 1e-12);
        near(speeds.song_at(12.0), 4.15 + 6.0 + 1.8, 1e-12);
        for at in [0.0, 0.5, 1.0, 2.0, 4.0, 7.0, 10.0, 30.0] { near(speeds.heard_at(speeds.song_at(at)), at, 1e-9); }
        near(Speeds::new(&[]).unwrap().song_at(3.0), 3.0, 0.0);
    }

    #[test]
    fn every_beat_falls_on_the_beat_of_the_other_song() {
        let heard = [20.0, 20.5, 21.02, 21.5, 22.01, 22.5];
        let song = [7.0, 7.47, 7.95, 8.44, 8.9, 9.4];
        let speeds = Speeds::beats(&heard, &song).unwrap();
        for (h, s) in heard.iter().zip(song) { near(speeds.song_at(h - 20.0), s - 7.0, 1e-4); }
        // The way back moves none of them, the last one neither, however short it is.
        for (hold, over) in [(0.0, 0.5), (0.0, 2.0), (0.5, 2.0)] {
            let back = speeds.and_then(hold, over, 1.0).unwrap();
            for (h, s) in heard.iter().zip(song) { near(back.song_at(h - 20.0), s - 7.0, 1e-4); }
            assert_eq!((back.speed(1.0), back.speed(60.0)), (speeds.speed(1.0), 1.0));
        }
        let two = Speeds::beats(&[0.0, 1.0], &[0.0, 1.06]).unwrap().and_then(0.0, 0.5, 1.0).unwrap();
        near(two.song_at(1.0), 1.06, 1e-9);
    }

    #[test]
    fn what_cannot_be_played_is_refused() {
        let p = |at, value| Point { at, value };
        assert_eq!(Speeds::steady(2.5), Err(Error::Speed(2.5)));
        assert_eq!(Speeds::new(&[p(0.0, 1.0), p(0.0, 1.1)]), Err(Error::Time(1)));
        assert_eq!(Speeds::new(&[p(f64::NAN, 1.0)]), Err(Error::Time(0)));
        assert!(matches!(Speeds::steady(f64::NAN), Err(Error::Speed(_))));
        assert_eq!(Speeds::beats(&[0.0, 1.0], &[0.0]), Err(Error::Beats { heard: 2, song: 1 }));
        assert_eq!(Speeds::beats(&[0.0, 1.0, 0.5], &[0.0, 1.0, 2.0]), Err(Error::Time(2)));
        assert_eq!(Speeds::beats(&[0.0, 1.0], &[0.0, 3.0]), Err(Error::Speed(3.0)));
    }
}
