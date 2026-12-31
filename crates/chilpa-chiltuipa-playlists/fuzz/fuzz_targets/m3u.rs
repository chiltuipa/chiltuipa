#![no_main]
//! Any bytes as a playlist file: the reader must not panic, nothing with a
//! control character comes out to be shown, and no path leaves this computer.
use chilpa_chiltuipa_playlists::m3u::{asks, best, read, Place, Song};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let Ok(list) = read(bytes) else { return };
    assert!(!list.name.chars().any(char::is_control));
    for entry in &list.entries {
        assert!(!entry.shown.chars().any(char::is_control));
        if let Place::Files(ways) = &entry.place {
            assert!(ways.iter().all(|way| !way.starts_with("//") && !way.starts_with(r"\\")));
        }
        for ask in asks(entry) {
            let _ = best(&ask, entry.seconds, &[Song { title: entry.said.clone(), ..Song::default() }]);
        }
    }
});
