//! A list from one song, with nothing of a player around it: `cargo run -p chilpa-mix --example list`.
use chilpa_mix::{Context, Library, MixError, Options, Track};

fn main() -> Result<(), MixError> {
    let song = |id: i64, title: &str, artist: &str, genre: &str| Track {
        id,
        title: title.into(),
        artist: artist.into(),
        genres: vec![genre.into()],
        ..Track::default()
    };
    let library = Library::new(&[
        song(1, "Harbor at Night", "Blue Lantern Trio", "Jazz"),
        song(2, "Slow Ferry", "Quiet Moth", "Jazz"),
        song(3, "Copper Rain", "Velvet Oar", "Jazz"),
        song(4, "Anvil", "Grim Hollow", "Metal"),
    ]);
    for pick in library
        .mix(1, &Context::default(), &Options::default())?
        .picks
    {
        println!("{}: {}", pick.id, pick.reason);
    }
    Ok(())
}
