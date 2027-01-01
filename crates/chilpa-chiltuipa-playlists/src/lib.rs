//! What a playlist screen does apart from drawing it.
//!
//! The terminal part reads the playlists through `chilpa-api` and draws; the
//! decisions are here, as plain data: what a playlist may be called
//! ([`name`]), what the playlist words of the command line mean
//! ([`command`]), the picker that chooses where tracks go ([`picker`]), the
//! one question before a delete ([`confirm`]), what a playlist file names
//! ([`m3u`]), which songs are marked ([`marks`]), where they go when they move
//! together ([`block`]), what can be undone and redone ([`edit`]) and how a
//! playlist is tidied up ([`tidy`]).
//!
//! No terminal code, no I/O, no Chilpa crate. Nothing here reads or writes a
//! playlist, a library or a file: the caller does, with the facade's own calls,
//! so the storage and its format stay Chilpa's. Errors are enums whose
//! `Display` is the English msgid; the caller translates it with `t()`.

pub mod block;
pub mod command;
pub mod confirm;
pub mod deck;
pub mod edit;
pub mod m3u;
pub mod marks;
pub mod name;
pub mod order;
pub mod origin;
pub mod picker;
pub mod tidy;
pub mod words;

pub use command::{parse, Command, CommandError};
pub use confirm::Confirm;
pub use deck::Deck;
pub use edit::{Change, History, PlaylistEdit, PopResult, Song, Stamp, DEPTH};
pub use marks::Marks;
pub use order::{Facts, ListOrder, SongOrder};
pub use name::{clean, is_invisible, NameError, MAX_NAME};
pub use origin::{delete_refusal, marked, plain, DeleteRefusal, Why, MAX_ORIGIN};
pub use picker::{Choice, PickError, Picker, Row, Target};

/// The crate's result type.
pub type Result<T> = std::result::Result<T, CommandError>;
