//! Do the songs of a list fit? 25 seeds of many styles over a library with real tags' faults, see `fit/`.
//! `cargo test -p chilpa-mix --test fits -- --nocapture` prints the tables of `docs/more-like-this.md`.
mod fit;

use chilpa_mix::{Alike, Context, Library, Options};
use fit::{judge, library, Figures};

fn table(name: &str, context: &Context) -> Figures {
    let (made, seeds) = library();
    let ready = Library::new(&made.tracks);
    let mut all = Figures::default();
    println!(
        "\n{name}, {} songs\n| Seed | Songs | Fit | Misfit | Untrue |\n|---|---|---|---|---|",
        made.tracks.len()
    );
    let mut example = String::new();
    for seed in &seeds {
        let mix = ready
            .mix(
                seed.id,
                context,
                &Options {
                    include_seed: false,
                    ..Options::default()
                },
            )
            .unwrap();
        let picks: Vec<(i64, String)> = mix.picks.into_iter().map(|p| (p.id, p.reason)).collect();
        let f = judge(&made, seed, &picks);
        println!(
            "| {} | {} | {} | {} | {} |",
            seed.artist, f.places, f.fit, f.misfit, f.untrue
        );
        for (id, reason) in picks.iter().filter(|_| {
            std::env::var("FITS_SHOW")
                .map_or(seed.artist == "The White Stripes", |s| s == seed.artist)
        }) {
            let t = &made.tracks[*id as usize - 1];
            example += &format!("    {} - {} | {reason}\n", t.artist, t.title);
        }
        all.places += f.places;
        all.fit += f.fit;
        all.misfit += f.misfit;
        all.untrue += f.untrue;
    }
    println!(
        "| All | {} | {} | {} | {} |\n{example}",
        all.places, all.fit, all.misfit, all.untrue
    );
    all
}

#[test]
fn by_what_is_on_the_disk() {
    let f = table("From the disk alone", &Context::default());
    // The program of 25 December 2026 had 481 of 625 that fit, 38 that surely do not, 384 untrue reasons.
    // Not only no misfits: lists must not shrink to pass. 556 of 625 places are filled today; 85 % is the least.
    assert!(
        f.places * 100 >= 625 * 85,
        "only {} of 625 places are filled",
        f.places
    );
    assert!(f.untrue == 0 && f.misfit * 200 <= f.places && f.fit * 100 >= f.places * 88);
}

#[test]
fn with_what_is_kept_of_similar_artists() {
    let alike = include_str!("fit/kept.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once(" | "))
        .map(|(artist, names)| Alike {
            artist: artist.into(),
            names: names.split("; ").map(str::to_string).collect(),
            source: "Last.fm".into(),
        })
        .collect();
    let f = table(
        "With similar artists",
        &Context {
            alike,
            ..Context::default()
        },
    );
    assert!(f.untrue == 0 && f.misfit * 200 <= f.places && f.fit * 100 >= 25 * 25 * 90);
}
