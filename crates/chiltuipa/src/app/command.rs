//! The command line at the bottom: typing, completion, history, and the
//! words the window answers to itself before a line goes to Chilpa.
//!
//! Invariants: `App::command` is `Some` exactly while a line is being typed,
//! and the cursor `at` is always on a character boundary of `text`. A line
//! the window does not own is handed to the facade, which says what action
//! it is; the action is then run by `App::run`.

use super::short_command::{self, Short};
use super::{App, CommandLine, Sheet};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::Value;

/// A named page that opens both as `:NAME` and as `:go NAME`.
pub struct NamedPage {
    pub name: &'static str,
    pub open: fn(&mut App),
}

/// Every named page of this window. Feeds `:NAME`, `:go NAME`, completion,
/// help, and the page-table tests so a new page gets both forms automatically.
/// Chilpa's own `:go album`, `:go artist` and `:go library` stay with Chilpa.
pub const PAGES: &[NamedPage] = &[
    NamedPage { name: "settings", open: App::open_settings },
    NamedPage { name: "outputs", open: App::open_outputs },
    NamedPage { name: "plugins", open: App::open_plugins },
    NamedPage { name: "servers", open: App::open_servers },
    NamedPage { name: "folders", open: App::open_folders },
    NamedPage { name: "blacklist", open: App::open_blacklist },
    NamedPage { name: "radio", open: App::open_radio },
    NamedPage { name: "dj", open: App::open_dj },
    NamedPage { name: "lyrics", open: App::open_lyrics },
    NamedPage { name: "playlists", open: |app| app.open_playlists("") },
    NamedPage { name: "home", open: |app| app.go(chilpa_api::navigation::Route::of(chilpa_api::navigation::Screen::Home)) },
    NamedPage { name: "language", open: App::open_language },
    NamedPage { name: "info", open: |app| app.open_info(None) },
];

/// The command words that are this window's own.
const OWN_COMMANDS: &[&str] = &["add ", "block genre ", "boss", "detach", "discover again", "discover off", "discover on", "dj later", "dj now", "dj off", "dj on", "dj other", "dj skip", "dj", "headless", "icons", "icons off", "icons on", "infinite off", "infinite on", "infinite", "intro ", "intro", "keyline off", "keyline on", "language ", "lyrics follow", "lyrics reject", "lyrics source", "mix 100", "mix 50", "mix again", "mix playing", "mix save", "mix", "mouse off", "mouse on", "open ", "output ", "play ", "playlist add", "playlist delete", "playlist doubles", "playlist export ", "playlist gone", "playlist import ", "playlist import! ", "playlist merge ", "playlist new ", "playlist play", "playlist rename ", "playlist sort", "playlist split ", "q", "qa", "quit", "radio ", "restart", "skipsilent off", "skipsilent on", "sleep end", "source icon", "source off", "source word", "start albums", "start home", "stopafter off", "stopafter on", "stopafter", "strictban off", "strictban on", "swarm 100", "swarm 50", "swarm again", "swarm off", "swarm on", "swarm playing", "swarm save", "swarm similar off", "swarm similar on", "swarm", "tabclose", "theme borland", "theme bunny", "theme chilpa", "theme dark", "theme high-contrast", "theme light", "theme none", "theme red", "theme reload", "theme ribbon", "theme terminal", "theme turbo", "unblock genre "];

impl App {
    pub(super) fn open_command(&mut self, initial: &str) {
        let history: Vec<String> = serde_json::from_str(&self.api.command_history_json()).unwrap_or_default();
        self.sheet = None;
        self.command = Some(CommandLine { text: initial.to_string(), at: initial.len(), history_at: history.len(), history, ..Default::default() });
        if initial.trim_start_matches(':').starts_with("search") {
            self.search_hints = self.search_hints.saturating_add(1);
        }
        self.complete();
    }

    fn complete(&mut self) {
        let Some(line) = &mut self.command else { return };
        line.error.clear();
        line.hint.clear();
        line.choice = None;
        let mut choices = short_command::chilpa_choices(&mut self.api, &line.text);
        // The window's own words: Chilpa's :q closes a tab and :qa leaves.
        let typed = line.text.trim_start();
        choices.retain(|c| !matches!(c.trim(), "q" | "qa"));
        for page in PAGES {
            if page.name.starts_with(typed) && !choices.iter().any(|c| c == page.name) {
                choices.push(page.name.to_string());
            }
            let go_form = format!("go {}", page.name);
            if go_form.starts_with(typed) && !choices.iter().any(|c| c == &go_form) {
                choices.push(go_form);
            }
        }
        for own in OWN_COMMANDS {
            if own.starts_with(typed) && !choices.iter().any(|c| c == own) {
                choices.push((*own).to_string());
            }
        }
        // The words that narrow a search (`artist:`, `song:`), for Tab, while the first word is being typed.
        if let Some(first) = typed.strip_prefix("search ").map(str::trim_start).filter(|w| !w.is_empty() && !w.contains([' ', ':'])) {
            let mut words: Vec<String> = chilpa_chiltuipa_rank::WORDS.iter().filter(|w| w.starts_with(&first.to_lowercase())).map(|w| format!("search {w}:")).collect();
            words.append(&mut choices);
            choices = words;
        }
        line.choices = choices;
    }

    /// The keys of a text field, as the desktop's command bar has them.
    pub(super) fn type_command(&mut self, event: KeyEvent) {
        let Some(line) = &mut self.command else { return };
        let before = |line: &CommandLine| line.text[..line.at].char_indices().next_back().map_or(0, |(i, _)| i);
        let after = |line: &CommandLine| line.text[line.at..].chars().next().map_or(line.at, |c| line.at + c.len_utf8());
        let mut edited = false;
        match event.code {
            KeyCode::Esc => {
                self.command = None;
                return;
            }
            KeyCode::Enter => return self.submit(),
            KeyCode::Tab | KeyCode::BackTab => {
                let count = line.choices.len();
                if count > 0 {
                    let back = event.code == KeyCode::BackTab;
                    let next = match line.choice {
                        None if back => count - 1,
                        None => 0,
                        Some(at) => (at + if back { count - 1 } else { 1 }) % count,
                    };
                    line.choice = Some(next);
                    line.text = line.choices[next].clone();
                    line.at = line.text.len();
                }
            }
            KeyCode::Up | KeyCode::Down => {
                if line.history_at == line.history.len() {
                    line.draft = line.text.clone();
                }
                line.history_at = if event.code == KeyCode::Up { line.history_at.saturating_sub(1) } else { (line.history_at + 1).min(line.history.len()) };
                line.text = line.history.get(line.history_at).unwrap_or(&line.draft).trim_start_matches(':').to_string();
                line.at = line.text.len();
            }
            KeyCode::Left => line.at = before(line),
            KeyCode::Right => line.at = after(line),
            KeyCode::Home => line.at = 0,
            KeyCode::End => line.at = line.text.len(),
            KeyCode::Backspace => {
                let from = before(line);
                line.text.replace_range(from..line.at, "");
                line.at = from;
                edited = true;
            }
            KeyCode::Delete => {
                let to = after(line);
                line.text.replace_range(line.at..to, "");
                edited = true;
            }
            KeyCode::Char(typed) if !event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                line.text.insert(line.at, typed);
                line.at += typed.len_utf8();
                edited = true;
            }
            _ => {}
        }
        if edited {
            self.complete();
        }
    }

    pub fn paste(&mut self, text: &str) {
        let _keep = crate::services::Keeping::new();
        if self.picker.is_some() {
            return self.picker_paste(text);
        }
        if let Some(line) = &mut self.command {
            let text: String = text.chars().filter(|c| !c.is_control() && !chilpa_chiltuipa_playlists::is_invisible(*c)).collect();
            line.text.insert_str(line.at, &text);
            line.at += text.len();
            self.complete();
        } else if self.page_over() {
            if self.radio_page.is_some() {
                self.radio_paste(text);
            } else if self.plugins.is_some() {
                self.plugins_paste(text);
            } else if let Some(page) = &mut self.settings {
                if let chilpa_chiltuipa_settings::Request::Search(text) = page.paste(text) {
                    self.settings_search(&text);
                }
            } else {
                self.servers_paste(text);
            }
        }
    }

    fn submit(&mut self) {
        let Some(line) = &mut self.command else { return };
        let mut typed = line.text.trim().trim_start_matches(':').trim().to_string();
        // A shortened word runs when only one command begins so, and the notice says which one ran (#315).
        let mut ran = None;
        match short_command::expand(&typed, &line.choices) {
            Short::As => {}
            Short::One(word) if short_command::cautious(&word) => {
                // Completed in the line; the next Enter runs it.
                line.text.clone_from(&word);
                line.at = word.len();
                self.complete();
                return;
            }
            Short::One(word) => {
                line.text.clone_from(&word);
                line.at = word.len();
                ran = Some(format!(":{word}"));
                typed = word;
            }
            Short::Several(names) => {
                line.hint = names.join(", ");
                self.notice = names.join(", ");
                return;
            }
        }
        if typed == "queue save" {
            self.open_command("queue save ");
            return;
        }
        match self.own_command(&typed) {
            Some(Ok(())) => {
                if let Some(ran) = ran.filter(|_| self.notice.is_empty()) { self.notice = ran; }
                self.command = None;
                return;
            }
            Some(Err(why)) => {
                if let Some(line) = &mut self.command {
                    line.error = why;
                }
                return;
            }
            None => {}
        }
        let Some(line) = &mut self.command else { return };
        let result: Value = serde_json::from_str(&self.api.command_line_json(&line.text)).unwrap_or_default();
        if let Some(error) = result["error"].as_str() {
            line.error = error.to_string();
            return;
        }
        // Chilpa takes `:SET` and `:/set` for `:set` too: ask again once it has read the line (#319).
        if result["action"] == "settings.set" {
            if let Some(why) = crate::services::refused(result["key"].as_str().unwrap_or_default()) {
                line.error = why;
                return;
            }
        }
        self.command = None;
        let action = result["action"].as_str().unwrap_or_default().to_string();
        if action == "commands.help" {
            let mut lines: Vec<(String, String)> = result["lines"].as_array().into_iter().flatten()
                .map(|l| (l["usage"].as_str().unwrap_or_default().to_string(), crate::lang::translate(l["description"].as_str().unwrap_or_default())))
                .filter(|(usage, _)| !matches!(usage.trim_start_matches(':').trim(), "q" | "qa")).collect();
            lines.extend([
                (":q :quit :q! :wq :x, ZZ".to_string(), if crate::player::AVAILABLE && !self.config.quit_stops_music {
                    crate::lang::t("Close this window and keep the music playing (ends everything when nothing plays, no music server is being read and no other window is open)")
                } else {
                    crate::lang::t("Quit")
                }),
                (":qa :qa! :qall :wqa :xa".to_string(), crate::lang::t("End everything: music, player and all windows")),
                (":tabclose :tabc".to_string(), crate::lang::t("Close the tab (Ctrl+W)")),
                (":detach :headless".to_string(), crate::lang::t("Leave the music playing in the background and give the terminal back")),
                (":restart".to_string(), crate::lang::t("Start the player in the background again with this program, at the same place")),
                (":outputs".to_string(), crate::lang::t("Choose the audio output")),
                (":settings".to_string(), crate::lang::t("Open the settings page")),
                (":language [CODE], :go language".to_string(), crate::lang::t("Choose the language")),
                (":go NAME".to_string(), {
                    let names: Vec<&str> = PAGES.iter().map(|p| p.name).collect();
                    crate::lang::t_args("Open a page by name: {}", &[&names.join(", ")])
                }),
                (":output NAME".to_string(), crate::lang::t("Play to an output or network speaker by its name")),
                (":servers".to_string(), crate::lang::t("Add, sync and remove music servers")),
                (":play words".to_string(), crate::lang::t("Play this kind of music without end: a genre, an artist, an album or a song, for example :play hip hop christmas")),
                (":add folder".to_string(), crate::lang::t("Add a folder of music to the library and read it")),
                (":lyrics [follow|reject|source]".to_string(), crate::lang::t("Show the words of the song; follow the sung line again, or ask for other lyrics")),
                (":blacklist".to_string(), crate::lang::t("Open the blacklist: what is never shown or played (B blocks an artist or a record, b the open one)")),
                (":boss".to_string(), crate::lang::t("Show a classic spreadsheet screen while music keeps playing (Alt+B toggles; Esc, q or :boss returns)")),
                (":block genre NAME".to_string(), crate::lang::t("Block a genre, or :unblock genre NAME to show it again")),
                (":plugins".to_string(), crate::lang::t("Manage the plugins")),
                (":radio [ADDRESS|search]".to_string(), crate::lang::t("Play a radio station (http, https, .m3u, .pls), open saved stations, or search Radio Browser")),
                (":open file, folder or link".to_string(), crate::lang::t("Play files, a folder or a playlist file without adding them to the library, or open a music link")),
                (":dj [on|off|now|later|other|skip]".to_string(), chilpa_i18n::t("DJ mode: mix the songs into each other, and open the page that says what comes; change now, later or in another way, or leave the next song out")),
                (":folders".to_string(), crate::lang::translate(&self.api.t("Open the folders of the library: look through them, add, read again, take out (T)"))),
                (":info".to_string(), crate::lang::translate(&self.api.t("Show everything about the track and its album; may ask MusicBrainz over the network"))),
                (":enter play | open".to_string(), crate::lang::translate(&self.api.t("Enter plays a playlist or a record from its first song, or opens it (the default)"))),
                (":intro [NAME]".to_string(), crate::lang::t("Play the first-start animation again, or a named older one")),
                (":keyline on | off".to_string(), crate::lang::t("Show or hide the line with the keys at the bottom")),
                (":playlists [words]".to_string(), crate::lang::translate(&self.api.t("Open the list of playlists, or only those with these words in the name"))),
                (":playlist new name".to_string(), crate::lang::t("Make an empty playlist (c on the list of playlists)")),
                (":playlist rename name".to_string(), crate::lang::t("Rename the open or selected playlist (e)")),
                (":playlist new NAME RULES".to_string(), crate::lang::t("Make a smart playlist from rules (for example :playlist new \"90s\" year:1990..1999)")),
                (":swarm [words|number|again|on|off|similar on|save]".to_string(), crate::lang::translate(&self.api.t("Song Swarm: with words, one that plays without end from the song, album or artist they name; else songs that fit the one under the cursor or the one playing, 25 or the number you give, each with the reason (R); another list, infinite play on or off, or save it as a playlist (:mix is the same)"))),
                (":playlist add".to_string(), crate::lang::t("Choose a playlist for the track or record under the cursor (P)")),
                (":playlist play".to_string(), crate::lang::t("Play the open playlist, or the one under the cursor")),
                (":playlist delete".to_string(), crate::lang::t("Delete the open playlist, or the one under the cursor, after one question (D)")),
                (":playlist doubles".to_string(), crate::lang::t("Mark the songs that stand in the open playlist more than once; d takes them out")),
                (":playlist gone".to_string(), crate::lang::t("List the songs of the open playlist whose files are gone, and mark them")),
                (":playlist sort".to_string(), crate::lang::t("Keep the order that is shown (O) as the open playlist's own")),
                (":playlist merge name".to_string(), crate::lang::t("Add the songs of another playlist to the open one, without those it has")),
                (":playlist split name".to_string(), crate::lang::t("Move the marked songs, or all from the cursor on, into a new playlist")),
                (":playlist import file".to_string(), crate::lang::t("Make a playlist from a playlist file (.m3u, .m3u8) or from each one in a folder, and say which songs were not found; import! brings the playlist of that name up to date")),
                (":playlist export file".to_string(), crate::lang::t("Write the open playlist, or the one under the cursor, to a file (.m3u8 or .m3u); export! writes over a file that is there")),
                (":infinite on | off".to_string(), crate::lang::translate(&self.api.t("Infinite play on or off; without a word it switches"))),
                (":mouse on | off".to_string(), crate::lang::t("Read the mouse, or leave it to the terminal (to select text)")),
                (":theme terminal | dark | light | high-contrast | red | chilpa | bunny | ribbon | turbo | <name> | reload | none".to_string(), crate::lang::translate(&self.api.t("Choose the colors of the window"))),
                (":icons on | off".to_string(), self.api.t("Show or hide signs in tabs, page headings and search results: :icons on or :icons off")),
                (":source icon | word | off".to_string(), self.api.t("Choose how a search result shows where it comes from: a small icon before the title, a word at the right, or nothing")),
                (":start home | albums".to_string(), self.api.t("Choose the page the program opens on")),
                (":discover on | off | again".to_string(), self.api.t("Show or hide Discover on the home page, or make another list")),
                (":skipsilent on | off".to_string(), crate::lang::t("Leave runs of silent filler tracks out of playback (off by default)")),
                (":stopafter [on|off]".to_string(), self.api.t("Stop playback after the current track finishes, keeping the queue intact")),
                (":sleep end".to_string(), self.api.t("Stop playback after the current track finishes (same as :stopafter on)")),
                (":strictban on | off".to_string(), crate::lang::t("A banned artist is never played, not as a guest either (on); off leaves it to the blacklist alone")),
            ]);
            self.sheet = Some(Sheet { title: crate::lang::t("Command help"), lines, top: 0, mark: None });
            return;
        }
        // An empty argument is no argument, as the desktop's bar has it for
        // everything but a filter, which it clears.
        let mut args = result;
        if args["argument"] == "" && action != "library.filter" {
            args["argument"] = Value::Null;
        }
        self.notice.clear();
        self.run(&action, &args);
        if let Some(ran) = ran.filter(|_| self.notice.is_empty()) { self.notice = ran; }
    }

    /// Runs a command of this window if it has one. False when the word is not ours.
    pub(super) fn open_way(&mut self, word: &str) -> bool {
        match self.own_command(word) {
            Some(Ok(())) => true,
            Some(Err(why)) => {
                self.notice = why;
                true
            }
            None => false,
        }
    }

    /// What this window answers to itself, before the line goes to Chilpa.
    fn own_command(&mut self, typed: &str) -> Option<Result<(), String>> {
        let (word, rest) = typed.split_once(char::is_whitespace).map_or((typed, ""), |(word, rest)| (word, rest.trim()));
        match word {
            "q" | "Q" | "quit" | "q!" | "qa" | "QA" | "qa!" | "qall" | "wq" | "wq!" | "wqa" | "x" | "xa" | "exit" if rest.is_empty() => {
                self.quit = true;
                self.quit_player = matches!(word, "qa" | "QA" | "qa!" | "qall" | "wqa" | "xa");
                Some(Ok(()))
            }
            "detach" | "headless" if rest.is_empty() => {
                // The player has the music already: its window just goes.
                if self.is_client() {
                    self.quit = true;
                    self.window_only = true;
                } else {
                    // Where music cannot play on without a window, the window says so and stays as it is.
                    if !crate::player::AVAILABLE {
                        return Some(Err(crate::player::unavailable()));
                    }
                    self.ban_leaving();
                    self.detach = true;
                }
                Some(Ok(()))
            }
            "restart" if rest.is_empty() => {
                self.restart_command();
                Some(Ok(()))
            }
            // The two switches of Chilpa's online services are held off here; a change would be written into the shared file
            // (#319). What belongs to Chilpa's Moods is the desktop's.
            "set" => crate::services::refused(rest.split(|c: char| c.is_whitespace() || c == '=').next().unwrap_or_default()).map(Err),
            "tabclose" | "tabc" if rest.is_empty() => {
                self.run("nav.closeTab", &Value::Null);
                Some(Ok(()))
            }
            "go" => {
                if let Some(page) = PAGES.iter().find(|p| p.name == rest) {
                    (page.open)(self);
                    Some(Ok(()))
                } else {
                    None
                }
            }
            "language" => Some(self.language_command(rest)),
            "output" => Some(self.output_command(rest)),
            "dj" => Some(self.dj_command(rest)),
            "infinite" => Some(match rest {
                "" => {
                    let on = !self.infinite_on();
                    self.infinite_play(on)
                }
                "on" => self.infinite_play(true),
                "off" => self.infinite_play(false),
                _ => Err(self.api.t("Use :infinite, :infinite on or :infinite off")),
            }),
            "lyrics" if !rest.is_empty() => Some(match rest {
                "follow" => self.lyrics_follow(),
                "reject" => self.lyrics_other(true),
                "source" => self.lyrics_other(false),
                _ => Err(self.api.t("Use :lyrics, :lyrics follow, :lyrics reject or :lyrics source")),
            }),
            "boss" if rest.is_empty() => {
                self.boss = if self.boss.is_some() { None } else { Some(crate::boss::Boss::new()) };
                Some(Ok(()))
            }
            "block" | "unblock" => Some(match rest.strip_prefix("genre ").map(str::trim).filter(|g| !g.is_empty()) {
                Some(genre) => self.block_genre(genre, word == "block"),
                None => Err(self.api.t("Use :block genre NAME or :unblock genre NAME; B blocks an artist or a record")),
            }),
            "radio" if !rest.is_empty() => Some(self.radio_command(rest)),
            "add" => Some(self.add_folder(rest)),
            "swarm" | "mix" => Some(self.mix_command(rest)),
            "theme" => Some(self.set_theme(rest)),
            "icons" => Some(self.set_icons(rest)),
            "source" => Some(self.set_source(rest)),
            "playlist" | "playlists" if word == "playlist" || !rest.is_empty() => self.playlist_command(typed),
            "open" => Some(self.open_typed(rest)),
            "play" if !rest.is_empty() => Some(self.play_command(rest)),
            "intro" => Some(self.intro_command(rest)),
            "keyline" => match rest {
                "on" | "off" => {
                    self.config.keyline = rest == "on";
                    Some(self.config.save())
                }
                _ => Some(Err("keyline on or keyline off".into())),
            },
            "mouse" => Some(self.mouse_command(rest)),
            "enter" => Some(self.enter_command(rest)),
            "start" => match chilpa_chiltuipa_home::Start::parse(rest) {
                Some(start) => {
                    self.config.start = start;
                    self.notice = match (self.config.save(), start) {
                        (Err(_), _) => self.api.t("The choice of the first page could not be saved"),
                        (Ok(()), chilpa_chiltuipa_home::Start::Home) => self.api.t("The program opens on the home page next time"),
                        (Ok(()), chilpa_chiltuipa_home::Start::Albums) => self.api.t("The program opens on the albums page next time"),
                    };
                    Some(Ok(()))
                }
                None => Some(Err(self.api.t("start home or start albums"))),
            },
            "discover" => Some(self.discover_command(rest)),
            "skipsilent" => Some(self.skip_command(rest)),
            "sleep" if rest == "end" => {
                self.stop_after_action(Some("on"));
                Some(Ok(()))
            }
            "stopafter" => match rest {
                "" => {
                    self.stop_after_action(None);
                    Some(Ok(()))
                }
                "on" | "off" => {
                    self.stop_after_action(Some(rest));
                    Some(Ok(()))
                }
                _ => Some(Err(self.stop_after_usage())),
            },
            "strictban" => Some(self.strict_command(rest)),
            other if rest.is_empty() => {
                let page = PAGES.iter().find(|p| p.name == other)?;
                (page.open)(self);
                Some(Ok(()))
            }
            _ => None,
        }
    }

    fn add_folder(&mut self, typed: &str) -> Result<(), String> {
        if typed.is_empty() {
            return Err("add needs a folder, for example :add ~/Music".into());
        }
        let typed = typed.trim_matches(['"', '\'']);
        let path = match (typed.strip_prefix("~/").or_else(|| typed.strip_prefix("~\\").filter(|_| cfg!(windows))), crate::platform::home()) {
            (Some(rest), Some(home)) => home.join(rest),
            _ => std::path::PathBuf::from(typed),
        };
        let path = crate::platform::real_path(&path).map_err(|why| folder_sentence(typed, &why))?;
        if !path.is_dir() {
            return Err(format!("{} is not a folder", path.display()));
        }
        let path = crate::adding::as_in_library(&mut self.api, path);
        if !self.api.start_scan(&path) {
            // A reading that was cut off refuses every other one until it is dealt with, which the folders page does.
            if self.api.scan_status().can_resume {
                return Err(self.api.t("The last reading of the library was cut off. Open the folders with T and press r to read them all, then add this one."));
            }
            return Err(self.api.now_playing().error.clone());
        }
        self.notice = format!("Reading {}", path.display());
        self.reading = Some(path);
        Ok(())
    }
}

/// Why a folder could not be opened, as a sentence and not the system's code: "No such file or directory
/// (os error 2)" is read aloud letter by letter (#103).
fn folder_sentence(typed: &str, why: &std::io::Error) -> String {
    match why.kind() {
        std::io::ErrorKind::NotFound => format!("{typed} does not exist"),
        std::io::ErrorKind::PermissionDenied => format!("{typed} cannot be opened: permission denied"),
        _ => format!("{typed} cannot be opened"),
    }
}

#[cfg(test)]
mod said {
    use super::folder_sentence;
    use std::io::{Error, ErrorKind};

    #[test]
    fn a_folder_that_cannot_be_opened_is_told_in_words() {
        assert_eq!(folder_sentence("/nonexistent", &Error::from(ErrorKind::NotFound)), "/nonexistent does not exist");
        assert_eq!(folder_sentence("/root", &Error::from(ErrorKind::PermissionDenied)), "/root cannot be opened: permission denied");
        assert_eq!(folder_sentence("/x", &Error::from_raw_os_error(if cfg!(windows) { 1117 } else { 5 })), "/x cannot be opened");
        for kind in [ErrorKind::NotFound, ErrorKind::PermissionDenied, ErrorKind::Other] {
            assert!(!folder_sentence("/x", &Error::from(kind)).contains("os error"));
        }
    }
}
