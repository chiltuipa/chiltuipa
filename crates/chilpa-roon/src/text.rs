//! Text from a core is shown to the listener, so it is cleaned first. Zone names, track titles
//! and error words come out of JSON strings, which carry any character; a terminal reads some of
//! them as commands.

/// Characters that draw nothing or reorder what is drawn: the bidirectional controls (so a name
/// cannot reverse the text around it), zero-width marks, the line and paragraph separators,
/// the byte order mark and the tag characters.
pub fn is_format(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
        | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0001}' | '\u{e0020}'..='\u{e007f}')
}

/// The text with every escape sequence (CSI, OSC, DCS and the like, in the 7-bit and the C1
/// form) removed whole, then every control and format character dropped; tab and newline become
/// a space. A sequence that never ends takes the rest of the text with it. The result is safe to
/// print; it is not shortened, so the caller still cuts it to the width it has.
pub fn display_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        let kind = match c { '\u{1b}' => it.next(), '\u{9b}' => Some('['), '\u{9d}' => Some(']'), '\u{90}' | '\u{98}' | '\u{9e}' | '\u{9f}' => Some('P'), _ => None };
        match kind {
            Some('[') => { for n in it.by_ref() { if ('@'..='~').contains(&n) { break; } } }
            Some(']' | 'P' | 'X' | '^' | '_') => {
                while let Some(n) = it.next() {
                    if n == '\u{7}' || n == '\u{9c}' { break; }
                    if n == '\u{1b}' { if it.peek() == Some(&'\\') { it.next(); } break; }
                }
            }
            Some(_) => {}
            None if c == '\t' || c == '\n' => out.push(' '),
            None if c.is_control() || is_format(c) => {}
            None => out.push(c),
        }
    }
    out
}
