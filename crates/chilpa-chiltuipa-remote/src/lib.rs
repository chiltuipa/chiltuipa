//! The control protocol of a player process (issue 38): messages, frames, limits and the
//! version rule, and the state model and mirror (`state`, `mirror`: the player's state and the
//! copy a window keeps, snapshot plus changes). Pure data and bytes: no terminal, no Chilpa; the Unix
//! socket transport is the module `unix`, the Windows named pipe is `pipe`, `local` is whichever
//! this system uses, and the per-client writer threads are `writer`, so that Chilpa could take
//! the crate as it is.
//! The model types are not the wire types: they are not re-exported at the root, see the README.
//! `script` is the shared scaffolding of the tests and the fuzz targets (bytes into operations),
//! public so that `fuzz/` can use it; it is not part of the protocol.
//!
//! # The envelope
//!
//! 1. Frozen from the first release: the frame (4-byte little-endian length, one JSON object with
//!    `type`), `Hello`, `Welcome`, `Refused` and `Shutdown`.
//! 2. `protocol: [major, minor]` in `Hello` and `Welcome` is the only version that decides; `build` is
//!    for people. The same major always works, at the lower minor. Additions (fields, commands,
//!    changes, messages) raise the minor only. Another major: `Refused` with the player's version and build.
//! 3. An unknown field is ignored, an unknown message is ignored, an unknown command is answered
//!    `unsupported`, and an unknown change counts: its `seq` is used and nothing else happens, so a
//!    mirror stays in step.
//! 4. `Shutdown` is also accepted as the first message of a connection, without `Hello`, so any
//!    version can end any other one. The player always saves: `save: false` no longer means "do not
//!    save" (the field is kept for the old readers).
//!
//! # Wire
//!
//! A frame is a 4-byte little-endian length and then one UTF-8 JSON message (`frame`). Every
//! message is a JSON object with a `type` field. A reader ignores fields it does not know, answers
//! a command it does not know with `unsupported` and counts a change it does not know (the
//! `Unknown` variants), so a 1.x peer can add fields, commands and changes without a new major.
//!
//! # Limits
//!
//! Checked on both ends: a frame of 1 MiB, a string of 4 KiB (a cover piece, 256 KiB as base64
//! text, is the one exception), a list of 5 000 entries and nesting 8 deep. Past a limit the
//! result is an [`Error`], and the caller closes that connection.
//!
//! # Numbers
//!
//! Ids and counters are `u64`. A reader in a language whose numbers are doubles (JavaScript) loses
//! the low bits above 2^53; a client written in one reads them as text. Positions are whole
//! milliseconds and the rate whole thousandths, so no message holds a floating point number.

pub mod error;
pub mod frame;
pub mod message;
pub mod convert;
pub mod mirror;
pub mod observe;
pub mod script;
pub mod state;
#[cfg(unix)]
pub mod unix;
#[cfg(windows)]
pub mod pipe;
#[cfg(any(unix, windows))]
pub mod local;
pub mod version;
#[cfg(any(unix, windows))]
pub mod writer;

pub use error::{Error, Result};
pub use frame::{
    decode_message, encode_frame, encode_message, read_frame, write_frame, FrameDecoder, MAX_COVER_B64, MAX_DEPTH,
    MAX_FRAME, MAX_LIST, MAX_STRING,
};
pub use message::*;
pub use version::{Mismatch, Version, CURRENT};
