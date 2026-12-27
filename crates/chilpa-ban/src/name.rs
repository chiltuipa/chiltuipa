//! When two spellings are one name.
//!
//! A name is compared without its case, the accents of Latin and Greek letters, the kind of quotes
//! and dashes, extra spaces and a leading "The" (or ", The" at the end). Nothing else is guessed:
//! two names are the same as a whole or not at all, so a short name never hits a longer one.

use icu_normalizer::DecomposingNormalizer;

/// Characters that draw nothing, and controls: no part of a name.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{00AD}' | '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}')
}

fn mark(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036F}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}')
}

/// Letters whose accents are only accents. Elsewhere a mark makes another letter (Cyrillic, kana).
fn takes_accents(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, '\u{0370}'..='\u{03FF}' | '\u{0100}'..='\u{024F}')
}

/// The name as names are compared. Empty when nothing of it is left.
pub fn key(name: &str) -> String {
    let lower: String = name
        .chars()
        .filter(|c| !hidden(*c))
        .collect::<String>()
        .to_lowercase();
    let mut out = String::with_capacity(lower.len());
    let mut accents = false;
    for c in DecomposingNormalizer::new_nfkd().normalize(&lower).chars() {
        if mark(c) {
            if !accents {
                out.push(c);
            }
            continue;
        }
        accents = takes_accents(c);
        match c {
            // Letters with a stroke or two letters in one, which do not come apart by themselves.
            'ø' => out.push('o'),
            'ł' => out.push('l'),
            'đ' | 'ð' => out.push('d'),
            'ħ' => out.push('h'),
            'ı' => out.push('i'),
            'ß' => out.push_str("ss"),
            'æ' => out.push_str("ae"),
            'œ' => out.push_str("oe"),
            'ς' => out.push('σ'),
            '\u{2018}' | '\u{2019}' | '\u{201B}' | '\u{02BC}' | '\u{00B4}' | '`' => out.push('\''),
            '\u{201C}' | '\u{201D}' | '\u{201F}' => out.push('"'),
            '\u{2010}'..='\u{2015}' | '\u{2212}' => out.push('-'),
            c => out.push(c),
        }
    }
    let words = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let bare = words
        .strip_prefix("the ")
        .or_else(|| words.strip_suffix(", the"))
        .unwrap_or(&words);
    // "The The" is not "The".
    if bare == "the" {
        words
    } else {
        bare.to_string()
    }
}
