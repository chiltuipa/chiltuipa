//! The outputs page as data: Chilpa's audio stacks, the outputs of each, the
//! one chosen, and the words the engine gives for each of them.
//!
//! Nothing is judged here. Whether the music arrives unchanged is what Chilpa
//! says of the stack, in plain words ([`fidelity_words`]), the route line is
//! `Chilpa::output_route` as it answers, and a stack that is not here shows
//! the reason Chilpa gives. A choice is returned as a [`Request`] for the
//! program to carry out through the facade, which owns every format.
//!
//! Invariants: the cursor is on an output, never on a stack heading, and is
//! `None` only when no stack offers an output; moving it never selects.

use chilpa_api::Chilpa;
use serde_json::Value;

/// Prefix of an item id that addresses a cast speaker rather than a local output.
const CAST_PREFIX: &str = "cast:";

/// Encodes `(protocol, id)` into an `Item::id` for a network speaker.
pub fn speaker_id(protocol: &str, id: &str) -> String {
    format!("{CAST_PREFIX}{protocol}:{id}")
}

/// Decodes a network speaker `Item::id` back into `(protocol, id)`.
pub fn parse_speaker_id(id: &str) -> Option<(&str, &str)> {
    id.strip_prefix(CAST_PREFIX)?.split_once(':')
}

/// One output of a stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub label: String,
    pub detail: String,
    /// "exact", "depends" or "never", as Chilpa says of its stack; empty when nothing is known.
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
    Row { selected: bool, text: String, marks: String },
    /// A line of explanation under the cursor row.
    Note(String),
}

/// What the cast inventory and active cast session currently report.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CastStatus {
    pub active: bool,
    pub chosen_id: String,
    pub name: String,
    pub protocol: String,
    pub state: String,
    /// True while a speaker connection is still in flight, read from the same snapshot as `state` and `error`.
    pub connecting: bool,
    pub error: String,
    pub searching: bool,
    pub groups: Vec<Group>,
    pub offline: bool,
}

/// Result of looking up an output or speaker by name (`:output NAME`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameMatch {
    Found(Item),
    Doubled { matching: Vec<String>, available: Vec<String> },
    NotFound { available: Vec<String> },
}

/// Parses `Chilpa::cast_json` into speaker groups and active session fields.
pub fn read_cast_json(json: &str, offline: bool) -> CastStatus {
    let v: Value = serde_json::from_str(json).unwrap_or(Value::Null);
    let text = |key: &str| v[key].as_str().unwrap_or_default().to_string();
    let mut status = CastStatus {
        active: v["active"].as_bool().unwrap_or(false),
        chosen_id: String::new(),
        name: text("name"),
        protocol: text("protocol"),
        state: text("state"),
        connecting: false,
        error: text("error"),
        searching: !offline && v["searching"].as_bool().unwrap_or(false),
        groups: Vec::new(),
        offline,
    };
    if offline {
        status.groups.push(Group {
            label: chilpa_chiltuipa_lang::t("Speakers on the network"),
            present: false,
            missing: chilpa_chiltuipa_lang::t("offline mode"),
            fidelity: String::new(),
            caveat: String::new(),
            outputs: Vec::new(),
        });
        return status;
    }
    let Some(entries) = v["entries"].as_array() else { return status };
    let mut in_speakers = false;
    let mut expect_heading = false;
    let mut current: Option<Group> = None;
    for entry in entries {
        let act = entry["act"].as_str().unwrap_or_default();
        if entry["separator"].as_bool().unwrap_or(false) {
            if let Some(group) = current.take() {
                status.groups.push(group);
            }
            in_speakers = true;
            expect_heading = true;
            continue;
        }
        if matches!(act, "address" | "discover" | "forget-pick" | "forget" | "forget-done") {
            if let Some(group) = current.take() {
                status.groups.push(group);
            }
            break;
        }
        if act == "local" || !in_speakers {
            continue;
        }
        if entry["note"].as_bool().unwrap_or(false) {
            let note = chilpa_chiltuipa_lang::translate(entry["text"].as_str().unwrap_or_default());
            if expect_heading {
                expect_heading = false;
                current = Some(Group { label: note, present: true, missing: String::new(), fidelity: String::new(), caveat: String::new(), outputs: Vec::new() });
            } else if let Some(group) = &mut current {
                group.caveat = note;
            }
            continue;
        }
        expect_heading = false;
        if act == "connect" {
            let protocol = entry["protocol"].as_str().unwrap_or_default();
            let raw_id = entry["id"].as_str().unwrap_or_default();
            if protocol.is_empty() || raw_id.is_empty() {
                continue;
            }
            let full_id = speaker_id(protocol, raw_id);
            if entry["checked"].as_bool().unwrap_or(false) {
                status.chosen_id = full_id.clone();
            }
            let item = Item {
                id: full_id,
                label: entry["text"].as_str().unwrap_or_default().to_string(),
                detail: entry["detail"].as_str().unwrap_or_default().to_string(),
                fidelity: String::new(),
            };
            if let Some(group) = &mut current {
                group.outputs.push(item);
            }
        }
    }
    if let Some(group) = current.take() {
        status.groups.push(group);
    }
    if status.chosen_id.is_empty() && status.active && !status.name.is_empty() {
        status.chosen_id = status
            .groups
            .iter()
            .flat_map(|g| g.outputs.iter())
            .find(|item| {
                item.label == status.name
                    && parse_speaker_id(&item.id).is_some_and(|(p, _)| {
                        p == status.protocol || cast_protocol_title(p) == status.protocol
                    })
            })
            .map(|item| item.id.clone())
            .unwrap_or_default();
    }
    status
}

/// Human-readable route label for a cast protocol.
pub fn cast_protocol_title(protocol: &str) -> String {
    match protocol {
        "upnp" | "dlna" => "DLNA / UPnP".into(),
        "cast" | "chromecast" => "Chromecast".into(),
        "bluos" => "BluOS".into(),
        other => other.into(),
    }
}

/// Route pair `(device, route)` shown in the player bar and `:outputs` summary while casting.
pub fn cast_route(cast: &CastStatus) -> (String, String) {
    let proto = cast_protocol_title(&cast.protocol);
    let route = if cast.state.is_empty() { proto } else { format!("{proto} · {}", chilpa_chiltuipa_lang::translate(&cast.state)) };
    (cast.name.clone(), route)
}

/// Translates the label of Chilpa's built-in virtual outputs (`system:default`, `file:capture`),
/// leaving real hardware device and speaker names untouched.
pub fn output_label(id: &str, label: &str) -> String {
    if matches!(id, "system:default" | "file:capture") {
        chilpa_chiltuipa_lang::translate(label)
    } else {
        label.to_string()
    }
}

/// Combines local computer stacks and discovered speaker groups, placing speakers below the computer outputs.
pub fn combine_groups(mut local: Vec<Group>, cast: &CastStatus) -> Vec<Group> {
    local.extend(cast.groups.iter().cloned());
    local
}

/// Resolves combined groups, active id, and route pair from local and cast snapshots.
pub fn resolve_all(local: Vec<Group>, cast: &CastStatus, chosen_local: String, local_route: (String, String)) -> (Vec<Group>, String, (String, String)) {
    let groups = combine_groups(local, cast);
    let (chosen, route) = if cast.active {
        let id = if !cast.chosen_id.is_empty() {
            cast.chosen_id.clone()
        } else {
            groups
                .iter()
                .flat_map(|g| g.outputs.iter())
                .find(|i| parse_speaker_id(&i.id).is_some_and(|(p, _)| p == cast.protocol || cast_protocol_title(p) == cast.protocol) && i.label == cast.name)
                .map(|i| i.id.clone())
                .unwrap_or_default()
        };
        (id, cast_route(cast))
    } else {
        let device = output_label(&chosen_local, &local_route.0);
        (chosen_local, (device, local_route.1))
    };
    (groups, chosen, route)
}

/// Reads computer stacks and network speakers together, returning `(groups, chosen_id, route, cast)`.
pub fn read_all(api: &Chilpa) -> (Vec<Group>, String, (String, String), CastStatus) {
    let local = read(api);
    let cast = read_cast_json(&api.cast_json(), api.offline());
    let (groups, chosen, route) = resolve_all(local, &cast, api.chosen_output().0, api.output_route());
    (groups, chosen, route, cast)
}

/// Strips surrounding whitespace and matching single/double quotes from an `:output NAME` argument.
pub fn clean_query(raw: &str) -> String {
    let t = raw.trim();
    if t.len() >= 2 && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\''))) {
        t[1..t.len() - 1].trim().to_string()
    } else {
        t.to_string()
    }
}

/// Resolves a listener-supplied name against computer outputs and network speakers.
pub fn match_name(groups: &[Group], raw: &str) -> NameMatch {
    let query = clean_query(raw);
    let lower = query.to_lowercase();
    let entries: Vec<(&Group, &Item)> = groups.iter().flat_map(|g| g.outputs.iter().map(move |i| (g, i))).collect();
    let mut label_counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (_, item) in &entries {
        *label_counts.entry(item.label.to_lowercase()).or_insert(0) += 1;
    }
    let display_of = |g: &Group, i: &Item| {
        if label_counts.get(&i.label.to_lowercase()).copied().unwrap_or(0) > 1 {
            format!("{} ({})", i.label, g.label)
        } else {
            i.label.clone()
        }
    };
    let available: Vec<String> = entries.iter().map(|(g, i)| display_of(g, i)).collect();
    if query.is_empty() {
        return NameMatch::NotFound { available };
    }
    let matches: Vec<(&Group, &Item)> = entries
        .iter()
        .copied()
        .filter(|(_, item)| item.label.to_lowercase() == lower || item.id == query)
        .collect();
    match matches.len() {
        0 => NameMatch::NotFound { available },
        1 => NameMatch::Found(matches[0].1.clone()),
        _ => NameMatch::Doubled {
            matching: matches.iter().map(|(g, i)| display_of(g, i)).collect(),
            available,
        },
    }
}

/// Formats a clear sentence when `:output NAME` fails to resolve uniquely.
pub fn name_error_sentence(query: &str, matched: &NameMatch) -> String {
    let join = |names: &[String]| names.join(", ");
    match matched {
        NameMatch::Found(_) => String::new(),
        NameMatch::Doubled { available, .. } => {
            chilpa_chiltuipa_lang::t_args("\"{}\" matches more than one output. Outputs there are: {}.", &[&clean_query(query), &join(available)])
        }
        NameMatch::NotFound { available } if available.is_empty() => {
            chilpa_chiltuipa_lang::t_args("No output named \"{}\". No outputs are available.", &[&clean_query(query)])
        }
        NameMatch::NotFound { available } => {
            chilpa_chiltuipa_lang::t_args("No output named \"{}\". Outputs there are: {}.", &[&clean_query(query), &join(available)])
        }
    }
}

fn translate_detail(detail: &str) -> String {
    if detail.is_empty() {
        return String::new();
    }
    detail
        .split(" · ")
        .map(|part| {
            let whole = chilpa_chiltuipa_lang::translate(part);
            if whole != part || !part.contains(" / ") {
                whole
            } else {
                part.split(" / ")
                    .map(chilpa_chiltuipa_lang::translate)
                    .collect::<Vec<_>>()
                    .join(" / ")
            }
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// What the engine's word means to a listener: whether this way to the sound card hands the music over bit for bit.
/// Empty for a word nobody knows, and for none: then nothing is promised and nothing is denied.
pub fn fidelity_words(word: &str) -> String {
    match word {
        "exact" => chilpa_chiltuipa_lang::t("unchanged (bit-perfect)"),
        "depends" => chilpa_chiltuipa_lang::t("unchanged when exclusive"),
        "never" => chilpa_chiltuipa_lang::t("may be converted"),
        _ => String::new(),
    }
}

/// Reads every stack and its outputs from the facade. An output has the word of its stack as listed here:
/// `Chilpa::fidelity_of` says "never" too of a stack that nobody has listed yet.
pub fn read(api: &Chilpa) -> Vec<Group> {
    api.stacks()
        .into_iter()
        .map(|stack| {
            let outputs = api
                .stack_outputs(&stack.key)
                .into_iter()
                .map(|o| Item {
                    fidelity: stack.fidelity.clone(),
                    label: output_label(&o.id, &o.label),
                    id: o.id,
                    detail: translate_detail(&o.detail),
                })
                .collect();
            Group {
                label: chilpa_chiltuipa_lang::translate(&stack.label),
                present: stack.present,
                missing: chilpa_chiltuipa_lang::translate(&stack.missing),
                fidelity: stack.fidelity,
                caveat: chilpa_chiltuipa_lang::translate(&stack.caveat),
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
        let mut model = Model { groups, cursor: None, chosen, route, notice: String::new(), room: 10 };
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
        let at = keep.as_ref().and_then(|id| self.items().position(|i| i.id == *id));
        // The output under the cursor went away: go to the one in use (or the first) and say so, so Enter never picks a device that was not seen.
        let fallback = self.items().position(|i| i.id == self.chosen).or(if self.count() > 0 { Some(0) } else { None });
        self.cursor = at.or(fallback);
        if keep.is_some() && at.is_none() {
            self.notice = match self.current() {
                Some(item) => chilpa_chiltuipa_lang::t_args("The output you were on is gone; the cursor is now on \"{}\".", &[&item.label]),
                None => chilpa_chiltuipa_lang::t("The output you were on is gone."),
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
                self.notice = chilpa_chiltuipa_lang::t("There is no output to use.");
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
            Input::Enter => return self.current().map_or(Request::Nothing, |i| Request::Use(i.id.clone())),
        }
        Request::Nothing
    }

    /// The first line of the page: what is in use, as `output_route` says.
    pub fn summary(&self) -> String {
        chilpa_chiltuipa_lang::t_args("In use: {} · {}", &[&self.route.0, &chilpa_chiltuipa_lang::translate_parts(&self.route.1)])
    }

    /// The lines that fit in `height`, and the index of the cursor row among them.
    pub fn lines(&mut self, height: usize) -> (Vec<Line>, Option<usize>) {
        self.room = height;
        let mut all = Vec::new();
        let mut seen = 0;
        let mut at = None;
        for g in &self.groups {
            let promise = fidelity_words(&g.fidelity);
            let heading = if !g.present {
                format!("{} ({})", g.label, chilpa_chiltuipa_lang::t_args("not here: {}", &[&g.missing]))
            } else if promise.is_empty() {
                g.label.clone()
            } else {
                format!("{}: {promise}", g.label)
            };
            all.push(Line::Heading(heading));
            if !g.caveat.is_empty() {
                all.push(Line::Note(g.caveat.clone()));
            }
            if g.present && g.outputs.is_empty() && !g.fidelity.is_empty() {
                all.push(Line::Note(chilpa_chiltuipa_lang::t("nothing is plugged into this stack")));
            }
            for item in &g.outputs {
                let selected = self.cursor == Some(seen);
                if selected {
                    at = Some(all.len());
                }
                let marks = if item.id == self.chosen { chilpa_chiltuipa_lang::t("in use") } else { String::new() };
                // The row says it as well: a screen reader reads the row under the cursor, not the heading above it.
                let text = [item.label.clone(), item.detail.clone(), fidelity_words(&item.fidelity)].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
                all.push(Line::Row { selected, text, marks });
                seen += 1;
            }
        }
        let start = at.map_or(0, |a| a.saturating_sub(height.saturating_sub(1)).max(a.saturating_sub(height / 2)).min(all.len().saturating_sub(height)));
        let end = (start + height).min(all.len());
        (all[start..end].to_vec(), at.map(|a| a - start))
    }
}

#[cfg(test)]
mod tests;
