//! How sure it is that four bars on end are right. Beats that are sure one by one do not make a sure stretch: one on
//! the wrong hit, or one too many, is enough to bring two drum tracks apart. The most uneven step shows it best.
use crate::beat::{chance, Found};
use crate::maths::{largest, mean};
use crate::{CERTAIN_LEAST, CERTAIN_MOST_STRETCH, STRETCH};

/// For each beat, how sure it is that it and the ones after it, [`STRETCH`] in all, are right. 0 where there are
/// fewer, and where one of them is so doubtful that the answer leaves it out.
pub fn find(beats: &[Found], with_model: bool) -> Vec<f64> {
    (0..beats.len()).map(|i| match beats.get(i..i + STRETCH) {
        Some(stretch) if stretch.iter().all(|b| b.certainty >= CERTAIN_LEAST) => certainty(stretch, with_model),
        _ => 0.0,
    }).collect()
}

/// The numbers were learnt (logistic regression) from the pieces that the certainty of a beat was learnt from, for each
/// way by itself. The README has what they give on the others.
fn certainty(beats: &[Found], with_model: bool) -> f64 {
    let steps: Vec<f64> = beats.windows(2).map(|w| w[1].time - w[0].time).collect();
    let mut sorted = steps.clone();
    sorted.sort_by(f64::total_cmp);
    let usual = sorted[sorted.len() / 2];
    if usual <= 0.0 { return 0.0; }
    let uneven = largest(&steps.iter().map(|s| (s / usual - 1.0).abs()).collect::<Vec<_>>()).min(0.3);
    // How many times slower or faster than two beats a second, in octaves; a tenth is free.
    let slow = (usual / 0.5).log2();
    let (slower, faster) = ((slow - 0.1).max(0.0), (-slow - 0.1).max(0.0));
    // The logarithms of the odds of each beat.
    let odds: Vec<f64> = beats.iter().map(|b| b.certainty.clamp(0.02, 0.98)).map(|c| (c / (1.0 - c)).ln()).collect();
    let all = if with_model {
        0.994 * odds.iter().copied().fold(f64::INFINITY, f64::min) - 40.14 * uneven + 4.072 * faster - 2.434 * slower + 1.744
    } else {
        1.285 * mean(&odds) - 35.81 * uneven + 4.076 * faster + 1.668
    };
    chance(all).min(CERTAIN_MOST_STRETCH)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 20 beats, 0.5 s apart; `change` may move one or doubt it.
    fn beats(change: impl Fn(usize, &mut Found)) -> Vec<Found> {
        (0..20).map(|i| {
            let mut beat = Found { time: i as f64 * 0.5, certainty: 0.8 };
            change(i, &mut beat);
            beat
        }).collect()
    }

    #[test]
    fn one_beat_out_of_place_takes_the_certainty_from_every_stretch_it_is_in() {
        for with_model in [true, false] {
            let even = find(&beats(|_, _| {}), with_model);
            assert!(even[..5].iter().all(|c| *c > 0.9), "{even:?}");
            // Fewer than sixteen are left from the sixth on.
            assert!(even[5..].iter().all(|c| *c == 0.0), "{even:?}");
            // 60 ms late: each beat is as sure as before, the stretch is not.
            let late = find(&beats(|i, b| if i == 2 { b.time += 0.06 }), with_model);
            assert!(late[..3].iter().all(|c| *c < 0.5), "{late:?}");
            assert_eq!(late[3..], even[3..]);
        }
    }

    #[test]
    fn a_doubtful_beat_makes_its_stretches_doubtful_and_one_that_is_left_out_ends_them() {
        for with_model in [true, false] {
            let but = |third: f64| find(&beats(|i, b| b.certainty = if i == 2 { third } else { 0.6 }), with_model);
            let (even, doubted, gone) = (but(0.6), but(0.3), but(0.05));
            assert!(doubted[..3].iter().zip(&even).all(|(d, e)| d < e), "{doubted:?}");
            assert_eq!(gone[..3], [0.0; 3]);
            assert_eq!(gone[3..], even[3..]);
        }
        assert!(find(&[], true).is_empty());
        // Beats at one and the same time are no stretch, and no number either.
        assert!(find(&beats(|_, b| b.time = 1.0), true).iter().all(|c| *c == 0.0));
    }

    #[test]
    fn fast_music_is_surer_than_slow_music() {
        // The same twenty beats, so many seconds apart.
        let apart = |seconds: f64, with_model| find(&beats(|i, b| { b.time = i as f64 * seconds; b.certainty = 0.6; }), with_model)[0];
        for with_model in [true, false] {
            assert!(apart(0.4, with_model) > apart(0.5, with_model) + 0.01);
        }
        // Only the numbers for the model take something away from slow music.
        assert!(apart(0.7, true) < apart(0.5, true) - 0.01);
        assert!((apart(0.7, false) - apart(0.5, false)).abs() < 1e-6);
    }
}
