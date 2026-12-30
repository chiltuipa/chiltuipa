//! The line of text being typed into a setting: an address, a format, a token.
//!
//! Invariants: the bytes live in one buffer of fixed size that never grows
//! (so no reallocation leaves a copy behind), and they are overwritten when
//! the field is emptied or dropped; there is no `Clone`, and `Debug` never
//! prints the text; a control or format character is never kept.

/// The most a field holds, in bytes: what Chilpa takes for a token or a path.
pub const MAX: usize = 4096;

#[derive(Default)]
pub struct Field(Vec<u8>);

impl std::fmt::Debug for Field {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Field(hidden)")
    }
}

impl Drop for Field {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// Characters that are never text of a setting: controls, bidirectional controls, zero-width characters.
fn refused(c: char) -> bool {
    c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}' | '\u{00AD}' | '\u{061C}')
}

impl Field {
    pub fn wipe(&mut self) {
        let mut bytes = std::mem::take(&mut self.0);
        bytes.resize(bytes.capacity(), 0);
        bytes.fill(0);
        std::hint::black_box(&bytes);
    }

    /// Adds a character; one that is refused or has no room is left out.
    pub fn push(&mut self, c: char) {
        if self.0.capacity() == 0 {
            self.0 = Vec::with_capacity(MAX);
        }
        if refused(c) || self.0.len() + c.len_utf8() > MAX {
            return;
        }
        let mut one = [0u8; 4];
        self.0.extend_from_slice(c.encode_utf8(&mut one).as_bytes());
        one.fill(0);
    }

    pub fn pop(&mut self) {
        let at = self.text().char_indices().next_back().map_or(0, |(at, _)| at);
        self.0[at..].fill(0);
        self.0.truncate(at);
    }

    pub fn text(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or("")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_never_grows_never_prints_and_takes_whole_characters_away() {
        let mut field = Field::default();
        for c in "a\u{202E}\né夜".chars() {
            field.push(c);
        }
        assert_eq!(field.text(), "aé夜");
        assert_eq!(format!("{field:?}"), "Field(hidden)");
        field.pop();
        field.pop();
        assert_eq!(field.text(), "a");
        let room = field.0.capacity();
        for _ in 0..MAX * 2 {
            field.push('x');
        }
        assert_eq!((field.0.len(), field.0.capacity()), (MAX, room));
        field.wipe();
        field.pop();
        assert_eq!(field.text(), "");
    }
}
