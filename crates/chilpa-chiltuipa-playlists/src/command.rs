//! The playlist words of the command line.
//!
//! ```text
//! playlists [WORDS]          open the list of playlists, narrowed to the names that hold the words
//! playlist new NAME          make an empty playlist (also: create)
//! playlist rename NAME       rename the open or selected playlist
//! playlist add [TEXT]        choose a playlist for the selected track or record
//! playlist play              play the open or selected playlist
//! playlist delete            delete the open or selected playlist, after a question
//! playlist queue             add the open or selected smart playlist to the queue
//! playlist freeze            keep the open or selected smart playlist as a playlist (also: save)
//! playlist doubles           mark the songs that stand in the open playlist more than once
//! playlist gone              list and mark the songs of the open playlist whose files are gone
//! playlist sort              keep the order that is shown as the open playlist's own
//! playlist merge NAME        add the songs of another playlist to the open one
//! playlist split NAME        move the marked songs, or those from the cursor on, into a new playlist
//! playlist import FILE       make a playlist from a playlist file (M3U, M3U8), or from each one in a folder;
//!                            `import!` brings the playlist of that name up to date instead
//! playlist export FILE       write the open or selected playlist to a file; `export!` also over a file that is there
//! ```
//!
//! Invariants: `parse` never panics on any text; a line whose first word is
//! not `playlist` or `playlists` is `Ok(None)` so that the caller can go on to
//! the next owner of the line; every name that comes out went through
//! [`clean`].

use crate::name::{clean, NameError};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    List,
    /// The list narrowed to the names that hold these words (control characters left out).
    Find(String),
    New(String),
    /// Rename the open or selected playlist.
    Rename(String),
    /// A smart playlist made from library query rules.
    NewSmart { name: String, rules: String },
    /// The text the picker starts with.
    Add(String),
    Play,
    /// A smart playlist put at the end of the queue.
    Queue,
    /// A smart playlist kept as a playlist of its own, as it is now.
    Freeze,
    Delete,
    /// Mark what stands in the open playlist twice.
    Doubles,
    /// List and mark what is gone from the disk.
    Gone,
    /// Keep the order shown as the playlist's own.
    Sort,
    /// Add the songs of the playlist with this name.
    Merge(String),
    /// Move songs into a new playlist with this name.
    Split(String),
    /// The playlist file as typed, and whether the playlist of its name is brought up to date instead of a new one made.
    Import { file: String, again: bool },
    /// The file as typed, and whether it is written also where a plain `export` asks to be sure.
    Export { file: String, anyway: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandError {
    Name(NameError),
    /// The word after `playlist` is not one of ours.
    Unknown,
    /// A word that takes nothing was given something.
    NoArgument,
    /// Smart playlist rules were asked for with `--rules` and left empty.
    NoRules,
    /// `import` or `export` without a file.
    NoFile,
}

impl fmt::Display for CommandError {
    /// The English msgids; the caller translates.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommandError::Name(why) => why.fmt(f),
            CommandError::Unknown => f.write_str("playlist: new NAME, rename NAME, add, play, queue, freeze, delete, doubles, gone, sort, merge NAME, split NAME, import FILE, export FILE, or playlists to list them"),
            CommandError::NoArgument => f.write_str("That playlist word takes no argument"),
            CommandError::NoRules => f.write_str("Write rules for the smart playlist"),
            CommandError::NoFile => f.write_str("Name a playlist file, for example :playlist import ~/mix.m3u8"),
        }
    }
}

impl std::error::Error for CommandError {}

impl From<NameError> for CommandError {
    fn from(why: NameError) -> Self {
        CommandError::Name(why)
    }
}

/// The words typed to narrow the list: one space between them, no control or invisible character.
pub fn words(text: &str) -> String {
    text.chars().filter(|c| !c.is_control() && !crate::name::is_invisible(*c)).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(crate::name::MAX_NAME).collect()
}

/// Splits `argument` into a playlist name and optional smart playlist rules:
/// - `"NAME" RULES` or `'NAME' RULES` (or `"NAME" --rules RULES`)
/// - `NAME --rules RULES`
/// - `WORD RULES` where `RULES` begins with a library query filter token (contains `:` or starts with `(`, `-`, `"`).
fn parse_new(argument: &str) -> Result<Command, CommandError> {
    let argument = argument.trim();
    if let Some(quote) = argument.chars().next().filter(|c| *c == '"' || *c == '\'') {
        if let Some(end) = argument[quote.len_utf8()..].find(quote) {
            let raw_name = &argument[quote.len_utf8()..quote.len_utf8() + end];
            let after = argument[quote.len_utf8() + end + quote.len_utf8()..].trim();
            if after.is_empty() {
                return Ok(Command::New(clean(raw_name)?));
            }
            let rules = if let Some(r) = after.strip_prefix("--rules") {
                let r = r.trim();
                if r.is_empty() {
                    return Err(CommandError::NoRules);
                }
                r
            } else {
                after
            };
            return Ok(Command::NewSmart { name: clean(raw_name)?, rules: rules.to_string() });
        }
    }
    if let Some((before, after)) = argument.split_once("--rules") {
        let rules = after.trim();
        if rules.is_empty() {
            return Err(CommandError::NoRules);
        }
        return Ok(Command::NewSmart { name: clean(before)?, rules: rules.to_string() });
    }
    if let Some((first, after)) = argument.split_once(char::is_whitespace) {
        let rules = after.trim();
        let first_rule = rules.split_whitespace().next().unwrap_or_default();
        if first_rule.contains(':') || first_rule.starts_with(['(', '-', '"']) {
            return Ok(Command::NewSmart { name: clean(first)?, rules: rules.to_string() });
        }
    }
    Ok(Command::New(clean(argument)?))
}

/// What the typed line (without its colon) asks of the playlists. `Ok(None)`
/// when the line is not about playlists.
pub fn parse(typed: &str) -> Result<Option<Command>, CommandError> {
    let typed = typed.trim();
    let (word, rest) = typed.split_once(char::is_whitespace).map_or((typed, ""), |(word, rest)| (word, rest.trim()));
    match word {
        "playlists" if rest.is_empty() => Ok(Some(Command::List)),
        "playlists" => match words(rest) {
            found if found.is_empty() => Ok(Some(Command::List)),
            found => Ok(Some(Command::Find(found))),
        },
        "playlist" => {
            let (verb, argument) = rest.split_once(char::is_whitespace).map_or((rest, ""), |(verb, argument)| (verb, argument.trim()));
            match verb {
                "" | "list" if argument.is_empty() => Ok(Some(Command::List)),
                "new" | "create" => Ok(Some(parse_new(argument)?)),
                "rename" => Ok(Some(Command::Rename(clean(argument)?))),
                "add" => Ok(Some(Command::Add(argument.chars().filter(|c| !c.is_control()).collect()))),
                "play" if argument.is_empty() => Ok(Some(Command::Play)),
                "delete" | "remove" if argument.is_empty() => Ok(Some(Command::Delete)),
                "queue" if argument.is_empty() => Ok(Some(Command::Queue)),
                "freeze" | "save" if argument.is_empty() => Ok(Some(Command::Freeze)),
                "doubles" if argument.is_empty() => Ok(Some(Command::Doubles)),
                "gone" if argument.is_empty() => Ok(Some(Command::Gone)),
                "sort" if argument.is_empty() => Ok(Some(Command::Sort)),
                "merge" => Ok(Some(Command::Merge(clean(argument)?))),
                "split" => Ok(Some(Command::Split(clean(argument)?))),
                "import" | "import!" | "export" | "export!" if argument.is_empty() => Err(CommandError::NoFile),
                "import" | "import!" => Ok(Some(Command::Import { file: argument.to_string(), again: verb.ends_with('!') })),
                "export" | "export!" => Ok(Some(Command::Export { file: argument.to_string(), anyway: verb.ends_with('!') })),
                "play" | "delete" | "remove" | "list" | "queue" | "freeze" | "save" | "doubles" | "gone" | "sort" => Err(CommandError::NoArgument),
                _ => Err(CommandError::Unknown),
            }
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words() {
        assert_eq!(parse("playlists"), Ok(Some(Command::List)));
        assert_eq!(parse("playlist"), Ok(Some(Command::List)));
        assert_eq!(parse("playlist new  Late night "), Ok(Some(Command::New("Late night".into()))));
        assert_eq!(parse("playlist rename  Evening "), Ok(Some(Command::Rename("Evening".into()))));
        assert_eq!(parse("playlist rename"), Err(CommandError::Name(NameError::Empty)));
        assert_eq!(parse("playlist add jazz"), Ok(Some(Command::Add("jazz".into()))));
        assert_eq!(parse("playlist add"), Ok(Some(Command::Add(String::new()))));
        assert_eq!(parse("playlist play"), Ok(Some(Command::Play)));
        assert_eq!(parse("playlist delete"), Ok(Some(Command::Delete)));
        assert_eq!(parse("playlist queue"), Ok(Some(Command::Queue)));
        assert_eq!(parse("playlist freeze"), Ok(Some(Command::Freeze)));
        assert_eq!(parse("playlist save"), Ok(Some(Command::Freeze)));
        assert_eq!(parse("playlist queue now"), Err(CommandError::NoArgument));
        assert_eq!(parse("playlist doubles"), Ok(Some(Command::Doubles)));
        assert_eq!(parse("playlist gone"), Ok(Some(Command::Gone)));
        assert_eq!(parse("playlist sort "), Ok(Some(Command::Sort)));
        assert_eq!(parse("playlist sort title"), Err(CommandError::NoArgument));
        assert_eq!(parse("playlist merge  Late night "), Ok(Some(Command::Merge("Late night".into()))));
        assert_eq!(parse("playlist merge"), Err(CommandError::Name(NameError::Empty)));
        assert_eq!(parse("playlist split Part two"), Ok(Some(Command::Split("Part two".into()))));
        assert_eq!(parse("playlist split"), Err(CommandError::Name(NameError::Empty)));
        assert_eq!(parse("playlist import  ~/My lists/a.m3u8 "), Ok(Some(Command::Import { file: "~/My lists/a.m3u8".into(), again: false })));
        assert_eq!(parse("playlist import! a.m3u"), Ok(Some(Command::Import { file: "a.m3u".into(), again: true })));
        assert_eq!(parse("playlist import!"), Err(CommandError::NoFile));
        assert_eq!(parse("playlist export a.m3u"), Ok(Some(Command::Export { file: "a.m3u".into(), anyway: false })));
        assert_eq!(parse("playlist export! a.m3u"), Ok(Some(Command::Export { file: "a.m3u".into(), anyway: true })));
        assert_eq!(parse("playlist import"), Err(CommandError::NoFile));
        assert_eq!(parse("playlist export! "), Err(CommandError::NoFile));
        assert_eq!(parse("seek 20"), Ok(None));
        assert_eq!(parse("playlist new"), Err(CommandError::Name(NameError::Empty)));
        assert_eq!(parse("playlist delete all"), Err(CommandError::NoArgument));
        assert_eq!(parse("playlist burn"), Err(CommandError::Unknown));
        assert_eq!(parse("playlists lo fi"), Ok(Some(Command::Find("lo fi".into()))));
        assert_eq!(parse("playlists  Lo\u{7}-Fi \u{1b}"), Ok(Some(Command::Find("Lo-Fi".into()))), "no control character gets in");
        assert_eq!(parse("playlists \u{7}"), Ok(Some(Command::List)));
        assert_eq!(
            parse("playlist new \"90s alt rock\" genre:\"alternative rock\" year:1990..1999"),
            Ok(Some(Command::NewSmart { name: "90s alt rock".into(), rules: "genre:\"alternative rock\" year:1990..1999".into() }))
        );
        assert_eq!(
            parse("playlist new Jazz --rules genre:jazz"),
            Ok(Some(Command::NewSmart { name: "Jazz".into(), rules: "genre:jazz".into() }))
        );
        assert_eq!(
            parse("playlist new Nineties year:1990..1999"),
            Ok(Some(Command::NewSmart { name: "Nineties".into(), rules: "year:1990..1999".into() }))
        );
        assert_eq!(parse("playlist new \"Late night\""), Ok(Some(Command::New("Late night".into()))));
        assert_eq!(parse("playlist new Jazz --rules "), Err(CommandError::NoRules));
    }
}
