//! The music servers page as data: the servers Chilpa lists, the steps of
//! adding one, and the password being typed.
//!
//! Nothing is stored or judged here. The rows are `Chilpa::servers()` as it
//! answers, the steps are `ServerSetup::step` as it reports them, and every
//! action is returned as a [`Request`] for the program to carry out through
//! the facade.
//!
//! Invariants: a password lives only in a [`Secret`], a buffer of fixed size
//! that never grows (so it is never copied by a reallocation), has no `Debug`
//! text, no `Clone`, no `Display`, and is wiped when dropped or emptied; it
//! leaves the page only through [`Model::with_secret`], into the facade's own
//! call, and is cleared as soon as the setup is past the sign-in, fails, ends
//! or the page closes; no request, notice or row carries it. Every text that
//! came from a server (names, products, addresses, errors, choices) is
//! stripped of control, bidirectional and zero-width characters, and an
//! address is drawn without its user, password, query and fragment, before
//! the page holds it. The typed address is cleared once the step is past.

use chilpa_api::{ServerRow, ServerSetup};

/// The most a typed field or password may hold, in bytes.
pub const MAX_FIELD: usize = 512;

/// A typed password. It cannot be printed, cloned or compared, never
/// reallocates, and its bytes are overwritten when it is dropped or emptied.
#[derive(Default)]
pub struct Secret(Vec<u8>);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(hidden)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.wipe();
    }
}

impl Secret {
    fn wipe(&mut self) {
        let mut bytes = std::mem::take(&mut self.0);
        let all = bytes.capacity();
        bytes.resize(all, 0);
        bytes.fill(0);
        std::hint::black_box(&bytes);
    }
    /// False when there is no more room: the character is refused.
    pub fn push(&mut self, c: char) -> bool {
        if self.0.capacity() == 0 {
            self.0 = Vec::with_capacity(MAX_FIELD);
        }
        if self.0.len() + c.len_utf8() > MAX_FIELD {
            return false;
        }
        let mut buf = [0u8; 4];
        self.0.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        buf.fill(0);
        true
    }
    /// Takes the last character away and overwrites its bytes.
    pub fn pop(&mut self) {
        let mut at = self.0.len();
        while at > 0 {
            at -= 1;
            if self.0[at] & 0xC0 != 0x80 {
                break;
            }
        }
        self.0[at..].fill(0);
        self.0.truncate(at);
    }
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or("")
    }
    /// How many characters, for the count.
    pub fn len(&self) -> usize {
        self.as_str().chars().count()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Whether a character may not reach the screen: controls, bidirectional controls, zero-width and soft-hyphen characters.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}' | '\u{00AD}' | '\u{061C}')
}

/// A text from a server or a file, without what could change how the screen reads.
pub fn clean(text: &str) -> String {
    text.chars().filter(|c| !hidden(*c)).collect()
}

/// An address without its user, password, query and fragment.
pub fn redact(address: &str) -> String {
    let (scheme, rest) = address
        .split_once("://")
        .map_or(("", address), |(s, r)| (s, r));
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let path = path.split(['?', '#']).next().unwrap_or("");
    if scheme.is_empty() {
        format!("{host}{path}")
    } else {
        format!("{scheme}://{host}{path}")
    }
}

/// A sentence with every address in it redacted.
pub fn redact_text(text: &str) -> String {
    text.split(' ')
        .map(|w| {
            if w.contains("://") {
                redact(w)
            } else {
                w.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A key of the page, independent of the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Char(char),
    Backspace,
    Up,
    Down,
    Tab,
    Enter,
    Esc,
}

/// What the page asks the program to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Nothing,
    Close,
    Sync(i64),
    Enable(i64, bool),
    /// Say what removing it takes with it, then ask (`Model::confirm_removal`).
    AskRemoval(i64),
    Remove(i64),
    /// `subsonic`, `jellyfin` or `plex`.
    Begin(&'static str),
    Address(String),
    /// Sign in with the typed password (read through `with_secret`).
    SignIn {
        user: String,
        as_key: bool,
    },
    SendPassword {
        user: String,
        only_here: bool,
    },
    Pick(String),
    Libraries(Vec<String>),
    CancelSetup,
}

/// What `ServerSetup` says that the page shows; no field holds a secret.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    pub name: String,
    pub error: String,
    pub busy: bool,
    pub product: String,
    pub code: String,
    pub link: String,
    pub api_key: bool,
    pub choices: Vec<(String, String, String)>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Mode {
    List,
    Kind,
    Remove(i64, String),
    Setup,
}

/// One server row as drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: i64,
    pub enabled: bool,
    pub name: String,
    /// Under the name: what it is, where it is, and how it stands.
    pub text: String,
    /// Words, never a colour alone: "does not answer", "off", "syncing", "plain http".
    pub marks: String,
}

#[derive(Debug, Default)]
pub struct Model {
    pub rows: Vec<Row>,
    /// The row under the cursor on the list.
    pub at: usize,
    /// The choice under the cursor on the servers and libraries steps.
    pub choice: usize,
    pub mode: Option<Mode>,
    pub step: Step,
    pub notice: String,
    /// Text typed at the address step; cleared once the step is past.
    pub field: String,
    pub user: String,
    secret: Secret,
    /// 0 user, 1 password, 2 the key switch.
    pub focus: usize,
    pub as_key: bool,
    pub picked: Vec<bool>,
}

pub fn rows(servers: &[ServerRow]) -> Vec<Row> {
    servers
        .iter()
        .map(|s| {
            let mut marks = Vec::new();
            if !s.enabled {
                marks.push(chilpa_i18n::t("off"));
            } else if s.syncing {
                marks.push(chilpa_i18n::t("syncing"));
            } else if !s.reachable {
                marks.push(chilpa_i18n::t("does not answer"));
            }
            if s.unencrypted {
                marks.push(chilpa_i18n::t("plain http"));
            }
            let (product, address) = (clean(&s.product), redact(&clean(&s.address)));
            let what = if product.is_empty() {
                address
            } else {
                format!("{product} · {address}")
            };
            Row {
                id: s.id,
                enabled: s.enabled,
                name: clean(&s.name),
                text: format!("{what} · {}", redact_text(&clean(&s.state))),
                marks: marks.join(", "),
            }
        })
        .collect()
}

/// A typed character into a field, refused when the field is full or the character cannot be shown.
fn typed(field: &mut String, c: char) {
    if !hidden(c) && field.len() + c.len_utf8() <= MAX_FIELD {
        field.push(c);
    }
}

impl Model {
    pub fn new(servers: &[ServerRow]) -> Self {
        Model {
            rows: rows(servers),
            mode: Some(Mode::List),
            ..Model::default()
        }
    }

    pub fn mode(&self) -> &Mode {
        self.mode.as_ref().unwrap_or(&Mode::List)
    }

    /// Whether a line of text is being typed.
    pub fn typing(&self) -> bool {
        matches!(self.mode(), Mode::Setup)
            && (self.step.name == "address" || self.step.name == "signin" && self.focus < 2)
    }

    /// Whether the page waits for a yes or a no: the removal, and sending the password itself.
    pub fn asking(&self) -> bool {
        match self.mode() {
            Mode::Remove(..) => true,
            Mode::Setup => self.step.name == "password" && !self.step.busy,
            _ => false,
        }
    }

    /// The row or the choice the cursor is on, on a step where the arrow keys move it.
    pub fn selected(&self) -> Option<usize> {
        match self.mode() {
            Mode::List if !self.rows.is_empty() => Some(self.at),
            Mode::Setup
                if !self.step.busy
                    && matches!(self.step.name.as_str(), "servers" | "libraries") =>
            {
                Some(self.choice)
            }
            _ => None,
        }
    }

    /// Whether the choices are ticked, any number of them, and Enter goes on.
    pub fn ticks(&self) -> bool {
        matches!(self.mode(), Mode::Setup) && self.step.name == "libraries"
    }

    /// What a listener has to hear to know what the page waits for: the question, the step, the field; empty on a
    /// row, which speaks for itself. An error of the step comes first.
    pub fn prompt(&self) -> String {
        let ask = match (self.mode(), self.step.name.as_str()) {
            (Mode::List, _) if self.rows.is_empty() => {
                chilpa_i18n::t("No servers yet. Press a to add one.")
            }
            (Mode::List, _) => String::new(),
            (Mode::Kind, _) => self.keys(),
            (Mode::Remove(_, text), _) => text.clone(),
            (Mode::Setup, _) if self.step.busy => chilpa_i18n::t("Working…"),
            (Mode::Setup, "address") => chilpa_i18n::t("Address of the server:"),
            (Mode::Setup, "signin") => match self.focus {
                0 => chilpa_i18n::t("User:"),
                1 => chilpa_i18n::t("Password:"),
                _ => format!(
                    "{} {}",
                    chilpa_i18n::t("The password is an API key (Space turns it on):"),
                    if self.as_key {
                        chilpa_i18n::t("yes")
                    } else {
                        chilpa_i18n::t("no")
                    }
                ),
            },
            (Mode::Setup, "password") => format!(
                "{} {}",
                chilpa_i18n::t(
                    "This server reads only the password itself. Send it, on this network only?"
                ),
                self.keys()
            ),
            (Mode::Setup, "code") => format!(
                "{} {}. {} {}",
                chilpa_i18n::t("Code:"),
                self.step.code,
                chilpa_i18n::t("Enter it at:"),
                self.step.link
            ),
            _ => String::new(),
        };
        match (self.mode(), self.step.error.as_str()) {
            (Mode::Setup, error) if !error.is_empty() => {
                format!("{}. {ask}", error.trim_end_matches('.'))
            }
            _ => ask,
        }
    }

    pub fn current(&self) -> Option<&Row> {
        self.rows.get(self.at)
    }

    /// The name of a server for a notice.
    pub fn name_of(&self, id: i64) -> String {
        self.rows
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.name.clone())
            .unwrap_or_default()
    }

    /// The password, to hand to the facade's own call and nowhere else.
    pub fn with_secret<R>(&self, f: impl FnOnce(&str) -> R) -> R {
        f(self.secret.as_str())
    }

    pub fn secret_len(&self) -> usize {
        self.secret.len()
    }

    /// The servers again, from the facade. A removal being asked about for a server that is gone is dropped.
    pub fn update(&mut self, servers: &[ServerRow]) -> bool {
        let id = self.current().map(|r| r.id);
        let rows = rows(servers);
        if rows == self.rows {
            return false;
        }
        self.rows = rows;
        self.at = id
            .and_then(|id| self.rows.iter().position(|r| r.id == id))
            .unwrap_or(self.at)
            .min(self.rows.len().saturating_sub(1));
        if let Mode::Remove(asked, _) = self.mode() {
            if !self.rows.iter().any(|r| r.id == *asked) {
                self.mode = Some(Mode::List);
                self.notice = chilpa_i18n::t("The server is gone from the list.");
            }
        }
        true
    }

    /// The setup as the facade reports it. A setup that ended brings the list
    /// back; one past the sign-in lets go of the password.
    pub fn follow(&mut self, setup: &ServerSetup) -> bool {
        if !matches!(self.mode(), Mode::Setup) {
            return false;
        }
        let step = Step {
            name: setup.step.clone(),
            error: redact_text(&clean(&setup.error)),
            busy: setup.busy,
            product: clean(&setup.product),
            code: clean(&setup.code),
            link: redact(&clean(&setup.link)),
            api_key: setup.api_key,
            choices: setup
                .choices
                .iter()
                .map(|(a, b, c)| (a.clone(), clean(b), clean(c)))
                .collect(),
        };
        if step == self.step {
            return false;
        }
        if matches!(step.name.as_str(), "servers" | "libraries") && self.step.name != step.name {
            self.picked = vec![true; step.choices.len()];
            self.choice = 0;
        }
        if (!step.error.is_empty() && step.error != self.step.error)
            || !matches!(step.name.as_str(), "signin" | "password")
        {
            self.secret.wipe();
        }
        if step.name != "address" {
            self.field.clear();
        }
        match step.name.as_str() {
            "idle" => self.mode = Some(Mode::List),
            "done" => {
                self.notice = chilpa_i18n::t_args("Added \"{}\".", &[&step.product]);
                self.mode = Some(Mode::List);
            }
            _ => {}
        }
        self.step = step;
        true
    }

    /// What removing the server takes with it, from `Chilpa::server_removal` (JSON), asked for before it goes. When the
    /// library could not say it (the facade answers with an empty text), nothing is asked: zeros would be a lie.
    pub fn confirm_removal(&mut self, id: i64, json: &str) {
        let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
        if ["tracks", "albums", "playlists", "plays", "touched"]
            .iter()
            .any(|k| v.get(k).and_then(serde_json::Value::as_i64).is_none())
        {
            self.notice = chilpa_i18n::t_args("What leaves the library with \"{}\" could not be read, so nothing was removed. Try again.", &[&self.name_of(id)]);
            return;
        }
        let n = |k: &str| {
            v.get(k)
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0)
                .to_string()
        };
        let mut text = chilpa_i18n::t_args(
            "Remove \"{}\"? These leave the library: tracks {}, albums {}, playlists {}, plays {}.",
            &[
                &self.name_of(id),
                &n("tracks"),
                &n("albums"),
                &n("playlists"),
                &n("plays"),
            ],
        );
        if v.get("touched")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0)
            > 0
        {
            text.push(' ');
            text.push_str(&chilpa_i18n::t(
                "Playlists of yours that hold its songs lose them.",
            ));
        }
        text.push(' ');
        text.push_str(&chilpa_i18n::t("y removes, any other key keeps it."));
        self.mode = Some(Mode::Remove(id, text));
    }

    fn start(&mut self, provider: &'static str) -> Request {
        self.field.clear();
        self.user.clear();
        self.secret.wipe();
        self.focus = 0;
        self.as_key = false;
        self.step = Step {
            name: if provider == "plex" {
                "code"
            } else {
                "address"
            }
            .into(),
            ..Step::default()
        };
        self.mode = Some(Mode::Setup);
        Request::Begin(provider)
    }

    pub fn input(&mut self, input: Input) -> Request {
        match self.mode.take().unwrap_or(Mode::List) {
            Mode::List => {
                self.mode = Some(Mode::List);
                self.list_input(input)
            }
            Mode::Kind => {
                self.mode = Some(Mode::List);
                match input {
                    Input::Char('1') => self.start("subsonic"),
                    Input::Char('2') => self.start("jellyfin"),
                    Input::Char('3') => self.start("plex"),
                    Input::Esc => Request::Nothing,
                    _ => {
                        self.mode = Some(Mode::Kind);
                        Request::Nothing
                    }
                }
            }
            Mode::Remove(id, _) => {
                self.mode = Some(Mode::List);
                if input == Input::Char('y') {
                    Request::Remove(id)
                } else {
                    self.notice = chilpa_i18n::t_args("Kept \"{}\".", &[&self.name_of(id)]);
                    Request::Nothing
                }
            }
            Mode::Setup => {
                self.mode = Some(Mode::Setup);
                self.setup_input(input)
            }
        }
    }

    fn list_input(&mut self, input: Input) -> Request {
        let last = self.rows.len().saturating_sub(1);
        let id = self.current().map(|r| (r.id, r.enabled));
        match input {
            Input::Up | Input::Char('k') => self.at = self.at.saturating_sub(1),
            Input::Down | Input::Char('j') => self.at = (self.at + 1).min(last),
            Input::Char('a') => self.mode = Some(Mode::Kind),
            Input::Char('s') => match id {
                Some((_, false)) => {
                    self.notice = chilpa_i18n::t_args(
                        "\"{}\" is off. Turn it on with d to sync it.",
                        &[&self.current().map(|r| r.name.clone()).unwrap_or_default()],
                    );
                    return Request::Nothing;
                }
                Some((id, true)) => return Request::Sync(id),
                None => return Request::Nothing,
            },
            Input::Char('d') => {
                return id.map_or(Request::Nothing, |(id, on)| Request::Enable(id, !on))
            }
            Input::Char('x') => {
                return id.map_or(Request::Nothing, |(id, _)| Request::AskRemoval(id))
            }
            Input::Esc | Input::Char('q') => return Request::Close,
            _ => {}
        }
        Request::Nothing
    }

    /// Back to the list; nothing that was typed stays.
    fn cancel(&mut self) -> Request {
        self.secret.wipe();
        self.field.clear();
        self.user.clear();
        self.mode = Some(Mode::List);
        Request::CancelSetup
    }

    fn setup_input(&mut self, input: Input) -> Request {
        if input == Input::Esc {
            return self.cancel();
        }
        if self.step.busy {
            return Request::Nothing;
        }
        let last = self.step.choices.len().saturating_sub(1);
        match self.step.name.as_str() {
            "address" => match input {
                Input::Char(c) => typed(&mut self.field, c),
                Input::Backspace => {
                    self.field.pop();
                }
                Input::Enter if !self.field.trim().is_empty() => {
                    return Request::Address(self.field.trim().to_string())
                }
                _ => {}
            },
            "signin" => {
                let slots = if self.step.api_key { 3 } else { 2 };
                match (input, self.focus) {
                    (Input::Tab | Input::Down, _) => self.focus = (self.focus + 1) % slots,
                    (Input::Up, _) => self.focus = (self.focus + slots - 1) % slots,
                    (Input::Char(' '), 2) => self.as_key = !self.as_key,
                    (Input::Char(c), 0) => typed(&mut self.user, c),
                    (Input::Char(c), 1) => {
                        if !hidden(c) {
                            self.secret.push(c);
                        }
                    }
                    (Input::Backspace, 0) => {
                        self.user.pop();
                    }
                    (Input::Backspace, 1) => self.secret.pop(),
                    (Input::Enter, _) if !self.secret.is_empty() => {
                        return Request::SignIn {
                            user: self.user.clone(),
                            as_key: self.as_key,
                        }
                    }
                    _ => {}
                }
            }
            "password" => match input {
                Input::Char('y') => {
                    return Request::SendPassword {
                        user: self.user.clone(),
                        only_here: true,
                    }
                }
                Input::Char('n') => return self.cancel(),
                _ => {}
            },
            "servers" => match input {
                Input::Up => self.choice = self.choice.saturating_sub(1),
                Input::Down => self.choice = (self.choice + 1).min(last),
                Input::Enter => {
                    return self
                        .step
                        .choices
                        .get(self.choice)
                        .map_or(Request::Nothing, |c| Request::Pick(c.0.clone()))
                }
                _ => {}
            },
            "libraries" => match input {
                Input::Up => self.choice = self.choice.saturating_sub(1),
                Input::Down => self.choice = (self.choice + 1).min(last),
                Input::Char(' ') => {
                    if let Some(p) = self.picked.get_mut(self.choice) {
                        *p = !*p;
                    }
                }
                Input::Enter => {
                    let ids: Vec<String> = self
                        .step
                        .choices
                        .iter()
                        .zip(&self.picked)
                        .filter(|(_, p)| **p)
                        .map(|(c, _)| c.0.clone())
                        .collect();
                    if ids.is_empty() {
                        self.notice = chilpa_i18n::t("Choose at least one library.");
                    } else {
                        return Request::Libraries(ids);
                    }
                }
                _ => {}
            },
            _ => {}
        }
        Request::Nothing
    }

    /// The words of the page under its title: what the keys do now.
    pub fn keys(&self) -> String {
        match (self.mode(), self.step.name.as_str()) {
            (Mode::List, _) => {
                chilpa_i18n::t("↑↓ move · a add · s sync · d turn off or on · x remove · Esc close")
            }
            (Mode::Kind, _) => chilpa_i18n::t(
                "1 Navidrome or another OpenSubsonic server · 2 Jellyfin · 3 Plex · Esc back",
            ),
            (Mode::Remove(..), _) => chilpa_i18n::t("y removes · any other key keeps it"),
            (Mode::Setup, "libraries") => {
                chilpa_i18n::t("↑↓ move · Space choose · Enter add the server · Esc cancel")
            }
            (Mode::Setup, "servers") => chilpa_i18n::t("↑↓ move · Enter choose · Esc cancel"),
            (Mode::Setup, "password") => chilpa_i18n::t("y sends the password · n cancels"),
            (Mode::Setup, "code") => {
                chilpa_i18n::t("Waiting for the code to be entered · Esc cancel")
            }
            (Mode::Setup, _) => chilpa_i18n::t("Enter go on · Tab next field · Esc cancel"),
        }
    }
}

#[cfg(test)]
mod tests;
