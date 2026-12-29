//! The reasons, as data and as plain English.

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// The song the list starts from.
    Seed,
    SameArtist,
    /// Somebody outside the library calls the song's artist similar to this one, the seed's.
    SimilarArtist { to: String, source: String },
    /// The song's artist is called similar to `via`, and `via` to the seed's.
    NearArtist { via: String, to: String, source: String },
    /// The listener has both artists on this playlist of theirs.
    Playlist(String),
    /// The two songs sound alike.
    SoundsLike,
    /// Both artists are on this album (a compilation, a soundtrack).
    SharedAlbum(String),
    SameComposer(String),
    /// A genre of the song that the seed, or other songs of its artist, have too.
    SameGenre(String),
    /// A genre of the song that artists with the seed's genres also play.
    NearGenre(String),
    /// The song or its artist has this genre, and so have several artists similar to the seed's, whose own
    /// tags say nothing.
    AlikeGenre(String),
    /// The song has no genre that fits; other songs of its artist have this one.
    ArtistGenre(String),
    /// Played in the same sessions as the seed, this many times.
    PlayedTogether(u32),
    SameLabel(String),
    SameDecade(i32),
    FromLibrary,
    Liked,
    Rated(u8),
    /// A draw put it in because the listener never played it.
    NeverPlayed,
}

impl Why {
    /// A few words, in English, lower case. Tag text (a genre) is as tagged.
    pub fn plain(&self) -> String {
        match self {
            Why::Seed => "the song you started from".into(),
            Why::SameArtist => "same artist".into(),
            Why::SimilarArtist { to, source } => format!("similar to {to} ({source})"),
            Why::NearArtist { via, to, source } => format!("similar to {via}, who is similar to {to} ({source})"),
            Why::Playlist(name) => format!("both artists are on your playlist {name}"),
            Why::SoundsLike => "sounds like it".into(),
            Why::SharedAlbum(a) => format!("artists share an album ({a})"),
            Why::SameComposer(c) => format!("same composer ({c})"),
            Why::SameGenre(g) => format!("same genre ({g})"),
            Why::NearGenre(g) => format!("related genre ({g})"),
            Why::AlikeGenre(g) => format!("similar artists play {g} too"),
            Why::ArtistGenre(g) => format!("artist plays {g}"),
            Why::PlayedTogether(1) => "played together once".into(),
            Why::PlayedTogether(n) => format!("played together {n} times"),
            Why::SameLabel(l) => format!("same label ({l})"),
            Why::SameDecade(decade) => format!("from the {decade}s"),
            Why::FromLibrary => "from your library".into(),
            Why::Liked => "you liked it".into(),
            Why::Rated(r) => format!("you rated it {r} of 5"),
            Why::NeverPlayed => "never played".into(),
        }
    }
}

/// The reasons as one sentence fragment, first letter capital. Never empty
/// for a non-empty list.
pub fn sentence(why: &[Why]) -> String {
    let s = why.iter().map(Why::plain).collect::<Vec<_>>().join(", ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}
