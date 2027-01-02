//! The folder `chiltuipa-dj pairs` writes is one the blind test and `limits` can read: every clip has a partner, and both
//! songs are found in it with the records beside it.
mod common;

use chilpa_chiltuipa_dj_judge::{blind, wav, Check, Take};
use chilpa_chiltuipa_dj_stream::{pairs, LookOptions};
use common::{judge, Song};
use std::path::Path;

fn read(path: &Path) -> Take { wav::read(&std::fs::read(path).unwrap()).unwrap() }

#[test]
fn the_clips_that_are_made_can_be_judged() {
    let dir = std::env::temp_dir().join(format!("dj-judge-made-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let files: Vec<String> = [(118.0, 901), (104.0, 902)].into_iter().map(|(tempo, seed)| {
        let path = dir.join(format!("{seed}.wav"));
        std::fs::write(&path, wav::write_16(&Song::new(tempo, seed).record())).unwrap();
        path.to_str().unwrap().to_string()
    }).collect();
    let folder = dir.join("blind");
    let made = pairs::make(&files, &folder, &LookOptions::default()).unwrap();
    assert_eq!(made.made, ["01"], "{:?}", made.left_out);

    let (found, alone) = blind::pairs(&folder).unwrap();
    assert!(found.len() == 1 && alone.is_empty(), "{found:?} {alone:?}");
    let [old, new] = ["old", "new"].map(|w| read(&folder.join(format!("01.{w}.wav"))));
    let ours = judge(&read(&found[0].ours), &old, &new, None).unwrap();
    let plain = judge(&read(&found[0].plain), &old, &new, None).unwrap();
    println!("ours\n{ours}\nplain\n{plain}");
    assert!(ours.line(Check::Hole).unwrap().passed(), "{ours}");
    // Ten seconds of two songs with a bass each, and nothing done about it.
    assert!(plain.failed().contains(&Check::Bass), "{plain}");
    assert!(plain.line(Check::Hole).unwrap().passed() && plain.line(Check::Click).unwrap().passed(), "{plain}");
    let _ = std::fs::remove_dir_all(&dir);
}
