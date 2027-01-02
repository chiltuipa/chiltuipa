//! What the page asks or waits for, in words, for the screen reader: the cursor of a text field or a question is not on a row, so the row
//! logic says nothing there. Never contains a secret's characters.

use crate::form::FormLine;
use crate::{text_width, Input, Line, Model, Step, Tab};

/// How far a question was told: one piece after the other, none left out.
#[derive(Debug, Default)]
pub(crate) struct Telling {
    pub(crate) on: bool,
    width: usize,
    /// The piece to tell, the one told last, how many were told from the first on, and how many there are.
    at: usize,
    told: Option<usize>,
    heard: usize,
    count: usize,
}

impl Telling {
    pub(crate) fn restart(&mut self) {
        *self = Telling { on: self.on, ..Telling::default() };
    }

    pub(crate) fn all(&self) -> bool {
        self.count > 0 && self.heard >= self.count
    }

    /// A key goes one piece on or back; a piece that was not told yet is not passed.
    pub(crate) fn go(&mut self, input: Input) {
        match input {
            Input::Down | Input::PageDown | Input::End if self.told == Some(self.at) => self.at = (self.at + 1).min(self.count.saturating_sub(1)),
            Input::Up | Input::PageUp => self.at = self.at.saturating_sub(1),
            Input::Home => self.at = 0,
            _ => {}
        }
    }
}

/// The question in pieces of one line: the keys, what is asked, then each permission, whole where it fits. Words are never broken
/// but where one is longer than the line.
fn pieces(head: &str, body: &[String], allow: bool, width: usize) -> Vec<String> {
    let told = |keys: String, foot: Option<String>| {
        let mut out = vec![String::new()];
        fill(&mut out, &keys, width);
        fill(&mut out, head, width);
        for part in body.iter().chain(&foot) {
            if out.last().is_some_and(|line| text_width(line) + 2 + text_width(part) > width) && text_width(part) <= width {
                out.push(String::new());
            }
            fill(&mut out, part, width);
        }
        out
    };
    let short = told(chilpa_chiltuipa_lang::t("y yes, n no"), None);
    if short.len() == 1 {
        return short;
    }
    let foot = if allow { chilpa_chiltuipa_lang::t("Allow this and turn it on? y yes, n no") } else { chilpa_chiltuipa_lang::t("y yes, n no") };
    told(chilpa_chiltuipa_lang::t("y yes, n no. Down reads on."), Some(foot))
}

/// Puts `text` behind what the last line holds, as a sentence of its own, and goes on in new lines.
fn fill(out: &mut Vec<String>, text: &str, width: usize) {
    if let Some(line) = out.last_mut().filter(|line| !line.is_empty() && !line.ends_with(['.', '!', '?', ':'])) {
        if text_width(line) < width {
            line.push('.');
        }
    }
    for word in text.split_whitespace() {
        let line = out.last().map_or(0, |line| text_width(line));
        let ww = text_width(word);
        if line > 0 && line + 1 + ww > width {
            out.push(String::new());
        }
        let Some(line) = out.last_mut() else { return };
        if !line.is_empty() {
            line.push(' ');
        }
        if text_width(line) + ww <= width {
            line.push_str(word);
            continue;
        }
        let mut used = 0;
        for (piece, wide) in crate::pieces(word) {
            if used > 0 && used + wide > width {
                out.push(String::new());
                used = 0;
            }
            if let Some(line) = out.last_mut() {
                line.push_str(&piece);
            }
            used += wide;
        }
    }
}

impl Model {
    /// Whether a screen reader tells the page; a yes then counts only when all of the question was told.
    pub fn set_reader(&mut self, on: bool) {
        if self.telling.on != on {
            self.telling = Telling { on, ..Telling::default() };
        }
    }

    /// The piece of the open question to be told in `width` columns, and whether it was not told yet. Calling it is telling it.
    pub fn say(&mut self, width: usize) -> Option<(String, bool)> {
        let (head, body, allow) = self.question_text()?;
        if self.drawn_since.is_none() {
            let small = self.shown.as_ref().map(|q| q.foot.clone()).unwrap_or_default();
            return Some((small, self.telling.told.replace(usize::MAX) != Some(usize::MAX)));
        }
        let width = width.max(8);
        if self.telling.width != width {
            self.telling.restart();
            self.telling.width = width;
        }
        let pieces = pieces(&head, &body, allow, width);
        let telling = &mut self.telling;
        telling.count = pieces.len();
        let fresh = telling.told.replace(telling.at) != Some(telling.at);
        telling.heard = telling.heard.max(telling.at + 1);
        pieces.into_iter().nth(telling.at).map(|piece| (piece, fresh))
    }

    /// The prompt of a text step, the focused field of a form, or the note of an empty tab; empty when the page is a plain list or asks (see `say`).
    pub fn prompt(&self) -> String {
        match &self.step {
            Step::ZipPrompt { .. }
            | Step::ExportPrompt { .. }
            | Step::Repositories { adding: true, .. } => {
                let (all, at) = self.all_lines();
                let upto = at.map_or(all.len(), |a| a + 1);
                all[..upto]
                    .iter()
                    .filter_map(|line| match line {
                        Line::Note(t) | Line::Heading(t) => Some(t.clone()),
                        Line::Form(FormLine::Text { label, .. }) => Some(label.clone()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            }
            Step::Settings => self
                .form
                .as_ref()
                .and_then(|f| {
                    let item = self.snapshot.items.iter().find(|i| i.id == f.id);
                    f.field_prompt(item, !self.snapshot.error.is_empty())
                })
                .unwrap_or_default(),
            Step::List => {
                let (tab, empty) = match self.tab {
                    Tab::Installed => (chilpa_chiltuipa_lang::t("Installed"), self.count() == 0),
                    Tab::Catalog => (
                        chilpa_chiltuipa_lang::t("Catalog"),
                        self.filtered_catalog().is_empty(),
                    ),
                    Tab::Updates => (chilpa_chiltuipa_lang::t("Updates"), self.update_rows().is_empty()),
                };
                if !empty {
                    return String::new();
                }
                let (all, _) = self.all_lines();
                // The last note: what the system lacks is said above it.
                let note = all.into_iter().rev().find_map(|l| match l {
                    Line::Note(t) => Some(t),
                    _ => None,
                });
                note.map(|n| format!("{tab}: {n}")).unwrap_or_default()
            }
            _ => String::new(),
        }
    }
}
