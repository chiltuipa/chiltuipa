//! Any bytes as the text of a link or a path give a link, a path or an error, never a panic, and
//! never touch the disk. An accepted link is plain ASCII without controls; `plain` leaves no hidden
//! character and no more than the limit; a launch text has no break but the ones between paths.
#![no_main]

use chilpa_chiltuipa_open::{check_link, check_path_text, launch_text, lexical, looks_like_link, plain, unquote, Target};
use libfuzzer_sys::fuzz_target;
use std::path::PathBuf;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    if let Ok(link) = check_link(&text) {
        assert!(link.is_ascii() && !link.chars().any(char::is_control) && link.len() <= 4 * chilpa_chiltuipa_open::MAX_LINK);
    }
    let _ = looks_like_link(&text);
    let _ = check_path_text(&text);
    let _ = unquote(&text, Some(std::path::Path::new("/home/x")));
    let max = usize::from(data.first().copied().unwrap_or(0)) % 64;
    let clean = plain(&text, max);
    assert!(clean.chars().count() <= max.max(1) && !clean.chars().any(|c| c.is_control() || ('\u{200b}'..='\u{200f}').contains(&c) || ('\u{202a}'..='\u{202e}').contains(&c)));
    if let Ok(Target::Paths(paths)) = lexical(&text, None) {
        assert!(!paths.is_empty());
        let launch = launch_text(&paths);
        assert!(!launch.contains('\n') && !launch.contains('\r'), "one path: no break");
        let two: Vec<PathBuf> = paths.iter().chain(paths.iter()).cloned().collect();
        assert_eq!(launch_text(&two).lines().count(), 2);
    }
});
