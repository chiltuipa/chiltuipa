//! The outputs page as data: Chilpa's audio stacks, the outputs of each, the
//! one chosen, and the words the engine gives for each of them.
//!
//! Nothing is judged here. The fidelity word of an output is
//! `Chilpa::fidelity_of` as it answers, the route line is
//! `Chilpa::output_route` as it answers, and a stack that is not here shows
//! the reason Chilpa gives. A choice is returned as a [`Request`] for the
//! program to carry out through the facade, which owns every format.
//!
//! Invariants: the cursor is on an output, never on a stack heading, and is
//! `None` only when no stack offers an output; moving it never selects.

use chilpa_api::Chilpa;

/// One output of a stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub label: String,
    pub detail: String,
    /// "exact", "depends" or "never", as `fidelity_of` answered.
    pub fidelity: String,
}

/// One stack as `stacks()` lists it, with its outputs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub label: String,
    pub present: bool,
    pub missing: String,
    pub fidelity: String,
    pub caveat: String,
    pub outputs: Vec<Item>,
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
    Enter,
    Esc,
}

/// What the page asks the program to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Nothing,
    Close,
    /// Use this output (`Chilpa::use_output_as_chosen`).
    Use(String),
}

/// One drawn line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// A stack: its name and what Chilpa says of it, or why it is not here.
    Heading(String),
    Row {
        selected: bool,
        text: String,
        marks: String,
    },
    /// A line of explanation under the cursor row.
    Note(String),
}

/// Reads every stack and its outputs from the facade.
pub fn read(api: &Chilpa) -> Vec<Group> {
    api.stacks()
        .into_iter()
        .map(|stack| {
            let outputs = api
                .stack_outputs(&stack.key)
                .into_iter()
                .map(|o| Item {
                    fidelity: api.fidelity_of(&o.id).to_string(),
                    id: o.id,
                    label: o.label,
                    detail: o.detail,
                })
                .collect();
            Group {
                label: stack.label,
                present: stack.present,
                missing: stack.missing,
                fidelity: stack.fidelity,
                caveat: stack.caveat,
                outputs,
            }
        })
        .collect()
}

/// The page.
pub struct Model {
    groups: Vec<Group>,
    cursor: Option<usize>,
    chosen: String,
    route: (String, String),
    /// What the last choice or the engine said; shown under the list.
    pub notice: String,
    room: usize,
}

impl Model {
    pub fn new(groups: Vec<Group>, chosen: String, route: (String, String)) -> Self {
        let mut model = Model {
            groups,
            cursor: None,
            chosen,
            route,
            notice: String::new(),
            room: 10,
        };
        let at = model.items().position(|i| i.id == model.chosen);
        model.cursor = at.or(if model.count() > 0 { Some(0) } else { None });
        model
    }

    fn items(&self) -> impl Iterator<Item = &Item> {
        self.groups.iter().flat_map(|g| g.outputs.iter())
    }

    /// How many outputs there are.
    pub fn count(&self) -> usize {
        self.items().count()
    }

    /// The output under the cursor.
    pub fn current(&self) -> Option<&Item> {
        self.cursor.and_then(|at| self.items().nth(at))
    }

    /// The facade answered again: new lists and route, the cursor stays on the same output when it is still there.
    pub fn update(&mut self, groups: Vec<Group>, chosen: String, route: (String, String)) {
        let keep = self.current().map(|i| i.id.clone());
        self.groups = groups;
        self.chosen = chosen;
        self.route = route;
        let at = keep
            .as_ref()
            .and_then(|id| self.items().position(|i| i.id == *id));
        // The output under the cursor went away: go to the one in use (or the first) and say so, so Enter never picks a device that was not seen.
        let fallback = self
            .items()
            .position(|i| i.id == self.chosen)
            .or(if self.count() > 0 { Some(0) } else { None });
        self.cursor = at.or(fallback);
        if keep.is_some() && at.is_none() {
            self.notice = match self.current() {
                Some(item) => chilpa_i18n::t_args(
                    "The output you were on is gone; the cursor is now on \"{}\".",
                    &[&item.label],
                ),
                None => chilpa_i18n::t("The output you were on is gone."),
            };
        }
    }

    pub fn input(&mut self, input: Input) -> Request {
        let last = self.count().saturating_sub(1);
        let jump = self.room.max(1);
        let Some(at) = self.cursor else {
            if input == Input::Esc {
                return Request::Close;
            }
            if input == Input::Enter {
                self.notice = chilpa_i18n::t("There is no output to use.");
            }
            return Request::Nothing;
        };
        match input {
            Input::Esc => return Request::Close,
            Input::Up => self.cursor = Some(at.saturating_sub(1)),
            Input::Down => self.cursor = Some((at + 1).min(last)),
            Input::PageUp => self.cursor = Some(at.saturating_sub(jump)),
            Input::PageDown => self.cursor = Some((at + jump).min(last)),
            Input::Home => self.cursor = Some(0),
            Input::End => self.cursor = Some(last),
            Input::Enter => {
                return self
                    .current()
                    .map_or(Request::Nothing, |i| Request::Use(i.id.clone()))
            }
        }
        Request::Nothing
    }

    /// The first line of the page: what is in use, as `output_route` says.
    pub fn summary(&self) -> String {
        chilpa_i18n::t_args("In use: {} · {}", &[&self.route.0, &self.route.1])
    }

    /// The lines that fit in `height`, and the index of the cursor row among them.
    pub fn lines(&mut self, height: usize) -> (Vec<Line>, Option<usize>) {
        self.room = height;
        let mut all = Vec::new();
        let mut seen = 0;
        let mut at = None;
        for g in &self.groups {
            let state = if g.present {
                chilpa_i18n::t_args("{}: {}", &[&chilpa_i18n::t("Chilpa says"), &g.fidelity])
            } else {
                chilpa_i18n::t_args("not here: {}", &[&g.missing])
            };
            all.push(Line::Heading(format!("{} ({state})", g.label)));
            if !g.caveat.is_empty() {
                all.push(Line::Note(g.caveat.clone()));
            }
            if g.present && g.outputs.is_empty() {
                all.push(Line::Note(chilpa_i18n::t(
                    "nothing is plugged into this stack",
                )));
            }
            for item in &g.outputs {
                let selected = self.cursor == Some(seen);
                if selected {
                    at = Some(all.len());
                }
                let marks = if item.id == self.chosen {
                    chilpa_i18n::t("in use")
                } else {
                    String::new()
                };
                let text = if item.detail.is_empty() {
                    item.label.clone()
                } else {
                    format!("{} · {}", item.label, item.detail)
                };
                all.push(Line::Row {
                    selected,
                    text: format!("{text} [{}]", item.fidelity),
                    marks,
                });
                seen += 1;
            }
        }
        let start = at.map_or(0, |a| {
            a.saturating_sub(height.saturating_sub(1))
                .max(a.saturating_sub(height / 2))
                .min(all.len().saturating_sub(height))
        });
        let end = (start + height).min(all.len());
        (all[start..end].to_vec(), at.map(|a| a - start))
    }
}

#[cfg(test)]
mod tests;
