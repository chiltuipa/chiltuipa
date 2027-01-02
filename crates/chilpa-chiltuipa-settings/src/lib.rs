//! The settings page as data: every setting of Chilpa's own schema with its
//! value, its explanation and what a change does, search over them, and the
//! questions asked before a change that could hurt a setup.
//!
//! The page is generated from `chilpa_api::settings_schema` through
//! `settings_rows`, so a setting Chilpa adds shows up here with no code of
//! ours. Nothing is written here: a change is returned as a [`Request`] for
//! the program to carry out through the facade, which owns the formats.
//!
//! Invariants: the cursor is on a setting, never on a heading, and is only
//! ever `None` when nothing is shown; a change that touches playback, needs
//! a restart or runs a maintenance button is returned only after the person
//! pressed `y` to a question that names it; every row can be changed, opens a
//! page ([`page_of`]), leads to the row that acts on it ([`acts_on`]) or says
//! in words why it does none of that; a typed secret is
//! only ever in a [`Field`] and never in a request, a row or a notice; no
//! terminal code here.

use chilpa_api::{settings_schema, Chilpa, RowNotes};
use std::fmt;

mod field;
pub use field::Field;

/// What the page cannot do, in words the person reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The facade has no change or button for this key in a terminal.
    NotHere(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotHere(title) => f.write_str(&chilpa_chiltuipa_lang::t_args("\"{}\" cannot be changed in the terminal; use the desktop window.", &[title])),
        }
    }
}

/// How a setting is changed here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Toggle,
    Choice,
    Slider,
    Button,
    /// Opens a page of this program (a server, the folders, the blacklist); nothing is asked first.
    Link,
    /// A line of text, typed here.
    Text,
    /// A token or key, typed here and never shown.
    Secret,
    /// Opens an address in the browser: an account waits there for a yes.
    Web,
    /// Opens a folder in the file manager.
    Place,
    /// Says something (how large a cache is). Enter goes to the row that acts on it ([`acts_on`]), when there is one.
    Info,
    /// Shown with its value; it cannot be changed now.
    Fixed,
}

/// A page of this program where a setting is changed, and what the cursor goes to there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Server(i64),
    NewServer,
    /// The plugins page, on this plugin when one is named.
    Plugin(Option<String>),
    Outputs,
    /// The folders page, on this folder of the library when one is named.
    Folders(Option<String>),
    Blacklist,
}

/// The page a setting is changed on, for a setting that has one.
pub fn page_of(key: &str) -> Option<Page> {
    if let Some(id) = key.strip_prefix("sources.server/") {
        return id.parse().ok().map(Page::Server);
    }
    if let Some(id) = key.strip_prefix("sources.plugin/").or_else(|| key.strip_prefix("sources.token/")) {
        return Some(Page::Plugin(Some(id.to_string())));
    }
    if let Some(path) = key.strip_prefix(FOLDER) {
        return Some(Page::Folders(Some(path.to_string())));
    }
    Some(match key {
        "sources.addServer" => Page::NewServer,
        "plugins.installed" => Page::Plugin(None),
        // The two wizards are dialogs of Chilpa's own window; the outputs, and what each does to the samples, are on this page.
        "audio.device" | "audio.outputDetails" | "audio.hifiWizard" | "audio.wizard" => Page::Outputs,
        "library.folders" => Page::Folders(None),
        "blacklist.manage" => Page::Blacklist,
        _ => return None,
    })
}

/// What the key of a folder of the library begins with; its path follows.
const FOLDER: &str = "library.folder/";
/// What the key of an album that was taken out of the library begins with; its number follows.
const REMOVED: &str = "library.removedAlbum/";
/// The setting that shows how many tracks are analyzed.
const INVENTORY: &str = "library.analysis.inventory";
/// Settings that arrange a part of Chilpa's own window which a terminal does not have: they are not on the page.
const NOT_HERE: &[&str] = &["navigation.sidebar"];
/// The section of Chilpa's Moods: its switch is answered with a question, and its button deletes what was learned
/// after one, and both are dialogs of Chilpa's own window. This program keeps Moods off for itself.
const MOODS: &str = "moods";

/// The album that a row brings back into the library.
pub fn removed_album(key: &str) -> Option<i64> {
    key.strip_prefix(REMOVED)?.parse().ok()
}

/// The setting that acts on what a row only tells.
pub fn acts_on(key: &str) -> Option<&'static str> {
    Some(match key {
        INVENTORY => "library.analysis",
        "storage.remote" => "storage.clear.remote",
        "storage.derivatives" => "storage.clear.derivatives",
        "storage.total" | "storage.embedded" | "storage.other" => "storage.refresh",
        _ => return None,
    })
}

fn kind_of(key: &str, control: &str, choices: bool) -> Kind {
    if page_of(key).is_some() {
        return Kind::Link;
    }
    if removed_album(key).is_some() {
        return Kind::Button;
    }
    match control {
        "toggle" => Kind::Toggle,
        "select" | "segmented" | "device" | "theme" | "swatches" if choices => Kind::Choice,
        "slider" => Kind::Slider,
        "button" if key == "storage.open" => Kind::Place,
        "button" if key == INVENTORY || key == "library.removedAlbums" => Kind::Info,
        "none" if key.starts_with("storage.") => Kind::Info,
        "button" | "progress" => Kind::Button,
        "secret" => Kind::Secret,
        "text" if ends_as_secret(key) => Kind::Secret,
        "text" | "file" => Kind::Text,
        "external" => Kind::Web,
        _ => Kind::Fixed,
    }
}

/// Why a change is asked about first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caution {
    None,
    /// The audio and playback sections: what the output does with the samples.
    Playback,
    Restart,
    /// A switch that changes what the whole program shows or reaches.
    Wide,
}

/// The sections whose settings touch what is heard, and the keys that only apply when Chilpa starts again.
pub fn caution(section: &str, key: &str, description: &str) -> Caution {
    let late = description.contains("next time Chilpa starts") || description.contains("restart");
    if late || matches!(key, "appearance.renderer" | "appearance.interfaceSize" | "appearance.gpu" | "appearance.font") {
        Caution::Restart
    } else if matches!(key, "library.ratings" | "library.protect" | "integrations.offline" | "integrations.proxy.enabled") {
        Caution::Wide
    } else if matches!(section, "audio" | "playback") {
        Caution::Playback
    } else {
        Caution::None
    }
}

fn ends_as_secret(key: &str) -> bool {
    [".key", ".token", ".secret", ".password"].iter().any(|end| key.ends_with(end))
}

/// A row that holds a key, token or password: its value is never drawn.
fn secret(key: &str, kind: Kind) -> bool {
    kind == Kind::Secret || kind == Kind::Fixed && ends_as_secret(key)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub section: String,
    /// The section and the group, as Settings names them.
    pub place: String,
    pub group: String,
    pub key: String,
    pub title: String,
    pub description: String,
    /// The verb on the button ("Disconnect", "Clear"), or empty.
    pub action: String,
    pub kind: Kind,
    pub caution: Caution,
    pub value: String,
    pub options: Vec<String>,
    pub values: Vec<String>,
    /// Why the program itself holds this one off, whatever the settings say.
    pub held: Option<String>,
}

impl Entry {
    /// The value as a person reads it.
    pub fn shown(&self) -> String {
        match self.kind {
            Kind::Toggle => if self.value == "true" { chilpa_chiltuipa_lang::t("On") } else { chilpa_chiltuipa_lang::t("Off") },
            Kind::Slider => format!("{}%", self.value),
            // An album among the others of the library says by its verb that it is out.
            Kind::Button if self.key.contains('/') => self.action.clone(),
            Kind::Button | Kind::Web => String::new(),
            Kind::Fixed | Kind::Secret if secret(&self.key, self.kind) => if self.value.is_empty() { chilpa_chiltuipa_lang::t("not set") } else { chilpa_chiltuipa_lang::t("set") },
            Kind::Fixed if matches!(self.value.as_str(), "true" | "false") => if self.value == "true" { chilpa_chiltuipa_lang::t("On") } else { chilpa_chiltuipa_lang::t("Off") },
            _ => self.values.iter().position(|v| *v == self.value).and_then(|at| self.options.get(at).cloned()).unwrap_or_else(|| self.value.clone()),
        }
    }

    /// What a change here does beyond the setting itself, or nothing.
    pub fn warning(&self) -> Option<String> {
        match self.caution {
            Caution::None => None,
            Caution::Playback => Some(chilpa_chiltuipa_lang::t("This changes how playback or the output works and can change what you hear.")),
            Caution::Restart => Some(chilpa_chiltuipa_lang::t("This takes effect the next time the program starts.")),
            Caution::Wide => Some(chilpa_chiltuipa_lang::t("This changes what the whole program shows or reaches.")),
        }
    }

    /// The keys that act on this row, as a sentence.
    fn how(&self) -> String {
        match self.kind {
            Kind::Toggle => chilpa_chiltuipa_lang::t("Enter or Right switches it on or off. Left does nothing."),
            Kind::Choice => chilpa_chiltuipa_lang::t("Enter or Right: next choice. Left: previous choice."),
            // The only slider at the pin is a percentage (wallpaper blur), 0 to 100.
            Kind::Slider => chilpa_chiltuipa_lang::t("Left and Right change it by 5."),
            Kind::Button => chilpa_chiltuipa_lang::t("Enter asks first, then runs it."),
            Kind::Link => chilpa_chiltuipa_lang::t("Enter opens the page."),
            Kind::Text => chilpa_chiltuipa_lang::t("Enter opens a line to type in."),
            Kind::Secret => chilpa_chiltuipa_lang::t("Enter opens a line to type in. What you type is not shown."),
            Kind::Web => chilpa_chiltuipa_lang::t("Enter opens it in the browser."),
            Kind::Place => chilpa_chiltuipa_lang::t("Enter opens the folder in the file manager."),
            Kind::Info if acts_on(&self.key).is_some() => chilpa_chiltuipa_lang::t("Enter goes to the row that acts on this."),
            Kind::Info => chilpa_chiltuipa_lang::t("This is for information; there is nothing to change."),
            Kind::Fixed => chilpa_chiltuipa_lang::t("This one is shown here and cannot be changed on this page."),
        }
    }

    /// The explanation, what a change does, and the keys, one line each.
    pub fn detail(&self) -> Vec<String> {
        let mut lines = vec![self.place.clone()];
        lines.extend(Some(self.description.clone()).filter(|d| !d.is_empty()));
        lines.extend(self.warning());
        lines.push(self.how());
        lines
    }
}

/// Every setting of the schema, with what each says now, in the order Settings shows them.
pub fn read(api: &mut Chilpa) -> Vec<Entry> {
    settings_schema::SECTIONS.iter().filter(|s| !s.groups.is_empty() && s.id != MOODS).flat_map(|s| read_section(api, s.id)).collect()
}

/// The settings of one section, read again.
pub fn read_section(api: &mut Chilpa, id: &str) -> Vec<Entry> {
    let section = settings_schema::section(id);
    let (rows, _) = api.settings_rows(section.id, &RowNotes::default());
    let (mut group, mut entries) = (String::new(), Vec::new());
    for row in rows {
        match row.kind {
            0 => group = chilpa_chiltuipa_lang::translate(&row.title),
            1 if NOT_HERE.contains(&row.key.as_str()) => {}
            1 => {
                let kind = kind_of(&row.key, &row.control, !row.values.is_empty());
                // The value of a server or a plugin is for a window to draw; how it stands is said in the word on its button.
                let action = chilpa_chiltuipa_lang::translate(&row.action);
                let value = if row.key.contains('/') && kind == Kind::Link { action.clone() } else if secret(&row.key, kind) && !row.value.is_empty() { "set".into() } else { row.value.clone() };
                let of = row.key.clone();
                let description = chilpa_chiltuipa_lang::translate(&row.description);
                let options = if of == "appearance.language" {
                    row.options
                } else if of == "audio.device" {
                    row.options
                        .into_iter()
                        .zip(row.values.iter().map(String::as_str).chain(std::iter::repeat("")))
                        .map(|(o, id)| {
                            if matches!(id, "system:default" | "file:capture") {
                                chilpa_chiltuipa_lang::translate(&o)
                            } else {
                                o
                            }
                        })
                        .collect()
                } else {
                    row.options.into_iter().map(|o| chilpa_chiltuipa_lang::translate(&o)).collect()
                };
                entries.push(Entry {
                    section: section.id.into(),
                    place: format!("{} › {}", chilpa_chiltuipa_lang::t(section.label), group),
                    group: group.clone(),
                    // A row that changes nothing by itself has nothing to warn of.
                    caution: if matches!(kind, Kind::Link | Kind::Info | Kind::Place) { Caution::None } else { caution(section.id, &row.key, &row.description) },
                    key: row.key,
                    title: chilpa_chiltuipa_lang::translate(&row.title),
                    description,
                    action,
                    kind,
                    value,
                    options,
                    values: row.values,
                    held: None,
                });
                match of.as_str() {
                    "library.folders" => add_folders(api, &mut entries),
                    "library.removedAlbums" => add_removed(api, &mut entries),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    entries
}

/// The folders of the library, one row each, after the row for all of them.
fn add_folders(api: &mut Chilpa, entries: &mut Vec<Entry>) {
    let Some(all) = entries.last().cloned() else { return };
    entries.extend(api.library_folders().into_iter().map(|folder| {
        let name = folder.path.trim_end_matches(std::path::is_separator).rsplit(std::path::is_separator).next().filter(|name| !name.is_empty()).unwrap_or(&folder.path);
        Entry {
            key: format!("{FOLDER}{}", folder.path),
            title: name.to_string(),
            description: folder.shown,
            value: if folder.reachable { String::new() } else { chilpa_chiltuipa_lang::t("Not found on disk") },
            ..all.clone()
        }
    }));
}

/// The albums that were taken out of the library, one row each with the way back, in place of the button that lists
/// them in Chilpa's own window. That row stays when there are none, and says so.
fn add_removed(api: &mut Chilpa, entries: &mut Vec<Entry>) {
    let albums: Vec<serde_json::Value> = serde_json::from_str(&api.removed_albums_json()).unwrap_or_default();
    let Some(all) = entries.pop() else { return };
    if albums.is_empty() {
        entries.push(Entry { value: chilpa_chiltuipa_lang::t("No album has been removed."), ..all });
        return;
    }
    entries.extend(albums.iter().map(|album| {
        let tracks = album["tracks"].as_i64().unwrap_or(0);
        let about = [all.title.clone(), album["artist"].as_str().unwrap_or_default().to_string(), chilpa_chiltuipa_lang::tf("{} track", "{} tracks", tracks, &[&tracks.to_string()])];
        Entry {
            key: format!("{REMOVED}{}", album["id"].as_i64().unwrap_or(0)),
            title: album["title"].as_str().unwrap_or_default().to_string(),
            description: about.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · "),
            action: chilpa_chiltuipa_lang::t("Bring back"),
            kind: Kind::Button,
            ..all.clone()
        }
    }));
}

/// The longest search text kept, in characters.
const QUERY_MAX: usize = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Left,
    Right,
    Enter,
    Esc,
    Backspace,
    Char(char),
}

/// What the program is asked to do after an input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Nothing,
    Close,
    /// The text to look for; answer with [`Model::found`].
    Search(String),
    Set { key: String, value: String },
    Maintain { key: String },
    /// Open this page; Escape there comes back here.
    Open(Page),
    /// Open this address in the browser.
    Browse { address: String },
    /// Open this folder, given as an address, in the file manager.
    Reveal { address: String },
    /// Say how many tracks are analyzed. The cursor is on the row that analyzes the rest.
    Inventory,
    /// A line was typed for this setting: [`Model::take_typed`] has it.
    Typed { key: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    List,
    Search,
    /// A question waits for `y`.
    Ask,
    /// A line of text is being typed for the setting under the cursor.
    Type,
}

/// One line of the page as drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Heading(String),
    /// `opens`: Enter goes to a page, which the marks say.
    Row { selected: bool, title: String, value: String, marks: String, opens: bool },
}

pub struct Model {
    entries: Vec<Entry>,
    /// Indexes into `entries`, in the order shown.
    shown: Vec<usize>,
    cursor: usize,
    top: usize,
    mode: Mode,
    query: String,
    question: Option<(String, Request)>,
    typed: Field,
    /// No browser took the address of the row under the cursor: the page shows it, until the next key.
    address: bool,
    pub notice: String,
}

impl Model {
    pub fn new(entries: Vec<Entry>) -> Model {
        let shown = (0..entries.len()).collect();
        Model { entries, shown, cursor: 0, top: 0, mode: Mode::List, query: String::new(), question: None, typed: Field::default(), address: false, notice: String::new() }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// The question waiting for `y`.
    pub fn question(&self) -> Option<&str> {
        self.question.as_ref().map(|(text, _)| text.as_str())
    }

    pub fn current(&self) -> Option<&Entry> {
        self.shown.get(self.cursor).map(|&at| &self.entries[at])
    }

    pub fn count(&self) -> usize {
        self.shown.len()
    }

    /// The answer to [`Request::Search`]: the keys that match, in the order to show them. An empty text shows all.
    /// The schema has one key for all servers, one for all plugins, one for all folders and one for all removed albums;
    /// it stands for each of their rows. A row whose own name has the words comes first: the search over the schema does
    /// not know the names. A folder that has them only in the rest of its path comes last, and the cursor does not stay on
    /// it while there is a better match: a word of a parent directory must not stand before the setting of that name.
    pub fn found(&mut self, keys: &[String]) {
        let key = self.current().map(|e| e.key.clone());
        let query = self.query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        // How many rows stand before the folders that match only by their path.
        let mut better = 0;
        self.shown = if words.is_empty() {
            (0..self.entries.len()).collect()
        } else {
            let has = |text: &str| {
                let text = text.to_lowercase();
                words.iter().all(|word| text.contains(word))
            };
            let named = |e: &Entry| e.key.contains('/') && has(&e.title);
            let lies_in = |e: &Entry| e.key.starts_with(FOLDER) && has(&e.description);
            let stands = |wanted: &str, e: &Entry| match wanted {
                "sources.servers" => e.key.starts_with("sources.server/") || e.key == "sources.addServer",
                "plugins.installed" => e.section == "plugins",
                "library.folders" => e.key == wanted || e.key.starts_with(FOLDER),
                "library.removedAlbums" => e.key == wanted || e.key.starts_with(REMOVED),
                _ => e.key == wanted,
            };
            let mut shown: Vec<usize> = (0..self.entries.len()).filter(|&at| named(&self.entries[at])).collect();
            for wanted in keys {
                for (at, entry) in self.entries.iter().enumerate() {
                    if stands(wanted, entry) && !shown.contains(&at) {
                        shown.push(at);
                    }
                }
            }
            better = shown.len();
            for (at, entry) in self.entries.iter().enumerate() {
                if lies_in(entry) && !shown.contains(&at) {
                    shown.push(at);
                }
            }
            shown
        };
        self.cursor = key.and_then(|k| self.shown.iter().position(|&at| self.entries[at].key == k)).filter(|&at| better == 0 || at < better).unwrap_or(0);
        self.top = 0;
    }

    /// A section read again, whole: rows that are new or gone after a change come and go. The search stays, and the
    /// cursor stays on its key, or on its line when the key is gone. True when anything differs.
    pub fn replace(&mut self, section: &str, fresh: Vec<Entry>) -> bool {
        if self.entries.iter().filter(|e| e.section == section).eq(fresh.iter()) {
            return false;
        }
        let addressed = self.address().is_some();
        let key = self.current().map(|e| e.key.clone());
        let all = self.shown.len() == self.entries.len();
        let shown: Vec<String> = self.shown.iter().map(|&at| self.entries[at].key.clone()).collect();
        let at = self.entries.iter().position(|e| e.section == section).unwrap_or(self.entries.len());
        self.entries.retain(|e| e.section != section);
        self.entries.splice(at..at, fresh);
        self.shown = if all { (0..self.entries.len()).collect() } else { shown.iter().filter_map(|k| self.entries.iter().position(|e| e.key == *k)).collect() };
        self.cursor = key.and_then(|k| self.shown.iter().position(|&at| self.entries[at].key == k)).unwrap_or(self.cursor).min(self.shown.len().saturating_sub(1));
        // The account is connected, or the wait for it is over: the address went, and with it the sentence that says to copy it.
        if addressed && self.address().is_none() {
            self.address = false;
            self.notice.clear();
        }
        true
    }

    /// Shows the address of the row under the cursor on the page: no browser could be opened here, so it is copied from there.
    pub fn show_address(&mut self) {
        self.address = true;
    }

    /// The address to show whole, when [`Model::show_address`] asked for it and the row still has one.
    pub fn address(&self) -> Option<&str> {
        self.current().filter(|e| self.address && matches!(e.kind, Kind::Web | Kind::Place)).map(|e| e.value.as_str())
    }

    /// What is being typed and for which setting: its title, and the text, with a dot for each character of a secret.
    pub fn typing(&self) -> Option<(&str, String)> {
        let entry = self.current().filter(|_| self.mode == Mode::Type)?;
        let text = self.typed.text();
        Some((&entry.title, if entry.kind == Kind::Secret { "\u{2022}".repeat(text.chars().count()) } else { text.to_string() }))
    }

    /// Hands the typed line on and wipes it.
    pub fn take_typed<R>(&mut self, f: impl FnOnce(&str) -> R) -> R {
        let done = f(self.typed.text());
        self.typed.wipe();
        done
    }

    /// Pasted text, up to its first line break, into the line being typed or the search; anywhere else it does nothing.
    pub fn paste(&mut self, text: &str) -> Request {
        let mut last = Request::Nothing;
        if matches!(self.mode, Mode::Type | Mode::Search) {
            for c in text.trim_start_matches(['\r', '\n']).chars().take_while(|c| !matches!(c, '\r' | '\n')) {
                last = self.input(Input::Char(c));
            }
        }
        last
    }

    /// Moves the cursor to the entry with `key`, if shown.
    pub fn select_key(&mut self, key: &str) {
        if let Some(pos) = self.shown.iter().position(|&at| self.entries[at].key == key) {
            self.cursor = pos;
            self.top = 0;
        }
    }

    pub fn input(&mut self, input: Input) -> Request {
        match self.mode {
            Mode::Ask => self.answer(input),
            Mode::Search => self.type_query(input),
            Mode::Type => self.type_line(input),
            Mode::List => self.list(input),
        }
    }

    fn answer(&mut self, input: Input) -> Request {
        self.mode = Mode::List;
        match (input, self.question.take()) {
            (Input::Char('y' | 'Y'), Some((_, request))) => request,
            _ => {
                self.notice = chilpa_chiltuipa_lang::t("Cancelled. Nothing was changed.");
                Request::Nothing
            }
        }
    }

    fn type_query(&mut self, input: Input) -> Request {
        match input {
            Input::Char(c) if !c.is_control() && self.query.chars().count() < QUERY_MAX => self.query.push(c),
            Input::Backspace => drop(self.query.pop()),
            Input::Enter => {
                self.mode = Mode::List;
                return Request::Nothing;
            }
            Input::Esc => {
                self.mode = Mode::List;
                self.query.clear();
            }
            _ => return Request::Nothing,
        }
        Request::Search(self.query.clone())
    }

    fn type_line(&mut self, input: Input) -> Request {
        match input {
            Input::Char(c) => self.typed.push(c),
            Input::Backspace => self.typed.pop(),
            Input::Enter => {
                self.mode = Mode::List;
                match self.current().map(|e| (e.kind, e.key.clone())) {
                    // An empty line empties a text; for a token it means that nothing was typed.
                    Some((kind, key)) if kind != Kind::Secret || !self.typed.text().trim().is_empty() => return Request::Typed { key },
                    _ => {
                        self.typed.wipe();
                        self.notice = chilpa_chiltuipa_lang::t("Cancelled. Nothing was changed.");
                    }
                }
            }
            Input::Esc => {
                self.mode = Mode::List;
                self.typed.wipe();
                self.notice = chilpa_chiltuipa_lang::t("Cancelled. Nothing was changed.");
            }
            _ => {}
        }
        Request::Nothing
    }

    /// The setting that a row which cannot be changed now waits for, when it is on the page.
    fn waits_for(&self, entry: &Entry) -> Option<String> {
        let find = |key: &str| self.entries.iter().find(|e| e.key == key);
        let is = |key: &str, value: &str| find(key).is_some_and(|e| e.kind == Kind::Toggle && e.value == value);
        let network = entry.section == "integrations" || matches!(entry.key.as_str(), "metadata.beets.install" | "updates.check");
        let key = match entry.key.as_str() {
            _ if entry.held.is_some() => return None,
            "audio.forceRate" | "audio.dsdMode" if is("audio.exclusive", "false") => "audio.exclusive",
            "audio.forceRate" | "audio.dsdMode" | "audio.exclusive" | "audio.hwVolume" => "audio.device",
            "library.protect.sidecars" => "library.protect",
            "metadata.beets.check" => "metadata.beetsPython",
            _ if network && is("integrations.offline", "true") => "integrations.offline",
            "integrations.discogs.account" => "integrations.discogs.token",
            key if key.starts_with("integrations.lyrics.") && is("integrations.lyrics.enabled", "false") => "integrations.lyrics.enabled",
            key if key.starts_with("integrations.lyrics.") => "integrations.lyrics.service",
            _ => return None,
        };
        find(key).filter(|e| e.key != entry.key && e.kind != Kind::Fixed).map(|e| e.key.clone())
    }

    fn list(&mut self, input: Input) -> Request {
        self.notice.clear();
        self.address = false;
        let last = self.shown.len().saturating_sub(1);
        match input {
            Input::Up | Input::Char('k') => self.cursor = self.cursor.saturating_sub(1),
            Input::Down | Input::Char('j') => self.cursor = self.cursor.saturating_add(1).min(last),
            Input::PageUp => self.cursor = self.cursor.saturating_sub(10),
            Input::PageDown => self.cursor = self.cursor.saturating_add(10).min(last),
            Input::Home => self.cursor = 0,
            Input::End => self.cursor = last,
            Input::Char('/') => self.mode = Mode::Search,
            Input::Esc if !self.query.is_empty() => {
                self.query.clear();
                return Request::Search(String::new());
            }
            Input::Esc | Input::Char('q') => return Request::Close,
            Input::Left => return self.change(-1),
            Input::Right | Input::Enter => return self.change(1),
            _ => {}
        }
        Request::Nothing
    }

    /// Moves the cursor to this setting, out of a search that does not show it.
    fn go_to(&mut self, key: &str) {
        if !self.shown.iter().any(|&at| self.entries[at].key == key) {
            self.query.clear();
            self.shown = (0..self.entries.len()).collect();
        }
        self.select_key(key);
    }

    /// The change for the row under the cursor, behind a question when it has to be.
    fn change(&mut self, step: isize) -> Request {
        let Some(entry) = self.current().cloned() else { return Request::Nothing };
        let (key, title) = (entry.key.clone(), entry.title.clone());
        let (value, said) = match entry.kind {
            Kind::Fixed => {
                self.notice = entry.held.clone().unwrap_or_else(|| entry.how());
                if let Some(other) = self.waits_for(&entry) {
                    self.go_to(&other);
                    self.notice = chilpa_chiltuipa_lang::t_args("\"{}\" waits for this setting: change this one first.", &[&title]);
                }
                return Request::Nothing;
            }
            Kind::Info if step < 0 => return Request::Nothing,
            Kind::Info => {
                self.notice = entry.how();
                if let Some(other) = acts_on(&key).filter(|other| self.entries.iter().any(|e| e.key == *other)) {
                    self.go_to(other);
                    self.notice = chilpa_chiltuipa_lang::t_args("\"{}\" only tells how things stand; this row acts on it.", &[&title]);
                }
                return if key == INVENTORY { Request::Inventory } else { Request::Nothing };
            }
            Kind::Link | Kind::Web | Kind::Place | Kind::Text | Kind::Secret if step < 0 => return Request::Nothing,
            Kind::Link => return page_of(&key).map_or(Request::Nothing, Request::Open),
            Kind::Web => return Request::Browse { address: entry.value },
            Kind::Place => return Request::Reveal { address: entry.value },
            Kind::Text | Kind::Secret => {
                self.typed.wipe();
                if entry.kind == Kind::Text {
                    entry.value.chars().for_each(|c| self.typed.push(c));
                }
                self.mode = Mode::Type;
                return Request::Nothing;
            }
            Kind::Button if step < 0 => return Request::Nothing,
            Kind::Toggle if step < 0 => return Request::Nothing,
            Kind::Button => {
                let verb = Some(entry.action.clone()).filter(|a| !a.is_empty()).unwrap_or_else(|| chilpa_chiltuipa_lang::t("Run"));
                let text = chilpa_chiltuipa_lang::t_args("{} \"{}\"? Press y to run it, any other key to cancel. {}", &[&verb, &title, &entry.description]);
                return self.ask(text, Request::Maintain { key });
            }
            Kind::Toggle => {
                let value = if entry.value == "true" { "false" } else { "true" };
                (value.to_string(), if value == "true" { chilpa_chiltuipa_lang::t("On") } else { chilpa_chiltuipa_lang::t("Off") })
            }
            Kind::Slider => {
                let at = entry.value.trim().parse::<i32>().unwrap_or(0);
                let to = (at + step as i32 * 5).clamp(0, 100);
                (to.to_string(), format!("{to}%"))
            }
            Kind::Choice => {
                let count = entry.values.len() as isize;
                let from = entry.values.iter().position(|v| *v == entry.value).map_or(-1, |at| at as isize);
                let at = (from + step).rem_euclid(count) as usize;
                (entry.values[at].clone(), entry.options.get(at).cloned().unwrap_or_else(|| entry.values[at].clone()))
            }
        };
        let request = Request::Set { key, value };
        match entry.warning() {
            None => request,
            Some(warning) => {
                let text = chilpa_chiltuipa_lang::t_args("Change \"{}\" to \"{}\"? Press y to change it, any other key to leave it. {}", &[&title, &said, &warning]);
                self.ask(text, request)
            }
        }
    }

    fn ask(&mut self, text: String, request: Request) -> Request {
        self.question = Some((text, request));
        self.mode = Mode::Ask;
        Request::Nothing
    }

    /// The lines that fit in `room`, scrolled so the cursor's row is among them, and where that row is.
    pub fn lines(&mut self, room: usize) -> (Vec<Line>, Option<usize>) {
        let mut all = Vec::new();
        let mut cursor_line = None;
        let mut before: Option<(&str, &str)> = None;
        for (at, &index) in self.shown.iter().enumerate() {
            let e = &self.entries[index];
            if before != Some((e.section.as_str(), e.group.as_str())) {
                all.push(Line::Heading(e.place.clone()));
                before = Some((e.section.as_str(), e.group.as_str()));
            }
            if at == self.cursor {
                cursor_line = Some(all.len());
            }
            let marks = match (e.caution, e.kind) {
                (_, Kind::Fixed) => chilpa_chiltuipa_lang::t("fixed"),
                (_, Kind::Link) => chilpa_chiltuipa_lang::t("opens page"),
                (_, Kind::Web) => chilpa_chiltuipa_lang::t("browser"),
                (_, Kind::Place) => chilpa_chiltuipa_lang::t("opens folder"),
                (_, Kind::Info) => chilpa_chiltuipa_lang::t("info"),
                (Caution::Playback, _) => chilpa_chiltuipa_lang::t("playback"),
                (Caution::Restart, _) => chilpa_chiltuipa_lang::t("restart"),
                (_, Kind::Button) => chilpa_chiltuipa_lang::t("button"),
                _ => String::new(),
            };
            all.push(Line::Row { selected: at == self.cursor, title: e.title.clone(), value: e.shown(), marks, opens: e.kind == Kind::Link });
        }
        let line = cursor_line.unwrap_or(0);
        if room > 0 {
            self.top = self.top.min(line);
            if line >= self.top + room {
                self.top = line + 1 - room;
            }
            // At the top the heading above the first row stays in view.
            if line <= 1 && room >= 2 {
                self.top = 0;
            }
        }
        let visible: Vec<Line> = all.into_iter().skip(self.top).take(room).collect();
        (visible, cursor_line.map(|l| l.saturating_sub(self.top)))
    }
}

#[cfg(test)]
mod tests;

/// The page's name in the header.
pub fn title() -> String {
    chilpa_chiltuipa_lang::t("Settings")
}

/// What the list says when a search finds nothing.
pub fn nothing_found() -> String {
    chilpa_chiltuipa_lang::t("No setting matches.")
}

/// What the header says when no search is typed.
pub fn hint() -> String {
    chilpa_chiltuipa_lang::t("/ searches, Enter changes, Esc closes")
}

/// The line under the list after a change was carried out: `now` is the setting read back (its value and as shown), `refused` that the facade would not take it.
pub fn saved_notice(title: &str, asked: &str, refused: bool, now: Option<(&str, &str)>) -> String {
    match now {
        _ if refused => Error::NotHere(title.to_string()).to_string(),
        Some((read, _)) if read == asked => chilpa_chiltuipa_lang::t_args("Changed \"{}\".", &[title]),
        Some((_, shown)) => chilpa_chiltuipa_lang::t_args("Not saved: \"{}\" is still \"{}\".", &[title, shown]),
        None => chilpa_chiltuipa_lang::t_args("Not saved: \"{}\".", &[title]),
    }
}
