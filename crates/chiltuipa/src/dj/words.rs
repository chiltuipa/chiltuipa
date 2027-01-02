//! What DJ mode says to the listener.
use chilpa_chiltuipa_dj_stream::set::{Kind, Reason};

/// What can stand behind `:dj`.
pub fn usage() -> String { chilpa_i18n::t("Use :dj, or :dj with on, off, now, later, other or skip") }

pub(super) fn now_words() -> String { chilpa_i18n::t("The change comes in a few seconds.") }

/// After the key for the next song.
pub(super) fn into_words(title: &str) -> String { chilpa_i18n::t_args("The change into {} comes in a few seconds.", &[title]) }

pub(super) fn no_mix() -> String { chilpa_i18n::t("These two songs cannot be mixed. The next one follows at the end of this one.") }

pub(super) fn too_late() -> String { chilpa_i18n::t("It is too late for that: the next change is set already.") }

/// A kind of change in plain words.
pub(super) fn how(kind: Kind) -> String {
    match kind {
        Kind::Joined => chilpa_i18n::t("the songs follow each other as on the record"),
        Kind::LastHit => chilpa_i18n::t("the next song starts on the last hit"),
        Kind::CleanCut => chilpa_i18n::t("a clean cut on the beat"),
        Kind::EchoAndDrop => chilpa_i18n::t("the last beat echoes and the next song drops in"),
        Kind::Fade => chilpa_i18n::t("a short fade"),
        Kind::BassHandover => chilpa_i18n::t("both songs play together and the bass changes over once"),
        Kind::HalfOrDouble => chilpa_i18n::t("both songs play together, one twice as fast as the other"),
        _ => chilpa_i18n::t("both songs play together for a while"),
    }
}

/// Why a change was chosen, in plain words.
pub(super) fn why(reason: Reason) -> String {
    match reason {
        Reason::SameAlbum => chilpa_i18n::t("These songs follow each other on the album."),
        Reason::LastHit | Reason::LastChord => chilpa_i18n::t("This song ends on a hit or a long chord."),
        Reason::Breath | Reason::PlayedOut => chilpa_i18n::t("The ending of this song is played out first."),
        Reason::BareBeginning { .. } => chilpa_i18n::t("The next song begins almost bare, and the notes fit."),
        Reason::TogetherFor { .. } | Reason::TwiceTheTempo { .. } => chilpa_i18n::t("The tempos and the notes fit, and no two voices meet."),
        Reason::StraightOver { .. } => chilpa_i18n::t("A line or a phrase ends there, and the next song starts strongly."),
        Reason::FarTempos { .. } => chilpa_i18n::t("The tempos are too far apart to play together."),
        Reason::FadesByItself => chilpa_i18n::t("This song fades out by itself."),
        Reason::NothingFits | Reason::JustUsed | Reason::DidNotPass | Reason::AtTheEnd => chilpa_i18n::t("Nothing better fits these two songs."),
        Reason::NothingKnown | Reason::NotSure | Reason::AsItIs => chilpa_i18n::t("Too little is known for sure about these two songs."),
        Reason::Asked => chilpa_i18n::t("You asked for it."),
    }
}

/// The verdict on the sound of a file of ours: it is not the listener's file any more, whatever the way to the output did.
pub fn mark_sound(status: &mut String, summary: &mut String, processing: &mut String) {
    let name = chilpa_i18n::t("DJ mode");
    if status == "processed" && !processing.is_empty() {
        *processing = format!("{name}, {processing}");
        return;
    }
    if status != "unchanged" { return; }
    (*status, *summary, *processing) = ("processed".to_string(), chilpa_i18n::t("Changed"), name);
}
