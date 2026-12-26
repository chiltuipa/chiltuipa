//! The plugins page as data: the installed plugins from the plugin centre's
//! document, what each one asks to be allowed, and the steps the listener can
//! take (turn on after the permissions were read, turn off, remove).
//!
//! Nothing is judged here. The rows repeat what the plugin centre reports; a
//! step is returned as a [`Request`] for the program to carry out through the
//! facade, which owns every format and decides whether it is allowed.
//!
//! Invariants: a plugin is turned on only after the permissions of the very
//! revision the facade reviewed were shown to the last line, the question was
//! on screen for a moment, and the listener said yes with a fresh press;
//! removing asks the same way; both questions name the plugin and its id; a
//! step is reported as done only when the plugin centre's document shows it;
//! every text read from the document is stripped of control and format
//! characters and cut to a size, so it cannot hide or flood the question.

use serde_json::Value;
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthChar;

/// Why a document could not be read.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// The plugin centre's document is not JSON.
    NotJson,
}

const MAX_PLUGINS: usize = 500;
const MAX_PERMISSIONS: usize = 64;
const MAX_TEXT: usize = 400;
/// How long a question must have been on screen before a yes counts.
const ARM: Duration = Duration::from_millis(500);
/// A yes counts only when no yes or no came this shortly before it: a held key repeats faster.
const QUIET: Duration = Duration::from_millis(500);
/// How long the facade has to prepare a review.
const REVIEW_WAIT: Duration = Duration::from_secs(10);

/// One installed plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub enabled: bool,
    /// What the plugin centre says is wrong, or empty.
    pub problem: String,
    /// What it asks to be allowed to do, in words.
    pub permissions: Vec<String>,
}

/// What the plugin centre said, as far as the page uses it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub items: Vec<Item>,
    /// A review it prepared: (plugin id, permissions, revision, whether all permissions are here).
    pub approval: Option<(String, Vec<String>, String, bool)>,
    pub error: String,
}

/// A text from the document: no control or format characters (bidirectional overrides, zero-width marks), at most `max` characters.
pub fn clean(text: &str, max: usize) -> String {
    text.chars().filter(|c| !c.is_control() && !format(*c)).take(max).collect()
}

/// Characters that draw nothing or change how text reads: soft hyphen, Arabic number signs, bidirectional controls and line separators, zero-width and joiner marks, invisible operators, Hangul and half-width fillers, byte order mark, interlinear marks, tag characters. A fixed list of the format (Cf) characters, plus the fillers that look empty.
fn format(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}' | '\u{890}'..='\u{891}' | '\u{8e2}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}' | '\u{110bd}' | '\u{110cd}' | '\u{13430}'..='\u{1343f}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e007f}' | '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}')
}

fn text(v: &Value, max: usize) -> String {
    clean(v.as_str().unwrap_or(""), max)
}

/// The words of a list, and whether all of it is here: false when the list or one of its texts was cut (a cut text ends in an ellipsis, a cut list in a line that says how many are missing).
fn words(v: &Value) -> (Vec<String>, bool) {
    let all = v.as_array().map(|a| a.as_slice()).unwrap_or_default();
    let mut whole = all.len() <= MAX_PERMISSIONS;
    let mut out: Vec<String> = all
        .iter()
        .take(MAX_PERMISSIONS)
        .map(|w| {
            let full = clean(w.as_str().unwrap_or(""), usize::MAX);
            if full.chars().count() > MAX_TEXT {
                whole = false;
                format!("{}…", full.chars().take(MAX_TEXT - 1).collect::<String>())
            } else {
                full
            }
        })
        .collect();
    if all.len() > MAX_PERMISSIONS {
        out.push(chilpa_i18n::t_args("(+{} more not shown)", &[&(all.len() - MAX_PERMISSIONS).to_string()]));
    }
    (out, whole)
}

/// Reads the plugin centre's document (`plugin_center_json`).
pub fn read(json: &str) -> Result<Snapshot, Error> {
    let doc: Value = serde_json::from_str(json).map_err(|_| Error::NotJson)?;
    let items = doc["installed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["id"].as_str().is_some_and(|id| !id.is_empty()))
        .take(MAX_PLUGINS)
        .map(|row| Item {
            id: text(&row["id"], 120),
            name: text(&row["name"], 120),
            version: text(&row["version"], 40),
            description: text(&row["description"], MAX_TEXT),
            enabled: row["enabled"].as_bool().unwrap_or(false),
            problem: text(&row["problem"], MAX_TEXT),
            permissions: words(&row["permissions"]).0,
        })
        .collect();
    let a = &doc["approval"];
    let approval = a["id"].as_str().map(|id| {
        let (permissions, whole) = words(&a["permissions"]);
        (clean(id, 120), permissions, text(&a["revision"], 128), whole)
    });
    Ok(Snapshot { items, approval, error: text(&doc["error"], MAX_TEXT) })
}

/// Whether the plugin centre's document about updates says that they are made automatically; anything unreadable is a no.
pub fn automatic(json: &str) -> bool {
    serde_json::from_str::<Value>(json).is_ok_and(|doc| doc["automatic"] == true)
}

/// A key of the page, independent of the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    /// Turn the plugin on, or off when it is on.
    Toggle,
    /// Remove the plugin (asks once more).
    Remove,
    Yes,
    No,
    Esc,
}

/// What the page asks the program to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Nothing,
    Close,
    /// Have the facade prepare the permission review of this plugin.
    Review(String),
    /// Turn it on; the revision is the one the shown review carried.
    Enable { id: String, revision: String },
    Disable(String),
    Uninstall(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    List,
    /// Waiting for the facade's review of this plugin.
    Reviewing(String, Instant),
    /// The permissions are shown; yes turns it on.
    Allow { id: String, name: String, permissions: Vec<String>, revision: String, complete: bool },
    ConfirmRemove { id: String, name: String },
}

/// What the page waits to see in the document before it says a step is done.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Expect {
    On(String),
    Off(String),
    Gone(String),
}

/// One drawn line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Heading(String),
    Row { selected: bool, text: String, marks: String },
    Note(String),
}

/// A question that gates a step: pinned head, the part that scrolls, pinned foot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub head: Vec<String>,
    pub body: Vec<String>,
    pub foot: String,
}

/// The page.
pub struct Model {
    items: Vec<Item>,
    cursor: Option<usize>,
    step: Step,
    expect: Option<Expect>,
    /// What the last step or the facade said; shown under the list.
    pub notice: String,
    /// Whether the plugin centre updates plugins by itself, which it then also does in this program; said beside the count.
    pub automatic: bool,
    seen_error: String,
    room: usize,
    /// First line of the question's body on screen, whether its last line was seen, and since when it is drawn.
    offset: usize,
    seen_last: bool,
    drawn_since: Option<Instant>,
    /// When the last yes or no came, counted or not.
    last_answer: Option<Instant>,
    arm: Duration,
    quiet: Duration,
}

impl Model {
    pub fn new(snapshot: Snapshot) -> Self {
        let cursor = if snapshot.items.is_empty() { None } else { Some(0) };
        let mut model = Model {
            items: snapshot.items,
            cursor,
            step: Step::List,
            expect: None,
            notice: String::new(),
            automatic: false,
            seen_error: String::new(),
            room: 10,
            offset: 0,
            seen_last: false,
            drawn_since: None,
            last_answer: None,
            arm: ARM,
            quiet: QUIET,
        };
        model.take_error(&snapshot.error);
        model
    }

    /// For tests: how long a question must be on screen before a yes counts.
    pub fn set_arm(&mut self, arm: Duration) {
        self.arm = arm;
        self.quiet = arm;
    }

    /// An error the plugin centre reports now and did not before; true when there is one.
    fn take_error(&mut self, error: &str) -> bool {
        let fresh = !error.is_empty() && error != self.seen_error;
        self.seen_error = error.to_string();
        if fresh {
            self.notice = error.to_string();
            self.expect = None;
        }
        fresh
    }

    pub fn count(&self) -> usize {
        self.items.len()
    }

    pub fn current(&self) -> Option<&Item> {
        self.cursor.and_then(|at| self.items.get(at))
    }

    /// Whether a question (permissions or removal) is open or being prepared; Esc then answers it before closing the page.
    pub fn asking(&self) -> bool {
        self.step != Step::List
    }

    /// Whether the permissions are on screen and a yes can turn the plugin on.
    pub fn allowing(&self) -> bool {
        matches!(self.step, Step::Allow { .. })
    }

    fn reset_question(&mut self) {
        self.offset = 0;
        self.seen_last = false;
        self.drawn_since = None;
    }

    /// The facade answered again: the cursor stays on the same plugin when it is still there, a review that was asked for opens, and a step is reported when the document shows it.
    pub fn update(&mut self, snapshot: Snapshot) {
        let keep = self.current().map(|i| i.id.clone());
        let was = self.cursor.unwrap_or(0);
        self.items = snapshot.items;
        let at = keep.as_ref().and_then(|id| self.items.iter().position(|i| i.id == *id));
        // A plugin that vanished leaves the cursor on its neighbour, not at the top.
        self.cursor = at.or(if self.items.is_empty() { None } else { Some(was.min(self.items.len() - 1)) });
        let failed = self.take_error(&snapshot.error);
        if let Some(expect) = self.expect.clone() {
            let (id, done) = match &expect {
                Expect::On(id) => (id, self.items.iter().any(|i| i.id == *id && i.enabled)),
                Expect::Off(id) => (id, self.items.iter().any(|i| i.id == *id && !i.enabled)),
                Expect::Gone(id) => (id, !self.items.iter().any(|i| i.id == *id)),
            };
            if done {
                let name = self.name_of(id);
                self.notice = match expect {
                    Expect::On(_) => chilpa_i18n::t_args("{} is on.", &[&name]),
                    Expect::Off(_) => chilpa_i18n::t_args("{} is off.", &[&name]),
                    Expect::Gone(_) => chilpa_i18n::t("The plugin was removed."),
                };
                self.expect = None;
            }
        } else if keep.is_some() && at.is_none() {
            self.notice = chilpa_i18n::t("The plugin you were on is gone.");
        }
        if keep.is_some() && at.is_none() {
            self.step = Step::List;
        }
        if let Step::Reviewing(want, _) = self.step.clone() {
            let found = snapshot.approval.filter(|(id, ..)| *id == want);
            if let Some((id, permissions, revision, complete)) = found {
                let name = self.name_of(&id);
                self.reset_question();
                self.step = Step::Allow { id, name, permissions, revision, complete };
                self.notice.clear();
            } else if failed {
                self.step = Step::List;
            }
        }
    }

    fn name_of(&self, id: &str) -> String {
        self.items.iter().find(|i| i.id == id).map_or_else(|| id.to_string(), |i| i.name.clone())
    }

    /// Time passes: a review the facade does not prepare in time is given up. True when something drawn changed.
    pub fn tick(&mut self) -> bool {
        if let Step::Reviewing(_, since) = &self.step {
            if since.elapsed() > REVIEW_WAIT {
                self.step = Step::List;
                self.notice = chilpa_i18n::t("Chilpa did not answer. The plugin stays off.");
                return true;
            }
        }
        false
    }

    fn scroll(&mut self, input: Input) {
        let jump = self.room.max(1);
        match input {
            Input::Up => self.offset = self.offset.saturating_sub(1),
            Input::Down => self.offset += 1,
            Input::PageUp => self.offset = self.offset.saturating_sub(jump),
            Input::PageDown => self.offset += jump,
            Input::Home => self.offset = 0,
            Input::End => self.offset = usize::MAX / 2,
            _ => {}
        }
    }

    /// Whether the question was shown to its last line and has been on screen long enough for a yes to be meant.
    fn armed(&mut self) -> bool {
        let quiet = self.last_answer.is_none_or(|at| at.elapsed() >= self.quiet);
        self.last_answer = Some(Instant::now());
        quiet && self.seen_last && self.drawn_since.is_some_and(|since| since.elapsed() >= self.arm)
    }

    pub fn input(&mut self, input: Input) -> Request {
        if input == Input::No {
            self.last_answer = Some(Instant::now());
        }
        match self.step.clone() {
            Step::Allow { id, revision, complete, .. } => {
                match input {
                    Input::Yes if !complete => self.notice = chilpa_i18n::t("Chilpa lists more than can be shown. The plugin stays off."),
                    Input::Yes if self.armed() => {
                        self.step = Step::List;
                        self.expect = Some(Expect::On(id.clone()));
                        self.notice = chilpa_i18n::t("Waiting for Chilpa to turn the plugin on.");
                        return Request::Enable { id, revision };
                    }
                    Input::Yes => self.notice = chilpa_i18n::t("Read all of what it asks first: Down scrolls."),
                    Input::No | Input::Esc => {
                        self.step = Step::List;
                        self.notice = chilpa_i18n::t("The plugin stays off.");
                    }
                    other => self.scroll(other),
                }
                return Request::Nothing;
            }
            Step::ConfirmRemove { id, .. } => {
                match input {
                    Input::Yes if self.armed() => {
                        self.step = Step::List;
                        self.expect = Some(Expect::Gone(id.clone()));
                        self.notice = chilpa_i18n::t("Waiting for Chilpa to remove the plugin.");
                        return Request::Uninstall(id);
                    }
                    Input::Yes => self.notice = chilpa_i18n::t("Read the question first."),
                    Input::No | Input::Esc => {
                        self.step = Step::List;
                        self.notice = chilpa_i18n::t("The plugin stays.");
                    }
                    _ => {}
                }
                return Request::Nothing;
            }
            Step::Reviewing(..) => {
                if matches!(input, Input::Esc | Input::No) {
                    self.step = Step::List;
                    self.notice = chilpa_i18n::t("The plugin stays off.");
                }
                return Request::Nothing;
            }
            Step::List => {}
        }
        let last = self.count().saturating_sub(1);
        let jump = self.room.max(1);
        let Some(at) = self.cursor else {
            return if input == Input::Esc { Request::Close } else { Request::Nothing };
        };
        match input {
            Input::Esc => return Request::Close,
            Input::Up => self.cursor = Some(at.saturating_sub(1)),
            Input::Down => self.cursor = Some((at + 1).min(last)),
            Input::PageUp => self.cursor = Some(at.saturating_sub(jump)),
            Input::PageDown => self.cursor = Some((at + jump).min(last)),
            Input::Home => self.cursor = Some(0),
            Input::End => self.cursor = Some(last),
            Input::Toggle => {
                let Some(item) = self.current().cloned() else { return Request::Nothing };
                if item.enabled {
                    self.expect = Some(Expect::Off(item.id.clone()));
                    self.notice = chilpa_i18n::t("Waiting for Chilpa to turn the plugin off.");
                    return Request::Disable(item.id);
                }
                self.notice = chilpa_i18n::t("Asking Chilpa what the plugin may do.");
                self.step = Step::Reviewing(item.id.clone(), Instant::now());
                return Request::Review(item.id);
            }
            Input::Remove => {
                if let Some(item) = self.current() {
                    self.step = Step::ConfirmRemove { id: item.id.clone(), name: item.name.clone() };
                    self.reset_question();
                }
            }
            Input::Yes | Input::No => {}
        }
        Request::Nothing
    }

    /// The first line of the page: how many plugins and how many are on.
    pub fn summary(&self) -> String {
        let on = self.items.iter().filter(|i| i.enabled).count().to_string();
        let count = chilpa_i18n::t_args("{} installed, {} on", &[&self.count().to_string(), &on]);
        if self.automatic { format!("{count} · {}", chilpa_i18n::t("Automatic updates are on, here too")) } else { count }
    }

    /// The question in `width` columns and `height` rows, when one is open and its permissions are known. Calling it is drawing it: it records how far the listener has read and since when.
    pub fn question(&mut self, width: usize, height: usize) -> Option<Question> {
        let (head, body, foot) = match &self.step {
            Step::Allow { id, name, permissions, .. } => (
                chilpa_i18n::t_args("Turn on \"{}\" ({})? It asks to be allowed to:", &[name, id]),
                if permissions.is_empty() { vec![chilpa_i18n::t("nothing")] } else { permissions.clone() },
                true,
            ),
            Step::ConfirmRemove { id, name } => (chilpa_i18n::t_args("Remove \"{}\" ({})?", &[name, id]), vec![], false),
            _ => return None,
        };
        let width = width.max(8);
        let mut head = wrap(&head, width);
        if head.len() > 3 {
            head.truncate(3);
            let last = head.remove(2);
            head.push(format!("{}…", last.chars().take(width.saturating_sub(1)).collect::<String>()));
        }
        let body: Vec<String> = body.iter().flat_map(|p| wrap(&format!("- {p}"), width)).collect();
        if height < head.len() + 2 {
            // No room for the head, one line of what it asks and the keys: nothing can be read, so nothing can be allowed.
            self.seen_last = false;
            self.drawn_since = None;
            return Some(Question { head, body: vec![], foot: chilpa_i18n::t("The window is too small to ask. Make it larger.") });
        }
        let room = height - head.len() - 1;
        self.room = room;
        let start = self.offset.min(body.len().saturating_sub(room));
        self.offset = start;
        self.seen_last = start + room >= body.len();
        self.drawn_since.get_or_insert_with(Instant::now);
        let foot = if !self.seen_last {
            chilpa_i18n::t("More below: Down scrolls. y and n wait until you have read it all.")
        } else if foot {
            chilpa_i18n::t("Allow this and turn it on? y yes, n no")
        } else {
            chilpa_i18n::t("y yes, n no")
        };
        Some(Question { head, body: body[start..(start + room).min(body.len())].to_vec(), foot })
    }

    /// The list lines that fit in `height`, and the index of the cursor row among them.
    pub fn lines(&mut self, height: usize) -> (Vec<Line>, Option<usize>) {
        self.room = height;
        let mut all = Vec::new();
        let mut at = None;
        if self.items.is_empty() {
            all.push(Line::Note(chilpa_i18n::t("No plugin is installed.")));
        }
        for (n, item) in self.items.iter().enumerate() {
            let selected = self.cursor == Some(n);
            if selected {
                at = Some(all.len());
            }
            let marks = if item.enabled { chilpa_i18n::t("on") } else { chilpa_i18n::t("off") };
            let mut row = format!("{} {}", item.name, item.version);
            if !item.problem.is_empty() {
                row = format!("{row} · {}", item.problem);
            }
            all.push(Line::Row { selected, text: row, marks });
            if selected {
                if !item.description.is_empty() {
                    all.push(Line::Note(item.description.clone()));
                }
                all.push(Line::Heading(chilpa_i18n::t("It asks to be allowed to:")));
                if item.permissions.is_empty() {
                    all.push(Line::Note(chilpa_i18n::t("nothing")));
                }
                all.extend(item.permissions.iter().map(|p| Line::Note(p.clone())));
            }
        }
        let start = at.map_or(0, |a| a.saturating_sub(height.saturating_sub(1)).max(a.saturating_sub(height / 2)).min(all.len().saturating_sub(height)));
        let end = (start + height).min(all.len());
        (all[start..end].to_vec(), at.map(|a| a - start))
    }
}

/// `text` broken into lines of at most `width` columns, so nothing of it is cut.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > width {
            lines.push(String::new());
            used = 0;
        }
        if let Some(line) = lines.last_mut() {
            line.push(c);
        }
        used += w;
    }
    lines
}

#[cfg(test)]
mod tests;
