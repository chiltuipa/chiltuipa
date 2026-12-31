//! Why a change was chosen: as data, for the program that words it through the catalogs, and in plain English.
use core::fmt;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reason {
    /// They follow each other on the album.
    SameAlbum,
    /// One of the two is music that is played as it is.
    AsItIs,
    /// Nobody has looked at the old song yet.
    NothingKnown,
    /// There is no time left for more than the next song right behind this one.
    AtTheEnd,
    LastHit,
    LastChord,
    /// The notes clash, so there is a short breath after the ending.
    Breath,
    /// The next song starts softly, a voice is still there, or the notes clash and the file is over too soon for a
    /// breath: the ending is played out first.
    PlayedOut,
    /// The bare beginning of the next song lies under the end of this one, for so many seconds.
    BareBeginning { seconds: f64 },
    /// Both play for so many bars.
    TogetherFor { bars: usize },
    /// The same, and one song has twice the tempo of the other.
    TwiceTheTempo { bars: usize },
    /// Straight over: a line has just ended, or else a phrase.
    StraightOver { line: bool },
    /// The tempos, in beats a minute, are too far apart to play together.
    FarTempos { old: f64, new: f64 },
    FadesByItself,
    /// Both songs are known and nothing better fits.
    NothingFits,
    /// What would fit was used just before.
    JustUsed,
    /// The better changes were rehearsed and had a fault.
    DidNotPass,
    /// Something is not known yet or not for sure.
    NotSure,
    /// The listener asked for the next song.
    Asked,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Reason::SameAlbum => f.write_str("These two songs follow each other on the album, so they stay joined."),
            Reason::AsItIs => f.write_str("This music is played as it is, to its end."),
            Reason::NothingKnown => f.write_str("Nothing is known about this song yet, so it plays to its end and the next one follows."),
            Reason::AtTheEnd => f.write_str("The song is over, and the next one follows."),
            Reason::LastHit => f.write_str("This song ends on a hit, and the next one starts on it."),
            Reason::LastChord => f.write_str("This song ends on a long chord, and the next one comes in under it."),
            Reason::Breath => f.write_str("The ending is played out. The notes of the two songs clash, so the next one starts after a short breath."),
            Reason::PlayedOut => f.write_str("The ending is played out before the next song starts."),
            Reason::BareBeginning { seconds } => {
                write!(f, "The next song begins almost bare and the notes fit, so its first {seconds:.0} seconds lie under the end of this one.")
            }
            Reason::TogetherFor { bars } => {
                write!(f, "The tempo and the notes fit and no two voices meet, so both songs play together for {bars} bars.")
            }
            Reason::TwiceTheTempo { bars } => {
                write!(f, "One song is twice as fast as the other, so the beats fall together, and both play for {bars} bars.")
            }
            Reason::StraightOver { line: true } => f.write_str("A line has just ended and the next song starts strongly, so it goes straight over on the beat."),
            Reason::StraightOver { line: false } => f.write_str("A phrase ends here and the next song starts strongly, so it goes straight over on the beat."),
            Reason::FarTempos { old, new } => write!(
                f,
                "The tempos are far apart ({old:.0} and {new:.0} beats a minute) and a line has just ended, so the last beat echoes and the next song drops in."
            ),
            Reason::FadesByItself => f.write_str("This song fades out by itself, and the next one comes in meanwhile."),
            Reason::NothingFits => f.write_str("Nothing better fits these two songs, so there is a short fade."),
            Reason::JustUsed => f.write_str("The change that would fit was used just before, so there is a short fade."),
            Reason::DidNotPass => f.write_str("The better changes did not sound right when they were tried, so there is a short fade."),
            Reason::NotSure => f.write_str("Too little is known for sure about these two songs, so there is a short fade."),
            Reason::Asked => f.write_str("The next song was asked for."),
        }
    }
}
