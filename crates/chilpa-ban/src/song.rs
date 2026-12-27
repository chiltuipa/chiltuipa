//! Who a song says it is by: its credit and the guests it states.
//!
//! "A & B" is two artists as often as it is one band, and the text does not say which (Chilpa's library has the
//! same rule). So a credit is taken apart only where it is certain: at "feat." and its like and at a semicolon.

/// What stands between the artist of a song and a guest on it.
const GUEST: &[&str] = &["feat.", "feat", "ft.", "ft", "featuring"];

/// The text before and behind the first word that names guests; "(feat. X)" loses its brackets.
fn cut(text: &str) -> (String, Option<String>) {
    let mut at = 0;
    for word in text.split_inclusive(char::is_whitespace) {
        let bare = word.trim().trim_start_matches(['(', '[']);
        // The first word is the artist, whatever it says.
        if at > 0 && GUEST.iter().any(|g| g.eq_ignore_ascii_case(bare)) {
            let guests = text[at + word.len()..]
                .trim()
                .trim_end_matches([')', ']'])
                .trim();
            return (
                text[..at].trim().to_string(),
                (!guests.is_empty()).then(|| guests.to_string()),
            );
        }
        at += word.len();
    }
    (text.trim().to_string(), None)
}

/// Guests as they are listed: "X, Y & Z" is a list, "X & Y" alone may be one name.
fn listed(text: &str) -> Vec<String> {
    let mut names = vec![text.to_string()];
    if text.contains([',', ';']) {
        for part in text.split([',', ';']) {
            names.push(part.trim().to_string());
            for joint in [" & ", " and "] {
                names.extend(
                    part.split(joint)
                        .skip(usize::from(!part.contains(joint)))
                        .map(|p| p.trim().to_string()),
                );
            }
        }
    }
    names
}

/// Whether a text could state a guest.
pub(crate) fn has_guest_word(text: &str) -> bool {
    text.split_whitespace().skip(1).any(|word| {
        GUEST
            .iter()
            .any(|g| g.eq_ignore_ascii_case(word.trim_start_matches(['(', '['])))
    })
}

/// Every name the credit and the title state: the whole credit, its artist, the parts of it at a semicolon, the guests.
pub(crate) fn stated(credit: &str, title: &str) -> Vec<String> {
    let (main, guests) = cut(credit);
    let mut names = vec![credit.trim().to_string(), main.clone()];
    names.extend(main.split(';').map(|part| part.trim().to_string()));
    for text in guests.into_iter().chain(cut(title).1) {
        names.extend(listed(&text));
    }
    names
}
