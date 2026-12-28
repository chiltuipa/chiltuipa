#![no_main]
//! Any text typed after the colon: the parser must not panic, and every name
//! that comes out must be one `clean` accepts, unchanged.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| {
    if let Ok(Some(chilpa_chiltuipa_playlists::Command::New(name))) = chilpa_chiltuipa_playlists::parse(text) {
        assert_eq!(chilpa_chiltuipa_playlists::clean(&name), Ok(name.clone()));
    }
    let mut picker = chilpa_chiltuipa_playlists::Picker::new(Vec::new(), text);
    let _ = picker.rows();
    picker.down();
    let _ = picker.choice();
});
