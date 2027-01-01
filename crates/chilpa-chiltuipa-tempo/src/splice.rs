//! Where a song can go on at another place without anybody hearing it.

/// Far above anything a song holds, also one whose samples are written as whole numbers of 32 bits, and small enough
/// that sums of squares stay numbers.
const LOUDEST: f32 = 1e10;

/// The sample, or silence for what is none: no number, or a size only a damaged file has.
pub fn sound(sample: f32) -> f32 { if sample.abs() <= LOUDEST { sample } else { 0.0 } }

/// What two pieces have in common, from 0 (the same samples) to 1 (nothing) and above (against each other).
pub fn unlike(a: &[f32], b: &[f32]) -> f32 {
    // Eight sums side by side: the compiler makes one instruction of them.
    let (mut apart, mut both) = ([0.0f32; 8], [0.0f32; 8]);
    let ((a8, a_rest), (b8, b_rest)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    for (x, y) in a8.iter().zip(b8) {
        for i in 0..8 {
            let d = x[i] - y[i];
            apart[i] += d * d;
            both[i] += x[i] * x[i] + y[i] * y[i];
        }
    }
    for (x, y) in a_rest.iter().zip(b_rest) {
        apart[0] += (x - y) * (x - y);
        both[0] += x * x + y * y;
    }
    let (apart, both) = (apart.iter().sum::<f32>(), both.iter().sum::<f32>());
    if both <= 1e-9 { 0.0 } else { apart / both }
}

/// The gains of the old and the new piece at a place of the crossing, from 0 to 1. The sum is as loud as each of them,
/// however much they have in common.
pub fn gains(place: f32, unlike: f32) -> (f32, f32) {
    let new = place * place * (3.0 - 2.0 * place);
    let old = 1.0 - new;
    let alike = (1.0 - unlike).clamp(0.0, 1.0);
    let level = (old * old + new * new + 2.0 * old * new * alike).sqrt();
    (old / level, new / level)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_piece_is_alike_and_another_is_not() {
        let tone = |hz: f32| (0..1001).map(|i| (i as f32 * hz / 1000.0).sin()).collect::<Vec<f32>>();
        assert_eq!(unlike(&tone(90.0), &tone(90.0)), 0.0);
        assert!((unlike(&tone(90.0), &tone(217.0)) - 1.0).abs() < 0.05);
        let against: Vec<f32> = tone(90.0).iter().map(|s| -s).collect();
        assert!((unlike(&tone(90.0), &against) - 2.0).abs() < 1e-3);
        assert_eq!(unlike(&[0.0; 9], &[0.0; 9]), 0.0);
    }

    #[test]
    fn what_no_song_holds_is_silence() {
        for s in [0.0, -1.0, 2_147_483_648.0, -LOUDEST] { assert_eq!(sound(s), s); }
        for s in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, -1e19] { assert_eq!(sound(s), 0.0); }
        assert!(unlike(&[LOUDEST; 40_000], &[-LOUDEST; 40_000]).is_finite());
    }

    #[test]
    fn a_crossing_keeps_the_level() {
        for unlike in [0.0, 0.3, 1.0] {
            for place in [0.0, 0.2, 0.5, 0.9, 1.0] {
                let (old, new) = gains(place, unlike);
                let level = old * old + new * new + 2.0 * old * new * (1.0 - unlike);
                assert!((level - 1.0).abs() < 1e-5, "{level} at {place}");
            }
        }
        assert_eq!(gains(0.0, 0.4), (1.0, 0.0));
        assert_eq!(gains(1.0, 0.4), (0.0, 1.0));
    }
}
