//! Which copy is better. A pure function of what the library says of a
//! file; no player, no output, no device. What a given output can really
//! play is the caller's question (see the README).

use std::cmp::Ordering;

/// How good a file is, lowest first. The order is the one Chilpa's quality
/// icon and album versions use (`chilpa_library::quality::Tier`: 0 unknown to
/// 4 DSD); `Ord` is written out here and a test pins it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    #[default]
    Unknown,
    /// MP3, AAC, Ogg, Opus.
    Lossy,
    /// 16 bits at 48 kHz or less.
    Lossless,
    /// 24 bits or more, or above 48 kHz.
    HiRes,
    /// DSD64 and up, as a stream or an image.
    Dsd,
}

/// What a track says of its file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Quality {
    /// "FLAC", "DSD": shown, and never what ranks.
    pub format: String,
    pub tier: Tier,
    /// The bits that carry the signal; `None` for lossy and DSD.
    pub bits: Option<u8>,
    pub rate_hz: Option<u32>,
}

/// What ranks a quality: the tier, then for lossless, hi-res and DSD the
/// bit depth, then the sample rate. A lossy or unknown file is its tier
/// alone: its depth and rate say nothing of what was thrown away.
pub type Grade = (Tier, Option<u8>, Option<u32>);

impl Quality {
    pub fn grade(&self) -> Grade {
        match self.tier {
            Tier::Unknown | Tier::Lossy => (self.tier, None, None),
            _ => (self.tier, self.bits, self.rate_hz),
        }
    }
}

/// The weakest of two qualities: what a copy made of both can promise.
pub(crate) fn weaker(a: &Quality, b: &Quality) -> Quality {
    match a
        .grade()
        .cmp(&b.grade())
        .then_with(|| a.format.cmp(&b.format))
    {
        Ordering::Greater => b.clone(),
        _ => a.clone(),
    }
}

/// A copy with fewer than this share of the tracks of the fullest copy of
/// its album is partial (three quarters: 3 over 4).
pub const FULL_SHARE: (usize, usize) = (3, 4);

pub(crate) fn partial(coverage: usize, fullest: usize) -> bool {
    coverage * FULL_SHARE.1 < fullest * FULL_SHARE.0
}

/// The order of the copies of one album, best first. In this order, each
/// step deciding only when the one before is level:
///
/// 1. a copy that is not partial before one that is;
/// 2. the higher grade (tier, bit depth, sample rate);
/// 3. the copy with more tracks;
/// 4. the smaller id, so that the order is total and never depends on the
///    order the tracks came in.
pub fn compare(a: &crate::Copy, b: &crate::Copy) -> Ordering {
    a.partial
        .cmp(&b.partial)
        .then_with(|| b.quality.grade().cmp(&a.quality.grade()))
        .then_with(|| b.coverage.cmp(&a.coverage))
        .then_with(|| a.id.cmp(&b.id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Copy;

    fn q(format: &str, tier: Tier, bits: Option<u8>, rate: Option<u32>) -> Quality {
        Quality {
            format: format.into(),
            tier,
            bits,
            rate_hz: rate,
        }
    }

    fn copy(id: &str, quality: Quality, coverage: usize, fullest: usize) -> Copy {
        Copy {
            id: id.into(),
            places: vec![],
            quality,
            discs: vec![],
            tracks: vec![],
            also: vec![],
            image: false,
            coverage,
            partial: partial(coverage, fullest),
        }
    }

    #[test]
    fn the_tiers_are_in_chilpas_order() {
        assert!(
            Tier::Unknown < Tier::Lossy
                && Tier::Lossy < Tier::Lossless
                && Tier::Lossless < Tier::HiRes
                && Tier::HiRes < Tier::Dsd
        );
    }

    #[test]
    fn grades_in_table_order() {
        let table: [(Quality, Quality); 8] = [
            (
                q("MP3", Tier::Lossy, None, Some(44100)),
                q("Opus", Tier::Unknown, None, None),
            ),
            (
                q("FLAC", Tier::Lossless, Some(16), Some(44100)),
                q("MP3", Tier::Lossy, None, Some(48000)),
            ),
            (
                q("FLAC", Tier::HiRes, Some(24), Some(48000)),
                q("FLAC", Tier::Lossless, Some(16), Some(44100)),
            ),
            (
                q("FLAC", Tier::HiRes, Some(24), Some(96000)),
                q("FLAC", Tier::HiRes, Some(24), Some(48000)),
            ),
            (
                q("FLAC", Tier::HiRes, Some(24), Some(48000)),
                q("FLAC", Tier::HiRes, Some(16), Some(96000)),
            ),
            (
                q("DSD", Tier::Dsd, None, Some(2_822_400)),
                q("FLAC", Tier::HiRes, Some(24), Some(192_000)),
            ),
            (
                q("DSD", Tier::Dsd, None, Some(5_644_800)),
                q("DSD", Tier::Dsd, None, Some(2_822_400)),
            ),
            (
                q("FLAC", Tier::Lossless, Some(16), None),
                q("FLAC", Tier::Lossless, None, None),
            ),
        ];
        for (better, worse) in table {
            assert!(better.grade() > worse.grade(), "{better:?} over {worse:?}");
        }
        let a = q("MP3", Tier::Lossy, None, Some(44100));
        let b = q("AAC", Tier::Lossy, Some(16), Some(48000));
        assert_eq!(
            a.grade(),
            b.grade(),
            "depth and rate of a lossy file do not rank"
        );
        assert_eq!(a.grade().1, None);
    }

    #[test]
    fn copies_in_table_order() {
        let flac16 = q("FLAC", Tier::Lossless, Some(16), Some(44100));
        let flac24 = q("FLAC", Tier::HiRes, Some(24), Some(96000));
        let dsd = q("DSD", Tier::Dsd, None, Some(2_822_400));
        let mp3 = q("MP3", Tier::Lossy, None, None);
        // (better, worse): both complete unless the numbers say otherwise.
        let table = [
            (
                copy("a", flac24.clone(), 12, 12),
                copy("b", flac16.clone(), 12, 12),
            ),
            (
                copy("a", dsd.clone(), 12, 12),
                copy("b", flac24.clone(), 12, 12),
            ),
            (
                copy("a", flac16.clone(), 12, 12),
                copy("b", mp3.clone(), 12, 12),
            ),
            (
                copy("b", flac16.clone(), 12, 12),
                copy("a", flac16.clone(), 10, 12),
            ),
            (
                copy("a", flac16.clone(), 12, 12),
                copy("b", flac16.clone(), 12, 12),
            ),
            // A partial copy of a better format after a whole copy of a worse one.
            (
                copy("z", mp3.clone(), 12, 12),
                copy("a", dsd.clone(), 3, 12),
            ),
            // Exactly three quarters is not partial.
            (copy("z", mp3.clone(), 9, 12), copy("a", dsd.clone(), 8, 12)),
        ];
        for (better, worse) in table {
            assert_eq!(
                compare(&better, &worse),
                Ordering::Less,
                "{} over {}",
                better.id,
                worse.id
            );
            assert_eq!(compare(&worse, &better), Ordering::Greater);
        }
        let same = copy("a", flac16.clone(), 12, 12);
        assert_eq!(compare(&same, &same), Ordering::Equal);
    }

    #[test]
    fn partial_is_below_three_quarters() {
        assert!(
            !partial(12, 12)
                && !partial(9, 12)
                && partial(8, 12)
                && !partial(0, 0)
                && !partial(1, 1)
        );
    }

    #[test]
    fn the_weaker_of_two() {
        let a = q("FLAC", Tier::HiRes, Some(24), Some(96000));
        let b = q("FLAC", Tier::Lossless, Some(16), Some(44100));
        assert_eq!(weaker(&a, &b), b);
        assert_eq!(weaker(&b, &a), b);
    }
}
