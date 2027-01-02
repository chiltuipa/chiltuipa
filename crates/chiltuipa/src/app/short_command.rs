//! A shortened command (#315): `:det` runs `:detach` when no other command begins so.
//!
//! Invariants: a word that is a command as typed always runs as typed (`:q`, `:set`); only the first word of
//! a line is lengthened, and only when it stands alone; `:det` runs `:detach` on one Enter (it closes only the
//! window, the music plays on); a command that ends the program, blocks or removes something, starts or
//! replaces what plays (swarm, mix, infinite) or toggles a stored thing (like, mouse, strictban) is completed in
//! the line and runs with the next Enter; nothing is run when several begin so.

/// Words that are never run from a shortened form: the line is completed and a second Enter runs it. A new command
/// is on this list or on the test's list of harmless ones (`tests/short_commands.rs`), or that test fails.
const CAUTIOUS: &[&str] = &["block", "unblock", "tabclose", "restart", "qa", "qall", "wqa", "xa", "quit", "swarm", "mix", "infinite", "like", "add", "open", "output", "start", "source", "icons", "discover", "skipsilent", "sleep", "strictban", "stopafter", "mouse", "keyline", "theme", "mute", "filter"];

/// What a typed first word is, among the words the line offers.
#[derive(Debug, PartialEq, Eq)]
pub enum Short {
    /// Not a short form: run the line as it is.
    As,
    /// Only this one begins so.
    One(String),
    /// These begin so (in the order offered), and none is the word typed.
    Several(Vec<String>),
}

/// The first words of `choices` (what Tab offers for the typed text) that `typed` is the beginning of.
pub fn expand(typed: &str, choices: &[String]) -> Short {
    let typed = typed.trim();
    if typed.is_empty() || typed.contains(char::is_whitespace) {
        return Short::As;
    }
    let mut words: Vec<String> = Vec::new();
    for choice in choices {
        let word = choice.split_whitespace().next().unwrap_or_default().trim_start_matches(':');
        if !word.is_empty() && !words.iter().any(|w| w == word) {
            words.push(word.to_string());
        }
    }
    if words.iter().any(|w| w == typed) {
        return Short::As;
    }
    let mut fits: Vec<String> = words.into_iter().filter(|w| w.starts_with(typed)).collect();
    match fits.len() {
        0 => Short::As,
        1 => Short::One(fits.remove(0)),
        _ => Short::Several(fits),
    }
}

/// Whether a command may not run from a shortened form.
pub fn cautious(word: &str) -> bool {
    CAUTIOUS.contains(&word)
}

/// The place of the desktop that this window does not keep: where the playing song was started from.
const NOT_A_PLACE_HERE: &str = "go source";
/// Chilpa offers this many words at most, the first ones in the alphabet.
const OFFERED: usize = 20;

/// What Chilpa offers for the typed text, without the place that is not here and the settings of Moods, which `:set`
/// refuses (`services::refused`). In a full list that place has pushed
/// one word out (`queue`, on the empty line): the next word in the alphabet comes back for it.
pub(super) fn chilpa_choices(api: &mut chilpa_api::Chilpa, typed: &str) -> Vec<String> {
    let mut ask = |text: &str| serde_json::from_str::<Vec<String>>(&api.command_complete_json(text)).unwrap_or_default();
    let mut choices = ask(typed);
    let given = choices.len();
    choices.retain(|c| c != NOT_A_PLACE_HERE);
    if given == OFFERED && choices.len() < given {
        let last = choices.last().cloned().unwrap_or_default();
        let first = last.chars().next().unwrap_or('a');
        let next = (first..='z').find_map(|letter| ask(&letter.to_string()).into_iter().find(|c| *c > last && c != NOT_A_PLACE_HERE));
        choices.extend(next);
    }
    choices.retain(|c| !c.strip_prefix("set ").is_some_and(|key| key.starts_with(crate::overlay::MOODS)));
    choices
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offered(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn a_table_of_typed_words_and_what_they_come_to() {
        let all = offered(&["detach", "description", "discover on", "discover off", "q", "quit", "qa", "set", "settings", "theme dark", "theme light", "tabclose", "block genre "]);
        let table: [(&str, Short); 16] = [
            ("det", Short::One("detach".into())),
            ("deta", Short::One("detach".into())),
            ("de", Short::Several(offered(&["detach", "description"]))),
            ("detach", Short::As),
            ("disc", Short::One("discover".into())),
            ("q", Short::As),
            ("qu", Short::One("quit".into())),
            ("set", Short::As),
            ("se", Short::Several(offered(&["set", "settings"]))),
            ("th", Short::One("theme".into())),
            ("theme", Short::As),
            ("tab", Short::One("tabclose".into())),
            ("bl", Short::One("block".into())),
            ("zzz", Short::As),
            ("", Short::As),
            ("theme d", Short::As),
        ];
        for (typed, want) in table {
            assert_eq!(expand(typed, &all), want, "{typed}");
        }
    }

    #[test]
    fn what_ends_blocks_removes_replaces_the_music_or_toggles_a_stored_thing_is_never_run_from_a_short_form() {
        for word in ["block", "unblock", "tabclose", "restart", "qa", "quit", "swarm", "mix", "infinite", "like"] {
            assert!(cautious(word), "{word}");
        }
        for word in ["detach", "outputs", "queue"] {
            assert!(!cautious(word), "{word}");
        }
    }

    #[test]
    fn a_name_added_later_does_not_change_what_an_exact_word_does() {
        let before = offered(&["detach"]);
        let after = offered(&["detach", "detail"]);
        assert_eq!(expand("det", &before), Short::One("detach".into()));
        assert_eq!(expand("det", &after), Short::Several(offered(&["detach", "detail"])), "the choices are shown, nothing runs");
        assert_eq!(expand("detach", &after), Short::As);
    }
}
