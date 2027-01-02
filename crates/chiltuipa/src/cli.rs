//! The command line, described once: the table below makes `--help`, the
//! manual page (`--man`) and the completion for bash, zsh and fish
//! (`--completion SHELL`), so none of them can name an option the program
//! does not have. `tests/manual.rs` checks the table against `main.rs`.
//!
//! The keys of the window are not here: the facade owns them and `?` shows
//! them as they are now, so the manual page points there and cannot go stale.
//! Words after the options (a file or a folder to open) are not in the
//! table; the completion offers files for them.

/// What follows an option.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Takes {
    Nothing,
    /// Free text, named for the help.
    Word(&'static str),
    /// A folder.
    Folder(&'static str),
    /// A file.
    File(&'static str),
    /// One of a fixed list.
    Choice(&'static str, &'static [&'static str]),
}

pub struct Opt {
    pub long: &'static str,
    pub short: Option<char>,
    pub takes: Takes,
    pub help: &'static str,
}

pub const ART: &[&str] = &["auto", "kitty", "iterm", "sixel", "cells", "off"];
pub const READER: &[&str] = &["auto", "on", "off"];
pub const SHELLS: &[&str] = &["bash", "zsh", "fish"];
pub const LANGUAGES: &[&str] = &["de", "en", "es", "fr", "ja", "ko", "nl", "pt", "ru", "zh_TW"];

const fn keep_playing_help(linux: bool) -> &'static str {
    if linux {
        "the music goes on when the window closes, also when its terminal is closed"
    } else {
        "not available on this system yet: says so and the music stops when the window closes"
    }
}

const fn screen_reader_help(linux: bool) -> &'static str {
    if linux {
        "auto, on or off; say on over ssh and on a text console, where no desktop reports one"
    } else {
        "auto, on or off; automatic detection is not available on this system yet, so start with on"
    }
}

const fn screen_reader_intro(linux: bool) -> &'static str {
    if linux {
        "With a screen reader: chiltuipa turns its screen reader mode on by itself when the desktop reports one.\n\
        Over ssh or on a text console start it with --screen-reader on (or set CHILTUIPA_SCREEN_READER=on)."
    } else {
        "With a screen reader: chiltuipa cannot tell whether a screen reader runs on this system yet.\n\
        Start it with --screen-reader on (or set CHILTUIPA_SCREEN_READER=on)."
    }
}

const fn man_screen_reader(linux: bool) -> &'static str {
    if linux {
        ".PP\nThe screen reader mode turns itself on when the desktop reports a screen reader. Over ssh or on a text console start it with \\fB\\-\\-screen\\-reader on\\fR or set CHILTUIPA_SCREEN_READER=on.\n\
         .PP\n\\fB:q\\fR, \\fB:wq\\fR, \\fB:x\\fR and \\fBZZ\\fR close this window and leave chiltuipa running in the background with the music (when nothing plays, no music server is being read and no other window is open, everything ends; \\fBquit_stops_music = on\\fR in \\fI$XDG_CONFIG_HOME/chiltuipa/config\\fR makes \\fB:q\\fR end everything again). \\fB:qa\\fR, \\fBCtrl+Q\\fR and \\fBCtrl+C\\fR twice end everything: music, player and all windows. \\fB:detach\\fR (\\fB:headless\\fR) closes this window and leaves a playing or paused player waiting. \\fBchiltuipa player \\-\\-status\\fR says whether a player runs and what it plays; \\fBchiltuipa player \\-\\-stop\\fR ends it.\n"
    } else {
        ".PP\nAutomatic screen reader detection is not available on this system yet. Start chiltuipa with \\fB\\-\\-screen\\-reader on\\fR or set CHILTUIPA_SCREEN_READER=on.\n\
         .PP\nMusic without a window (\\fB\\-\\-keep\\-playing\\fR, \\fB:detach\\fR, \\fBchiltuipa player\\fR) is not available on this system yet: these and \\fB:q\\fR while playing say so and the music stops when the window closes.\n"
    }
}

const KEEP_PLAYING_HELP: &str = keep_playing_help(cfg!(target_os = "linux"));
const SCREEN_READER_HELP: &str = screen_reader_help(cfg!(target_os = "linux"));

pub const OPTIONS: &[Opt] = &[
    Opt { long: "add", short: None, takes: Takes::Folder("FOLDER"), help: "add a folder to the library and read it" },
    Opt { long: "play", short: None, takes: Takes::Word("WORDS"), help: "play this kind of music without end: a genre, decade, artist, album or song, for example \"90s alt rock\"" },
    Opt { long: "swarm", short: None, takes: Takes::Word("WORDS"), help: "start a Song Swarm without end from the song, album or artist the words name, else from the best matching song, for example \"ball and biscuit\"" },
    Opt { long: "radio", short: None, takes: Takes::Word("ADDRESS"), help: "play a radio station from its address (http, https, .m3u or .pls)" },
    Opt { long: "import-playlist", short: None, takes: Takes::File("FILE..."), help: "make a playlist from a playlist file (.m3u, .m3u8) or from each one in a folder, name the songs that were not found, and leave" },
    Opt { long: "output", short: None, takes: Takes::Word("ID"), help: "play to this output or named device from now on" },
    Opt { long: "outputs", short: None, takes: Takes::Nothing, help: "list the outputs and leave" },
    Opt { long: "art", short: None, takes: Takes::Choice("HOW", ART), help: "auto, kitty, iterm, sixel, cells or off" },
    Opt { long: "screen-reader", short: None, takes: Takes::Choice("HOW", READER), help: SCREEN_READER_HELP },
    Opt { long: "language", short: None, takes: Takes::Choice("CODE", LANGUAGES), help: "speak this language for this run only (nothing saved)" },
    Opt { long: "upgrade-library", short: None, takes: Takes::Nothing, help: "upgrade an older library (asks first), then end: start chiltuipa again" },
    Opt { long: "keep-playing", short: None, takes: Takes::Nothing, help: KEEP_PLAYING_HELP },
    Opt { long: "headless", short: None, takes: Takes::Nothing, help: "start in the background without opening a window" },
    Opt { long: "no-mouse", short: None, takes: Takes::Nothing, help: "leave the mouse to the terminal in this run (also :mouse off)" },
    Opt { long: "probe", short: None, takes: Takes::Nothing, help: "say what the terminal can show and leave" },
    Opt { long: "check-theme", short: None, takes: Takes::File("FILE"), help: "check a theme file, print its contrast report and leave" },
    Opt { long: "log", short: None, takes: Takes::File("FILE"), help: "where log messages go" },
    Opt { long: "man", short: None, takes: Takes::Nothing, help: "print the manual page (roff) and leave" },
    Opt { long: "completion", short: None, takes: Takes::Choice("SHELL", SHELLS), help: "print the completion for bash, zsh or fish and leave" },
    Opt { long: "help", short: Some('h'), takes: Takes::Nothing, help: "show this text and leave" },
    Opt { long: "version", short: None, takes: Takes::Nothing, help: "print the version and the commit it was built from" },
];

/// What follows the options.
const WORDS: &str = "FILE-OR-FOLDER...";
const WORDS_HELP: &str = "play files or folders without adding them (or one https music link); -- before them keeps a name that looks like an option a file";

fn option_help(o: &Opt, linux: bool) -> &'static str {
    match o.long {
        "keep-playing" => keep_playing_help(linux),
        "screen-reader" => screen_reader_help(linux),
        _ => o.help,
    }
}

fn metavar(takes: Takes) -> Option<&'static str> {
    match takes {
        Takes::Nothing => None,
        Takes::Word(m) | Takes::Folder(m) | Takes::File(m) | Takes::Choice(m, _) => Some(m),
    }
}

/// The text of `--help`.
pub fn help() -> String {
    help_for(cfg!(target_os = "linux"))
}

/// The text of `--help` for Linux or another system.
pub fn help_for(linux: bool) -> String {
    let left = |o: &Opt| match metavar(o.takes) {
        Some(m) => format!("--{} {m}", o.long),
        None => format!("--{}", o.long),
    };
    let width = OPTIONS.iter().map(|o| left(o).len()).max().unwrap_or(0) + 2;
    let mut text = format!(
        "A music player for your terminal.\n\n\
         No music yet? Four ways to begin:\n\
           a  add a folder of music          chiltuipa --add FOLDER\n\
           s  connect a music server         :servers\n\
           p  add a service or another plugin  :plugins\n\
           r  play a radio                   :radio\n\n\
         {}\n\n  {WORDS}  {WORDS_HELP}\n",
        screen_reader_intro(linux)
    );
    for o in OPTIONS {
        text.push_str(&format!("  {:width$}{}\n", left(o), option_help(o, linux)));
    }
    if linux {
        text.push_str(
            "\n  headless [--play WORDS | --swarm WORDS | --radio URL | FILE...] [--output NAME] | --stop\n\
             \x20                 start in the background and play, or end the player with --stop\n\
             \x20 status [--json | --format FMT] [--watch]\n\
             \x20                 print what plays now, or follow changes with --watch\n\
             \x20 toggle | next | previous\n\
             \x20                 play/pause, next track, or previous track on the running player\n\
             \x20 seek [+|-]TIME  seek to TIME or by +N / -N (seconds or m:ss)\n\
             \x20 volume [+|-]N   set volume (0..100) or change by +N / -N\n\
             \x20 queue add FILE...  put files or folders at the end of the queue\n\
             \x20 swarm [WORDS]   start a Song Swarm on the running player\n\
             \x20 playlist new NAME --rules '...' [--play] [--output NAME]\n\
             \x20                 make a smart playlist from rules and optionally start playing it\n\
             \x20 player          play without a window\n\
             \x20 player --status say whether a player runs and what it plays\n\
             \x20 player --stop   end the music that plays in the background\n\n\
             :q, :wq, :x and ZZ close this window and leave chiltuipa running in the background with the music (when nothing plays, no music server is being read and no other window is open, everything ends; quit_stops_music = on makes :q end everything again).\n\
             :qa, Ctrl+Q and Ctrl+C twice end everything (music, player, all windows). :detach leaves even paused music waiting.\n\
             While music plays in the background, chiltuipa opens a window on it.\n\
             In the window, ? shows the keys and : opens the command line.\n\
             Manual: man chiltuipa",
        );
    } else {
        text.push_str("\n  player          not available on this system yet: says so and the music stops when the window closes\n  player --status not available on this system yet: says so\n  player --stop   not available on this system yet: says so\n\nMusic without a window (--keep-playing, :detach, chiltuipa player) is not available on this system yet: these and :q while playing say so and everything ends.\nIn the window, ? shows the keys and : opens the command line.\nManual: man chiltuipa");
    }
    text
}

/// Roff text: backslash and a leading dot or quote would be read as markup.
fn roff(s: &str) -> String {
    let s = s.replace('\\', "\\e").replace('-', "\\-");
    if s.starts_with('.') || s.starts_with('\'') { format!("\\&{s}") } else { s }
}

/// The manual page, in plain man macros: headings, paragraphs and tagged
/// paragraphs only, no tables and no pictures, so a screen reader reads it
/// in order.
pub fn man(version: &str) -> String {
    man_for(version, cfg!(target_os = "linux"))
}

/// The manual page for Linux or another system.
pub fn man_for(version: &str, linux: bool) -> String {
    let mut page = format!(
        ".TH CHILTUIPA 1 \"\" \"chiltuipa {}\" \"User Commands\"\n\
         .SH NAME\nchiltuipa \\- a music player for your terminal\n\
         .SH SYNOPSIS\n.B chiltuipa\n[\\fIOPTION\\fR]...\n[\\fIFILE-OR-FOLDER\\fR...]\n\
         .SH DESCRIPTION\n\
         .B chiltuipa\nis a music player for your terminal: library, search, queue and playback in a terminal window. \
         It is an independent project, not part of Chilpa, and runs on its own; if Chilpa is installed, it can use that library and settings.\n\
         .PP\nIn the window, \\fB?\\fR shows the keys as they are now and \\fB:\\fR opens the command line. \
         The keys \\fBh\\fR, \\fBj\\fR, \\fBk\\fR and \\fBl\\fR are the arrow keys. \
         \\fB:icons on\\fR and \\fB:icons off\\fR turn the signs in tabs, headings and search results on or off (kept as \\fBicons = on | off\\fR in the config file; off automatically on the Linux console, TERM=dumb, xterm, NO_COLOR and with a screen reader). \
         Every page names the way to leave on its bottom line. The cursor stays on the selected row, so a screen reader reads the row that is selected.\n\
         {}\
         .SH PLAYING WORDS\nWith \\fB\\-\\-play\\fR the words are matched against the library: decades (like \"90s\" or \"1990s\") and years (like \"1994\") filter by release year, genres and aliases (like \"alt rock\" or \"hip hop\") match genres, and remaining words narrow by artist, album or title. \
         For example, \"90s alt rock\" plays Alternative Rock from the 1990s. \
         One line says what was understood and how much there is, and the words are kept as a smart playlist (the same words use the same one). \
         It plays without end and stays on the theme: every song once in a mixed order, then a new order; music added later joins. Your blacklist counts. \
         Exactly one song, album or artist starts a Song Swarm from it; several meanings are asked; when nothing fits, the nearest genres are named and nothing starts. \\fB\\-\\-swarm\\fR WORDS always starts a Song Swarm without end, from the one song, album or artist the words name, else from the best matching song (title and artist typed together, in any order, count); nothing fits: nothing starts. \\fB\\-\\-play\\fR and \\fB\\-\\-swarm\\fR together are refused. \
         A playlist whose name is the words plays alone; playlists whose names hold all the words join the theme, each song once. Fewer than fifteen songs of the words are played once and a Song Swarm from one of them goes on without end, and the line says so. When a genre and words fit separately and no song has both, the words alone play, never the whole genre, and the line says so. Inside the window the same is \\fB:play\\fR WORDS.\n\
         .SH SHELL COMMANDS\n\
         When music plays in the background (or should start there without a window), shell commands speak to the player directly. \
         If you have a file named after one of these commands, pass \\fB\\-\\-\\fR before it so chiltuipa opens the file instead.\n\
         .TP\n\\fBchiltuipa headless\\fR [\\fB\\-\\-play\\fR \\fIWORDS\\fR | \\fB\\-\\-swarm\\fR \\fIWORDS\\fR | \\fB\\-\\-radio\\fR \\fIURL\\fR | \\fIFILE\\fR...] [\\fB\\-\\-output\\fR \\fINAME\\fR]\n\
         Start the player in the background without a window, switch to a named local or network speaker if given, and start playing. \\fBchiltuipa \\-\\-headless\\fR is the same; \\fBchiltuipa headless \\-\\-stop\\fR stops the running player.\n\
         .TP\n\\fBchiltuipa status\\fR [\\fB\\-\\-json\\fR | \\fB\\-\\-format\\fR \\fIFMT\\fR] [\\fB\\-\\-watch\\fR]\n\
         Print what plays now, formatted as text, JSON, or a template using {{state}}, {{title}}, {{artist}}, {{album}}, {{station}}, {{position}}, {{duration}}, {{volume}}, {{output}}, and {{queue}}. \\fB\\-\\-watch\\fR blocks and prints each change.\n\
         .TP\n\\fBchiltuipa toggle\\fR, \\fBnext\\fR, \\fBprevious\\fR\n\
         Toggle playback or skip tracks on the running player.\n\
         .TP\n\\fBchiltuipa seek\\fR \\fI[+|\\-]TIME\\fR\n\
         Seek to an absolute position (seconds or m:ss) or step relatively (+30, \\-10, +1:30).\n\
         .TP\n\\fBchiltuipa volume\\fR \\fI[+|\\-]N\\fR\n\
         Set volume from 0 to 100 or adjust relatively (+5, \\-5).\n\
         .TP\n\\fBchiltuipa queue add\\fR \\fIFILE\\fR...\n\
         Put files or folders at the end of the running player's queue.\n\
         .TP\n\\fBchiltuipa swarm\\fR [\\fIWORDS\\fR]\n\
         Start a Song Swarm from WORDS or the currently playing song on the running player.\n\
         .TP\n\\fBchiltuipa playlist new\\fR \\fINAME\\fR \\fB\\-\\-rules\\fR \\fIRULES\\fR [\\fB\\-\\-play\\fR] [\\fB\\-\\-output\\fR \\fINAME\\fR]\n\
         Create a smart playlist from filter rules (and start playing it when \\fB\\-\\-play\\fR is passed). Inside the window the same is \\fB:playlist new NAME RULES\\fR.\n\
         .SH OPTIONS\n",
        roff(version),
        man_screen_reader(linux)
    );
    for o in OPTIONS {
        let mut tag = format!("\\fB\\-\\-{}\\fR", roff(o.long));
        if let Some(c) = o.short {
            tag = format!("\\fB\\-{c}\\fR, {tag}");
        }
        if let Some(m) = metavar(o.takes) {
            tag.push_str(&format!(" \\fI{m}\\fR"));
        }
        page.push_str(&format!(".TP\n{tag}\n{}", roff(option_help(o, linux))));
        page.push('\n');
    }
    page.push_str(
        ".SH EXIT STATUS\n.TP\n0\nThe window was left normally, or the option only printed something and left.\n\
         .TP\n1\nThe library could not be used safely, the log could not be written, or the window failed. \
         The message says what was left unchanged.\n\
         .TP\n2\nAn unknown option or a missing value, or no terminal to run in.\n\
         .TP\n3\nNothing in the library fits the words of \\fB\\-\\-play\\fR or \\fB\\-\\-swarm\\fR: nothing was started.\n\
         .SH FILES\n.TP\n.I $XDG_STATE_HOME/chiltuipa/chiltuipa.log\nWhere log messages go (\\fB\\-\\-log\\fR names another file). \
         The folder is private to the user. Without XDG_STATE_HOME it is under \\fI~/.local/state\\fR.\n\
         .SH SEE ALSO\nThe user guide in the package documentation, and https://github.com/chiltuipa/chiltuipa\n",
    );
    page
}

/// Completion for one shell, or None for a shell not in `SHELLS`.
pub fn completion(shell: &str) -> Option<String> {
    let longs: Vec<String> = OPTIONS.iter().map(|o| format!("--{}", o.long)).chain(std::iter::once("-h".to_string())).collect();
    Some(match shell {
        "bash" => {
            let mut s = String::from("# bash completion for chiltuipa\n_chiltuipa() {\n    local cur=\"${COMP_WORDS[COMP_CWORD]}\" prev=\"${COMP_WORDS[COMP_CWORD-1]}\"\n    COMPREPLY=()\n    case \"$prev\" in\n");
            for o in OPTIONS {
                match o.takes {
                    Takes::Folder(_) => s.push_str(&format!("        --{}) mapfile -t COMPREPLY < <(compgen -d -- \"$cur\"); return ;;\n", o.long)),
                    Takes::File(_) => s.push_str(&format!("        --{}) mapfile -t COMPREPLY < <(compgen -f -- \"$cur\"); return ;;\n", o.long)),
                    Takes::Choice(_, list) => s.push_str(&format!("        --{}) mapfile -t COMPREPLY < <(compgen -W \"{}\" -- \"$cur\"); return ;;\n", o.long, list.join(" "))),
                    Takes::Word(_) => s.push_str(&format!("        --{}) return ;;\n", o.long)),
                    Takes::Nothing => {}
                }
            }
            s.push_str(&format!("    esac\n    if [[ \"$cur\" == -* ]]; then\n        mapfile -t COMPREPLY < <(compgen -W \"{}\" -- \"$cur\")\n    else\n        mapfile -t COMPREPLY < <(compgen -f -- \"$cur\")\n    fi\n}}\ncomplete -o filenames -F _chiltuipa chiltuipa\n", longs.join(" ")));
            s
        }
        "zsh" => {
            let mut s = String::from("#compdef chiltuipa\n_arguments -s \\\n");
            for o in OPTIONS {
                let help = o.help.replace('\'', "'\\''").replace('[', "\\[").replace(']', "\\]");
                let spec = match o.takes {
                    Takes::Nothing => String::new(),
                    Takes::Word(m) => format!(":{m}:"),
                    Takes::Folder(m) => format!(":{m}:_files -/"),
                    Takes::File(m) => format!(":{m}:_files"),
                    Takes::Choice(m, list) => format!(":{m}:({})", list.join(" ")),
                };
                match o.short {
                    Some(c) => s.push_str(&format!("  '(-{c} --{})'{{-{c},--{}}}'[{help}]{spec}' \\\n", o.long, o.long)),
                    None => s.push_str(&format!("  '--{}[{help}]{spec}' \\\n", o.long)),
                }
            }
            s.push_str("  '*:file:_files'\n");
            s
        }
        "fish" => {
            let mut s = String::from("# fish completion for chiltuipa\n");
            for o in OPTIONS {
                let mut line = format!("complete -c chiltuipa -l {}", o.long);
                if let Some(c) = o.short {
                    line.push_str(&format!(" -s {c}"));
                }
                match o.takes {
                    Takes::Nothing => {}
                    Takes::Word(_) => line.push_str(" -r -f"),
                    Takes::Folder(_) => line.push_str(" -r -a '(__fish_complete_directories)'"),
                    Takes::File(_) => line.push_str(" -r -F"),
                    Takes::Choice(_, list) => line.push_str(&format!(" -r -f -a '{}'", list.join(" "))),
                }
                line.push_str(&format!(" -d '{}'\n", o.help.replace('\'', "\\'")));
                s.push_str(&line);
            }
            s
        }
        _ => return None,
    })
}
