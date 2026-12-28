//! Any bytes as the lyrics answer give a page or an error; its rows keep the heading rule and
//! the sung line is always inside the rows.
#![no_main]

use chilpa_chiltuipa_lyricview::{parse, rows, MAX_LINES, MAX_ROWS};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&at, rest)) = data.split_first() else { return };
    let text = String::from_utf8_lossy(rest);
    let page = parse(&text).unwrap_or_default();
    let out = rows(&page, i32::from(at) - 2);
    for (key, said) in &out.rows {
        assert!(!(key.is_empty() && (said.contains(':') || said.contains("  "))));
    }
    assert!(out.focus < out.rows.len().max(1));
    assert!(out.rows.len() <= MAX_ROWS);
    assert!(page.lines.len() <= MAX_LINES);
});
