//! A value that moves in straight lines from point to point: the gain or the speed of a song.
use crate::Point;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Line<'a> {
    /// The value until the first point.
    first: f64,
    points: &'a [Point],
}

impl<'a> Line<'a> {
    /// The song that leaves: from the value it had, on the way from the beginning of the change.
    pub fn leaving(held: f64, points: &'a [Point]) -> Line<'a> { Line { first: held, points } }

    /// The song that comes in: it has the value of the first point until there.
    pub fn entering(points: &'a [Point]) -> Line<'a> { Line { first: points.first().map_or(1.0, |p| p.value), points } }

    /// The value behind the last point.
    pub fn last(&self) -> f64 { self.points.last().map_or(self.first, |p| p.value) }

    /// The straight pieces from the beginning of the change on: length, first and last value. What follows them
    /// stays at [`Line::last`].
    fn pieces(&self) -> impl Iterator<Item = (f64, f64, f64)> + 'a {
        let mut from = (0.0, self.first);
        self.points.iter().map(move |p| {
            let piece = (p.at - from.0, from.1, p.value);
            from = (p.at, p.value);
            piece
        })
    }

    /// The area under the line up to `at`: with speeds, the seconds of the song that went by.
    fn area(&self, at: f64) -> f64 {
        let (mut left, mut sum) = (at, 0.0);
        for (length, from, to) in self.pieces() {
            if left < length { return sum + left * (from + (to - from) * left / length / 2.0); }
            sum += length * (from + to) / 2.0;
            left -= length;
        }
        sum + left * self.last()
    }

    /// The seconds of the song that go by between two moments of the change.
    pub fn passed(&self, from: f64, to: f64) -> f64 { self.area(to) - self.area(from) }

    /// When `seconds` of the song have gone by. The values are above 0.
    pub fn when(&self, seconds: f64) -> f64 {
        let (mut left, mut at) = (seconds, 0.0);
        for (length, from, to) in self.pieces() {
            let piece = length * (from + to) / 2.0;
            if left < piece {
                // left = from * t + (to - from) / length * t * t / 2, solved without a difference of near numbers.
                let bend = (to - from) / length;
                return at + 2.0 * left / (from + (from * from + 2.0 * bend * left).max(0.0).sqrt());
            }
            left -= piece;
            at += length;
        }
        at + left / self.last()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) { assert!((a - b).abs() < 1e-9, "{a} is not {b}"); }

    #[test]
    fn a_song_that_comes_in_has_its_first_value_from_the_start() {
        let points = [Point { at: 2.0, value: 1.1 }, Point { at: 4.0, value: 0.9 }];
        near(Line::entering(&points).passed(1.0, 2.0), 1.1);
        near(Line::entering(&[]).passed(1.0, 3.0), 2.0);
        near(Line::leaving(1.0, &points).passed(0.0, 2.0), 2.1);
    }

    #[test]
    fn the_song_that_went_by_and_the_time_it_took_agree() {
        let points = [Point { at: 0.0, value: 1.0 }, Point { at: 4.0, value: 1.1 }, Point { at: 10.0, value: 0.9 }];
        let line = Line::leaving(1.0, &points);
        near(line.passed(0.0, 4.0), 4.2);
        near(line.passed(4.0, 10.0), 6.0);
        near(line.passed(10.0, 12.0), 1.8);
        for at in [0.0, 0.5, 3.9, 4.0, 7.0, 10.0, 30.0] { near(line.when(line.passed(0.0, at)), at); }
    }
}
