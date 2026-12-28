//! Any bytes as the answer about a track or an album give a part or an error, and the rows of any
//! two parts keep the rule for headings; wrapping never loses a word.
#![no_main]

use chilpa_chiltuipa_info::{parse, rows, wrap, wrap_rows, Path};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&width, rest)) = data.split_first() else { return };
    let text = String::from_utf8_lossy(rest);
    let part = parse(&text).unwrap_or_default();
    for (key, said) in wrap_rows(&rows(&part, &part, &Path::default()), usize::from(width)) {
        assert!(!(key.is_empty() && (said.contains(':') || said.contains("  "))));
    }
    let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    assert_eq!(words(&wrap(&text, usize::from(width)).join(" ")), words(&text));
});
