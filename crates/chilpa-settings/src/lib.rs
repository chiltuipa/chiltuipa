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
//! pressed `y` to a question that names it; no terminal code here.

use chilpa_api::{settings_schema, Chilpa, RowNotes};
use std::fmt;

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
            Error::NotHere(title) => f.write_str(&chilpa_i18n::t_args(
                "\"{}\" cannot be changed in the terminal; use the desktop window.",
                &[title],
            )),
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
    /// Opens a page of this program (the blacklist's "Manage"); nothing is asked first.
    Link,
    /// Shown with its value; it is changed in another place.
    Fixed,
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
    if late
        || matches!(
            key,
            "appearance.renderer"
                | "appearance.interfaceSize"
                | "appearance.gpu"
                | "appearance.font"
        )
    {
        Caution::Restart
    } else if matches!(
        key,
        "library.ratings"
            | "library.protect"
            | "integrations.offline"
            | "integrations.proxy.enabled"
    ) {
        Caution::Wide
    } else if matches!(section, "audio" | "playback") {
        Caution::Playback
    } else {
        Caution::None
    }
}

/// A shown-only row that holds a key, token or password: its value is never drawn.
fn secret(key: &str, kind: Kind) -> bool {
    kind == Kind::Fixed
        && [".key", ".token", ".secret", ".password"]
            .iter()
            .any(|end| key.ends_with(end))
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
}

impl Entry {
    /// The value as a person reads it.
    pub fn shown(&self) -> String {
        match self.kind {
            Kind::Toggle => {
                if self.value == "true" {
                    chilpa_i18n::t("On")
                } else {
                    chilpa_i18n::t("Off")
                }
            }
            Kind::Slider => format!("{}%", self.value),
            Kind::Button => String::new(),
            Kind::Link => String::new(),
            Kind::Fixed if secret(&self.key, self.kind) => {
                if self.value.is_empty() {
                    chilpa_i18n::t("not set")
                } else {
                    chilpa_i18n::t("set")
                }
            }
            Kind::Fixed if matches!(self.value.as_str(), "true" | "false") => {
                if self.value == "true" {
                    chilpa_i18n::t("On")
                } else {
                    chilpa_i18n::t("Off")
                }
            }
            _ => self
                .values
                .iter()
                .position(|v| *v == self.value)
                .and_then(|at| self.options.get(at).cloned())
                .unwrap_or_else(|| self.value.clone()),
        }
    }

    /// What a change here does beyond the setting itself, or nothing.
    pub fn warning(&self) -> Option<String> {
        match self.caution {
            Caution::None => None,
            Caution::Playback => Some(chilpa_i18n::t(
                "This changes how playback or the output works and can change what you hear.",
            )),
            Caution::Restart => Some(chilpa_i18n::t(
                "This takes effect the next time the program starts.",
            )),
            Caution::Wide => Some(chilpa_i18n::t(
                "This changes what the whole program shows or reaches.",
            )),
        }
    }

    /// The keys that act on this row, as a sentence.
    fn how(&self) -> String {
        match self.kind {
            Kind::Toggle => {
                chilpa_i18n::t("Enter or Right switches it on or off. Left does nothing.")
            }
            Kind::Choice => chilpa_i18n::t("Enter or Right: next choice. Left: previous choice."),
            // The only slider at the pin is a percentage (wallpaper blur), 0 to 100.
            Kind::Slider => chilpa_i18n::t("Left and Right change it by 5."),
            Kind::Button => chilpa_i18n::t("Enter asks first, then runs it."),
            Kind::Link => chilpa_i18n::t("Enter opens the page."),
            Kind::Fixed => {
                chilpa_i18n::t("This one is shown here and cannot be changed on this page.")
            }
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
    settings_schema::SECTIONS
        .iter()
        .filter(|s| !s.groups.is_empty())
        .flat_map(|s| read_section(api, s.id))
        .collect()
}

/// The settings of one section, read again.
pub fn read_section(api: &mut Chilpa, id: &str) -> Vec<Entry> {
    let section = settings_schema::section(id);
    let (rows, _) = api.settings_rows(section.id, &RowNotes::default());
    let (mut group, mut entries) = (String::new(), Vec::new());
    for row in rows {
        match row.kind {
            0 => group = row.title,
            1 => {
                let kind = match row.control.as_str() {
                    "toggle" => Kind::Toggle,
                    "select" | "segmented" | "device" if !row.values.is_empty() => Kind::Choice,
                    "slider" => Kind::Slider,
                    "button" => Kind::Button,
                    "link" if row.key == "blacklist.manage" => Kind::Link,
                    _ => Kind::Fixed,
                };
                let value = if secret(&row.key, kind) && !row.value.is_empty() {
                    "set".into()
                } else {
                    row.value.clone()
                };
                entries.push(Entry {
                    section: section.id.into(),
                    place: format!("{} › {}", chilpa_i18n::t(section.label), group),
                    group: group.clone(),
                    caution: caution(section.id, &row.key, &row.description),
                    key: row.key,
                    title: row.title,
                    description: row.description,
                    action: row.action,
                    kind,
                    value,
                    options: row.options,
                    values: row.values,
                });
            }
            _ => {}
        }
    }
    entries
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
    Set {
        key: String,
        value: String,
    },
    Maintain {
        key: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    List,
    Search,
    /// A question waits for `y`.
    Ask,
}

/// One line of the page as drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Heading(String),
    Row {
        selected: bool,
        title: String,
        value: String,
        marks: String,
    },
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
    pub notice: String,
}

impl Model {
    pub fn new(entries: Vec<Entry>) -> Model {
        let shown = (0..entries.len()).collect();
        Model {
            entries,
            shown,
            cursor: 0,
            top: 0,
            mode: Mode::List,
            query: String::new(),
            question: None,
            notice: String::new(),
        }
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
    pub fn found(&mut self, keys: &[String]) {
        let key = self.current().map(|e| e.key.clone());
        self.shown = if self.query.trim().is_empty() {
            (0..self.entries.len()).collect()
        } else {
            keys.iter()
                .filter_map(|k| self.entries.iter().position(|e| e.key == *k))
                .collect()
        };
        self.cursor = key
            .and_then(|k| self.shown.iter().position(|&at| self.entries[at].key == k))
            .unwrap_or(0);
        self.top = 0;
    }

    /// A section read again after a change: the cursor stays on its key.
    pub fn replace(&mut self, section: &str, fresh: Vec<Entry>) {
        for entry in fresh {
            if let Some(old) = self
                .entries
                .iter_mut()
                .find(|e| e.key == entry.key && e.section == section)
            {
                *old = entry;
            }
        }
    }

    pub fn input(&mut self, input: Input) -> Request {
        match self.mode {
            Mode::Ask => self.answer(input),
            Mode::Search => self.type_query(input),
            Mode::List => self.list(input),
        }
    }

    fn answer(&mut self, input: Input) -> Request {
        self.mode = Mode::List;
        match (input, self.question.take()) {
            (Input::Char('y' | 'Y'), Some((_, request))) => request,
            _ => {
                self.notice = chilpa_i18n::t("Cancelled. Nothing was changed.");
                Request::Nothing
            }
        }
    }

    fn type_query(&mut self, input: Input) -> Request {
        match input {
            Input::Char(c) if !c.is_control() && self.query.chars().count() < QUERY_MAX => {
                self.query.push(c)
            }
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

    fn list(&mut self, input: Input) -> Request {
        self.notice.clear();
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

    /// The change for the row under the cursor, behind a question when it has to be.
    fn change(&mut self, step: isize) -> Request {
        let Some(entry) = self.current().cloned() else {
            return Request::Nothing;
        };
        let (key, title) = (entry.key.clone(), entry.title.clone());
        let (value, said) = match entry.kind {
            Kind::Fixed => {
                self.notice = entry.how();
                return Request::Nothing;
            }
            Kind::Link => {
                return if step < 0 {
                    Request::Nothing
                } else {
                    Request::Maintain { key }
                }
            }
            Kind::Button if step < 0 => return Request::Nothing,
            Kind::Toggle if step < 0 => return Request::Nothing,
            Kind::Button => {
                let verb = Some(entry.action.clone())
                    .filter(|a| !a.is_empty())
                    .unwrap_or_else(|| chilpa_i18n::t("Run"));
                let text = chilpa_i18n::t_args(
                    "{} \"{}\"? Press y to run it, any other key to cancel. {}",
                    &[&verb, &title, &entry.description],
                );
                return self.ask(text, Request::Maintain { key });
            }
            Kind::Toggle => {
                let value = if entry.value == "true" {
                    "false"
                } else {
                    "true"
                };
                (
                    value.to_string(),
                    if value == "true" {
                        chilpa_i18n::t("On")
                    } else {
                        chilpa_i18n::t("Off")
                    },
                )
            }
            Kind::Slider => {
                let at = entry.value.trim().parse::<i32>().unwrap_or(0);
                let to = (at + step as i32 * 5).clamp(0, 100);
                (to.to_string(), format!("{to}%"))
            }
            Kind::Choice => {
                let count = entry.values.len() as isize;
                let from = entry
                    .values
                    .iter()
                    .position(|v| *v == entry.value)
                    .map_or(-1, |at| at as isize);
                let at = (from + step).rem_euclid(count) as usize;
                (
                    entry.values[at].clone(),
                    entry
                        .options
                        .get(at)
                        .cloned()
                        .unwrap_or_else(|| entry.values[at].clone()),
                )
            }
        };
        let request = Request::Set { key, value };
        match entry.warning() {
            None => request,
            Some(warning) => {
                let text = chilpa_i18n::t_args(
                    "Change \"{}\" to \"{}\"? Press y to change it, any other key to leave it. {}",
                    &[&title, &said, &warning],
                );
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
                (_, Kind::Fixed) => chilpa_i18n::t("fixed"),
                (Caution::Playback, _) => chilpa_i18n::t("playback"),
                (Caution::Restart, _) => chilpa_i18n::t("restart"),
                (_, Kind::Button) => chilpa_i18n::t("button"),
                (_, Kind::Link) => chilpa_i18n::t("page"),
                _ => String::new(),
            };
            all.push(Line::Row {
                selected: at == self.cursor,
                title: e.title.clone(),
                value: e.shown(),
                marks,
            });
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
    chilpa_i18n::t("Settings")
}

/// What the list says when a search finds nothing.
pub fn nothing_found() -> String {
    chilpa_i18n::t("No setting matches.")
}

/// What the header says when no search is typed.
pub fn hint() -> String {
    chilpa_i18n::t("/ searches, Enter changes, Esc closes")
}

/// The line under the list after a change was carried out: `now` is the setting read back (its value and as shown), `refused` that the facade would not take it.
pub fn saved_notice(title: &str, asked: &str, refused: bool, now: Option<(&str, &str)>) -> String {
    match now {
        _ if refused => Error::NotHere(title.to_string()).to_string(),
        Some((read, _)) if read == asked => chilpa_i18n::t_args("Changed \"{}\".", &[title]),
        Some((_, shown)) => {
            chilpa_i18n::t_args("Not saved: \"{}\" is still \"{}\".", &[title, shown])
        }
        None => chilpa_i18n::t_args("Not saved: \"{}\".", &[title]),
    }
}
