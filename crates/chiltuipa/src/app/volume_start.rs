//! The volume at the start (#208).
//!
//! Chilpa keeps the volume as the window preference `playback.volume`, a
//! whole number from 0 to 100, written the moment it is set; its player reads
//! it when it opens, so the first sample is already scaled. This module only
//! looks at what is stored. A value that is no such number (damaged by hand,
//! a crash in the middle of a write, a future format) would be read by the
//! engine as full volume, which is the loudest possible guess, so it is
//! replaced by a safe level and the listener is told. An output whose volume
//! is fixed (direct ALSA, native DSD, a receiver) is left alone: the engine
//! refuses a change there and keeps the stored value for the next output.

use chilpa_api::Chilpa;

/// Where the volume goes when the stored one cannot be read: low enough to be
/// safe in headphones, and not silence, which looks like a fault.
const SAFE: u8 = 30;

const KEY: &str = "playback.volume";

/// Nothing stored (a new profile): full volume stays, as in Chilpa, so the samples are unchanged until the user
/// turns it down; nothing plays by itself at the start, and the volume stands in the line. A number from 0 to 100:
/// it stays. Anything else: the safe level, stored, and a sentence to say so.
pub(super) fn check(api: &mut Chilpa) -> Option<String> {
    let stored = api.preference(KEY)?;
    if stored.bytes().all(|b| b.is_ascii_digit()) && stored.parse::<u8>().is_ok_and(|percent| percent <= 100) {
        return None;
    }
    api.remember_preference(KEY, &SAFE.to_string());
    Some(chilpa_i18n::t_args("Player volume at {}%", &[&SAFE.to_string()]))
}

const _: () = assert!(SAFE > 0 && SAFE < 100);
