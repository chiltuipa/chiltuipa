//! The pages that lie over the tab (settings, outputs, plugins, music servers, folders, blacklist, radio, DJ mode)
//! as one kind of thing: which one is open, that there is never a second one under it, the single key
//! contract that lets everywhere-actions through on every page, and what the keys and the mouse do.
//!
//! Invariants: at most one of these pages is open; the one contract (`contract_action`) decides every key
//! on every page and in the immersive view over a page, asking Chilpa's keymap through `Chilpa` (`Scope::Mini`
//! for `Scope::Both`, `shortcut_shown` for `EXTRA_EVERYWHERE`, `Scope::Window` only for multi-key contract
//! sequences like `gt`/`gT`); only three exceptions hold a contract key back: (a) text is being typed,
//! (b) a question is open (except quit, and `commands.open`/`ui.showShortcuts` on a plugins question),
//! (c) an unshifted letter or navigation key that the page shows in its key line (`page_own_hints`);
//! every page's key line is built from that same `page_own_hints` table so the two cannot differ;
//! when what lies under the page changes (another tab, another page of the tab), it is closed;
//! sheets (queue, lyrics, keys, immersive) opened from a page leave it intact and return to the same row.

use super::App;
use chilpa_api::{Pressed, Scope};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use serde_json::Value;

/// Every full overlay page that can lie over the tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FullPage {
    Settings,
    Outputs,
    Plugins,
    Servers,
    Folders,
    Blacklist,
    Radio,
    Dj,
}

/// All full overlay pages, for exhaustive checks and table tests.
pub const ALL_PAGES: [FullPage; 8] = [
    FullPage::Settings,
    FullPage::Outputs,
    FullPage::Plugins,
    FullPage::Servers,
    FullPage::Folders,
    FullPage::Blacklist,
    FullPage::Radio,
    FullPage::Dj,
];

/// Contract actions beyond Chilpa's `Scope::Both`.
/// `Scope::Both` itself is queried directly through `api.key_pressed_in(Scope::Mini, ...)`
/// so Chilpa's own table is never copied here.
pub const EXTRA_EVERYWHERE: &[&str] = &[
    "ui.queue",
    "ui.lyrics",
    "ui.showShortcuts",
    "commands.open",
    "nav.newTab",
    "nav.closeTab",
    "nav.nextTab",
    "nav.previousTab",
    "nav.quit",
];

/// A single key pattern a page claims for itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KeySpec {
    code: KeyCode,
    modifiers: KeyModifiers,
}

const fn key(code: KeyCode) -> KeySpec {
    KeySpec { code, modifiers: KeyModifiers::NONE }
}

const fn alt(code: KeyCode) -> KeySpec {
    KeySpec { code, modifiers: KeyModifiers::ALT }
}

const MOVE_FULL: &[KeySpec] = &[
    key(KeyCode::Up),
    key(KeyCode::Down),
    key(KeyCode::PageUp),
    key(KeyCode::PageDown),
    key(KeyCode::Home),
    key(KeyCode::End),
];
const MOVE_UD: &[KeySpec] = &[key(KeyCode::Up), key(KeyCode::Down)];
const ALT_UD: &[KeySpec] = &[alt(KeyCode::Up), alt(KeyCode::Down)];
const SETTINGS_CHANGE: &[KeySpec] = &[key(KeyCode::Enter), key(KeyCode::Left), key(KeyCode::Right)];
const ENTER: &[KeySpec] = &[key(KeyCode::Enter)];
const ENTER_RIGHT: &[KeySpec] = &[key(KeyCode::Enter), key(KeyCode::Right)];
const LEFT_BS: &[KeySpec] = &[key(KeyCode::Left), key(KeyCode::Backspace)];
const ESC: &[KeySpec] = &[key(KeyCode::Esc)];
const ESC_LEFT: &[KeySpec] = &[key(KeyCode::Esc), key(KeyCode::Left)];
const TAB: &[KeySpec] = &[key(KeyCode::Tab)];
const LIST_LR: &[KeySpec] = &[key(KeyCode::Left), key(KeyCode::Right), key(KeyCode::Tab), key(KeyCode::BackTab)];
const SPACE: &[KeySpec] = &[key(KeyCode::Char(' '))];
const SLASH: &[KeySpec] = &[key(KeyCode::Char('/'))];
const K_A: &[KeySpec] = &[key(KeyCode::Char('a'))];
const K_CAP_A: &[KeySpec] = &[key(KeyCode::Char('A'))];
const K_C: &[KeySpec] = &[key(KeyCode::Char('c'))];
const K_CAP_C: &[KeySpec] = &[key(KeyCode::Char('C'))];
const K_D: &[KeySpec] = &[key(KeyCode::Char('d'))];
const K_D_DEL: &[KeySpec] = &[key(KeyCode::Char('d')), key(KeyCode::Delete)];
const K_E: &[KeySpec] = &[key(KeyCode::Char('e'))];
const K_I: &[KeySpec] = &[key(KeyCode::Char('i'))];
const K_I_ENTER: &[KeySpec] = &[key(KeyCode::Char('i')), key(KeyCode::Enter)];
const K_O: &[KeySpec] = &[key(KeyCode::Char('o'))];
const K_R: &[KeySpec] = &[key(KeyCode::Char('r'))];
const K_CAP_R: &[KeySpec] = &[key(KeyCode::Char('R'))];
const K_S: &[KeySpec] = &[key(KeyCode::Char('s'))];
const K_U_DEL: &[KeySpec] = &[key(KeyCode::Char('u')), key(KeyCode::Delete)];
const K_CAP_U: &[KeySpec] = &[key(KeyCode::Char('U'))];
const K_CAP_U_ENTER: &[KeySpec] = &[key(KeyCode::Char('U')), key(KeyCode::Enter)];
const K_W: &[KeySpec] = &[key(KeyCode::Char('w'))];
const K_X: &[KeySpec] = &[key(KeyCode::Char('x'))];
const K_Z: &[KeySpec] = &[key(KeyCode::Char('z'))];
const K_1: &[KeySpec] = &[key(KeyCode::Char('1'))];
const K_2: &[KeySpec] = &[key(KeyCode::Char('2'))];
const K_3: &[KeySpec] = &[key(KeyCode::Char('3'))];
const SIGNIN_TOGGLE: &[KeySpec] = &[key(KeyCode::Tab), key(KeyCode::Up), key(KeyCode::Down), key(KeyCode::Char(' ')), key(KeyCode::Enter), key(KeyCode::Esc)];
const NONE: &[KeySpec] = &[];

fn matches_spec(event: &KeyEvent, spec: &KeySpec) -> bool {
    if spec.modifiers.is_empty() {
        if event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return false;
        }
        match (event.code, spec.code) {
            (KeyCode::BackTab, KeyCode::BackTab) => true,
            (KeyCode::Char(a), KeyCode::Char(b)) if b.is_ascii_uppercase() => a == b,
            (a, b) => a == b && !event.modifiers.contains(KeyModifiers::SHIFT),
        }
    } else {
        event.code == spec.code && event.modifiers == spec.modifiers
    }
}

/// Pairs each key slice with its matching `" · "` segment from a translated key line.
fn zip_hints(line: &str, keys: &[&'static [KeySpec]]) -> Vec<(&'static [KeySpec], String)> {
    line.split(" · ")
        .enumerate()
        .map(|(at, part)| (keys.get(at).copied().unwrap_or(NONE), part.to_string()))
        .collect()
}

/// Continuous actions that repeat while a key is held down.
fn repeats_action(action: &str) -> bool {
    matches!(
        action,
        "playback.volumeUp" | "playback.volumeDown"
            | "playback.seekForward" | "playback.seekBack"
            | "focus.seekForward" | "focus.seekBack"
            | "focus.seekForwardLong" | "focus.seekBackLong"
    )
}

/// What the single key contract decided for a key pressed on a full page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ContractDecision {
    Run(&'static str),
    QuitChord,
    Pending,
    Swallow,
    Page,
}

impl App {
    /// Which full overlay page is open right now, if any.
    pub fn active_full_page(&self) -> Option<FullPage> {
        if self.settings.is_some() {
            Some(FullPage::Settings)
        } else if self.outputs.is_some() {
            Some(FullPage::Outputs)
        } else if self.plugins.is_some() {
            Some(FullPage::Plugins)
        } else if self.servers_page.is_some() {
            Some(FullPage::Servers)
        } else if self.folders.is_some() {
            Some(FullPage::Folders)
        } else if self.blocklist.is_some() {
            Some(FullPage::Blacklist)
        } else if self.radio_page.is_some() {
            Some(FullPage::Radio)
        } else if self.dj_page.is_some() {
            Some(FullPage::Dj)
        } else {
            None
        }
    }

    /// Closes every page that lies over the tab, and what else is open over it (the cover view too), before another page opens.
    pub(super) fn close_pages(&mut self) {
        self.leave_page();
        self.sheet = None;
        self.menu = None;
        self.picker = None;
        self.confirm = None;
        self.queue = None;
        self.immersive = false;
        self.pending_tune = None;
        if std::mem::take(&mut self.rating.waiting) {
            self.notice.clear();
        }
    }

    /// Closes the open page, and the sheet above it, because what lies under it is about to change and must be seen.
    pub(super) fn leave_page(&mut self) {
        self.question_seen = false;
        self.settings_behind = None;
        if self.active_full_page().is_none() {
            return;
        }
        if self.outputs.is_some() {
            self.close_outputs();
        }
        if self.servers_page.is_some() {
            self.close_servers();
        }
        if self.plugins.is_some() {
            self.close_plugins();
        }
        self.settings = None;
        self.folders = None;
        self.blocklist = None;
        self.radio_page = None;
        self.dj_page = None;
        self.sheet = None;
    }

    /// Whether the open page is currently reading typed text (exception (a)).
    fn page_typing(&self) -> bool {
        self.settings.as_ref().is_some_and(|p| matches!(p.mode(), chilpa_chiltuipa_settings::Mode::Search | chilpa_chiltuipa_settings::Mode::Type))
            || self.servers_page.as_ref().is_some_and(|p| p.typing())
            || self.plugins.as_ref().is_some_and(|p| p.typing())
            || self.blocklist.as_ref().is_some_and(|p| p.typing)
            || self.radio_page.as_ref().is_some_and(|p| p.typing())
    }

    /// The single table pairing each page's own keys with the segments of its key line.
    /// Both `page_key_line` and `page_owns_key` read this exact table so the two cannot differ.
    fn page_own_hints(&self, page: FullPage) -> Vec<(&'static [KeySpec], String)> {
        match page {
            FullPage::Settings => {
                let Some(p) = &self.settings else { return Vec::new() };
                match p.mode() {
                    chilpa_chiltuipa_settings::Mode::Search | chilpa_chiltuipa_settings::Mode::Ask => Vec::new(),
                    chilpa_chiltuipa_settings::Mode::Type => zip_hints(&crate::lang::t("type · Enter save · Esc cancel"), &[]),
                    chilpa_chiltuipa_settings::Mode::List if p.current().is_some_and(|e| e.kind == chilpa_chiltuipa_settings::Kind::Link) => zip_hints(
                        &crate::lang::t("↑↓ move · Enter open the page · / search · Esc close"),
                        &[MOVE_FULL, SETTINGS_CHANGE, SLASH, ESC],
                    ),
                    chilpa_chiltuipa_settings::Mode::List => zip_hints(
                        &self.api.t("↑↓ move · Enter change · / search · Esc close"),
                        &[MOVE_FULL, SETTINGS_CHANGE, SLASH, ESC],
                    ),
                }
            }
            FullPage::Outputs => zip_hints(
                "↑↓ move · Enter use · Esc close",
                &[MOVE_FULL, ENTER, ESC],
            ),
            FullPage::Plugins => {
                let Some(p) = &self.plugins else { return Vec::new() };
                let line = p.keys_hint();
                if p.asking() || p.typing() {
                    return zip_hints(&line, &[]);
                }
                match line.as_str() {
                    _ if p.in_settings() => zip_hints(&line, &[MOVE_FULL, TAB, SETTINGS_CHANGE, K_C, ESC]),
                    _ if p.in_repositories() => zip_hints(&line, &[MOVE_FULL, K_A, K_R, K_U_DEL, ESC]),
                    _ if p.in_narrow_right() => match p.tab() {
                        chilpa_chiltuipa_plugins::Tab::Installed => zip_hints(&line, &[MOVE_FULL, K_E, K_S, K_U_DEL, ESC]),
                        chilpa_chiltuipa_plugins::Tab::Catalog => zip_hints(&line, &[MOVE_FULL, K_I, SLASH, ESC]),
                        chilpa_chiltuipa_plugins::Tab::Updates => zip_hints(&line, &[MOVE_FULL, K_CAP_U, K_C, SPACE, ESC]),
                    },
                    _ if p.narrow() => match p.tab() {
                        chilpa_chiltuipa_plugins::Tab::Installed => zip_hints(&line, &[MOVE_FULL, TAB, ENTER, K_E, K_S, K_U_DEL, K_Z, K_CAP_R, ESC]),
                        chilpa_chiltuipa_plugins::Tab::Catalog => zip_hints(&line, &[MOVE_FULL, TAB, ENTER, K_I, SLASH, K_Z, K_CAP_R, ESC]),
                        chilpa_chiltuipa_plugins::Tab::Updates => zip_hints(&line, &[MOVE_FULL, TAB, ENTER, K_CAP_U, K_C, SPACE, ESC]),
                    },
                    _ => match p.tab() {
                        chilpa_chiltuipa_plugins::Tab::Installed => zip_hints(&line, &[MOVE_FULL, TAB, ENTER, K_S, K_U_DEL, K_Z, K_CAP_R, ESC]),
                        chilpa_chiltuipa_plugins::Tab::Catalog => zip_hints(&line, &[MOVE_FULL, TAB, K_I_ENTER, SLASH, K_Z, K_CAP_R, ESC]),
                        chilpa_chiltuipa_plugins::Tab::Updates => zip_hints(&line, &[MOVE_FULL, TAB, K_CAP_U_ENTER, K_C, SPACE, ESC]),
                    },
                }
            }
            FullPage::Servers => {
                let Some(p) = &self.servers_page else { return Vec::new() };
                let line = p.keys();
                match (p.mode(), p.step.name.as_str()) {
                    (chilpa_chiltuipa_serverlist::Mode::List, _) => zip_hints(&line, &[MOVE_UD, K_A, K_S, K_D, K_X, ESC]),
                    (chilpa_chiltuipa_serverlist::Mode::Kind, _) => zip_hints(&line, &[K_1, K_2, K_3, ESC]),
                    (chilpa_chiltuipa_serverlist::Mode::Remove(..), _) => zip_hints(&line, &[]),
                    (chilpa_chiltuipa_serverlist::Mode::Setup, "libraries") => zip_hints(&line, &[MOVE_UD, SPACE, ENTER, ESC]),
                    (chilpa_chiltuipa_serverlist::Mode::Setup, "servers") => zip_hints(&line, &[MOVE_UD, ENTER, ESC]),
                    (chilpa_chiltuipa_serverlist::Mode::Setup, "password") => zip_hints(&line, &[]),
                    (chilpa_chiltuipa_serverlist::Mode::Setup, "code") => zip_hints(&line, &[NONE, ESC]),
                    (chilpa_chiltuipa_serverlist::Mode::Setup, "signin") if !p.typing() => zip_hints(&line, &[SIGNIN_TOGGLE, SIGNIN_TOGGLE, ESC]),
                    (chilpa_chiltuipa_serverlist::Mode::Setup, _) => zip_hints(&line, &[]),
                }
            }
            FullPage::Folders => {
                let Some(p) = &self.folders else { return Vec::new() };
                if p.asking() {
                    return zip_hints(&self.api.t("y yes · n or Esc no"), &[]);
                }
                zip_hints(
                    &self.api.t("↑↓ move · Enter open or play · ← up · a add · r read folder · R read all · s schedule · d take out · Esc close"),
                    &[MOVE_FULL, ENTER_RIGHT, LEFT_BS, K_A, K_R, K_CAP_R, K_S, K_D_DEL, ESC],
                )
            }
            FullPage::Blacklist => {
                let Some(p) = &self.blocklist else { return Vec::new() };
                if p.asking() {
                    return zip_hints(&self.api.t("y yes · n or Esc no"), &[]);
                }
                if p.typing {
                    return zip_hints(&self.api.t("type to search · Enter done · Esc clear"), &[]);
                }
                zip_hints(
                    &self.api.t("↑↓ move · ←→ list · u take off · C clear · s on or off · Esc close"),
                    &[MOVE_FULL, LIST_LR, K_U_DEL, K_CAP_C, K_S, ESC],
                )
            }
            FullPage::Dj => zip_hints(
                &chilpa_i18n::t("↑↓ move · o on or off · c change now · w later · a another kind · x leave out · Esc close"),
                &[MOVE_FULL, K_O, K_C, K_W, K_A, K_X, ESC],
            ),
            FullPage::Radio => {
                let Some(p) = &self.radio_page else { return Vec::new() };
                match &p.mode {
                    super::radio::RadioMode::ConfirmRemove => zip_hints(&crate::lang::t("y remove · n or Esc keep"), &[]),
                    super::radio::RadioMode::Rename { .. } | super::radio::RadioMode::AddUrl { .. } => zip_hints(&crate::lang::t("type · Enter save · Esc cancel"), &[]),
                    super::radio::RadioMode::SearchForm { .. } => zip_hints(&crate::lang::t("Tab field · Enter search · Esc back"), &[]),
                    super::radio::RadioMode::SearchResults { .. } => zip_hints(
                        &crate::lang::t("↑↓ move · Enter play · a save · s search again · Esc back"),
                        &[MOVE_UD, ENTER, K_A, K_S, ESC_LEFT],
                    ),
                    super::radio::RadioMode::List => {
                        let mut hints = zip_hints(
                            &crate::lang::t("↑↓ move · Enter play · Space stop/start · a save playing · A add address · e rename · Alt+↑↓ order · d remove · s search · Esc close"),
                            &[MOVE_UD, ENTER, SPACE, K_A, K_CAP_A, K_E, ALT_UD, K_D_DEL, K_S, ESC_LEFT],
                        );
                        // With no station as the source, Space is not the radio's key: both its hint and its claim go.
                        if self.radio_active_url().is_none() && hints.len() > 2 {
                            hints.remove(2);
                        }
                        hints
                    }
                }
            }
        }
    }

    /// The key line shown at the bottom for `page`, built directly from `page_own_hints`.
    pub(super) fn page_key_line(&self, page: FullPage) -> String {
        self.page_own_hints(page)
            .into_iter()
            .map(|(_, text)| text)
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// Whether the open page claims `event` in its key line (exception (c)).
    fn page_owns_key(&self, event: &KeyEvent) -> bool {
        let Some(page) = self.active_full_page() else { return false };
        self.page_own_hints(page)
            .iter()
            .any(|(specs, _)| specs.iter().any(|spec| matches_spec(event, spec)))
    }

    /// Queries Chilpa's `Scope::Both` table via `Scope::Mini` without touching pending vi sequences.
    fn both_scope_action(&mut self, event: &KeyEvent) -> Option<&'static str> {
        let key = crate::keys::to_qt(event)?;
        match self.api.key_pressed_in(Scope::Mini, key.key, key.modifiers, &key.text, false) {
            Pressed::Run(id) if !id.starts_with("mini.") => Some(id),
            _ => None,
        }
    }

    /// Matches `event` against `EXTRA_EVERYWHERE` using Chilpa's active bindings without touching vi sequences.
    fn extra_everywhere_action(&mut self, event: &KeyEvent) -> Option<&'static str> {
        let pressed = crate::keys::shown(event)?;
        EXTRA_EVERYWHERE
            .iter()
            .copied()
            .find(|id| self.api.shortcut_shown(id) == pressed)
    }

    /// Whether `event` is the first key of a multi-key binding in `EXTRA_EVERYWHERE` (such as `gt`/`gT` in vi).
    fn starts_extra_sequence(&mut self, event: &KeyEvent) -> bool {
        if !event.modifiers.is_empty() {
            return false;
        }
        let KeyCode::Char(c) = event.code else { return false };
        EXTRA_EVERYWHERE.iter().any(|id| {
            let shown = crate::keys::typed(&self.api.shortcut_shown(id));
            shown.chars().count() > 1 && shown.starts_with(c)
        })
    }

    /// Whether `action` is in the everywhere contract (Chilpa's `Scope::Both` or `EXTRA_EVERYWHERE`).
    fn is_contract_id(&mut self, action: &str, event: &KeyEvent) -> bool {
        EXTRA_EVERYWHERE.contains(&action) || self.both_scope_action(event) == Some(action)
    }

    /// The single decision function for every key on a full page.
    fn contract_action(&mut self, event: &KeyEvent, chord: bool) -> ContractDecision {
        if event.code == KeyCode::Char('c') && event.modifiers == KeyModifiers::CONTROL {
            return ContractDecision::QuitChord;
        }
        if event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            let scope = if self.immersive { Scope::Immersive } else { Scope::Window };
            if self.pressed(scope, event) == Pressed::Run("nav.quit") {
                return if event.kind == KeyEventKind::Press { ContractDecision::Run("nav.quit") } else { ContractDecision::Swallow };
            }
        }
        // Exception (a): while text is being typed, letters and editing keys belong to the text field.
        if self.page_typing() {
            return ContractDecision::Page;
        }
        // The same while a music server is being added: every step has keys of its own, and while the server is asked
        // only Esc does something. What is typed too early (a password, maybe) must not become a command.
        if self.servers_page.as_ref().is_some_and(|p| *p.mode() != chilpa_chiltuipa_serverlist::Mode::List) {
            return ContractDecision::Page;
        }
        // Exception (b): while a question is open, hold back contract keys (except quit above, and
        // commands.open / ui.showShortcuts on the plugins page's question).
        if self.page_asks() {
            if self.plugins.as_ref().is_some_and(|p| p.asking()) {
                let is_sign = matches!(event.code, KeyCode::F(_)) || matches!(event.code, KeyCode::Char(c) if !c.is_alphanumeric());
                if is_sign || event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
                    if let Some(id @ ("commands.open" | "ui.showShortcuts")) = self.extra_everywhere_action(event) {
                        return if event.kind == KeyEventKind::Press { ContractDecision::Run(id) } else { ContractDecision::Swallow };
                    }
                }
            }
            return ContractDecision::Page;
        }
        // Continue a pending multi-key contract sequence (e.g. `gt`/`gT` in vi).
        if chord {
            let mut pressed = self.pressed(Scope::Window, event);
            if pressed == Pressed::Pass && !self.every_key {
                if let Some(other) = crate::keys::same_byte(event) {
                    pressed = self.pressed(Scope::Window, &other);
                }
            }
            match pressed {
                Pressed::Taken => {
                    self.chord = true;
                    return ContractDecision::Pending;
                }
                Pressed::Run(id) if self.is_contract_id(id, event) => {
                    return if event.kind == KeyEventKind::Press || (event.kind == KeyEventKind::Repeat && repeats_action(id)) {
                        ContractDecision::Run(id)
                    } else {
                        ContractDecision::Swallow
                    };
                }
                Pressed::Run(_) => return ContractDecision::Swallow,
                Pressed::Pass => {}
            }
        }
        // Exception (c): a key the page shows in its key line belongs to the page.
        if self.page_owns_key(event) {
            return ContractDecision::Page;
        }
        // Ask Chilpa's keymap for Scope::Both (via Scope::Mini) and EXTRA_EVERYWHERE.
        if let Some(id) = self.both_scope_action(event).or_else(|| self.extra_everywhere_action(event)) {
            return if event.kind == KeyEventKind::Press || (event.kind == KeyEventKind::Repeat && repeats_action(id)) {
                ContractDecision::Run(id)
            } else {
                ContractDecision::Swallow
            };
        }
        // Wait for the next key of a multi-key contract binding (such as `gt`/`gT` in vi).
        if event.kind == KeyEventKind::Press && self.starts_extra_sequence(event) && self.pressed(Scope::Window, event) == Pressed::Taken {
            self.chord = true;
            return ContractDecision::Pending;
        }
        ContractDecision::Page
    }

    /// Dispatches a key while a full page lies over the tab, through the single contract.
    pub(super) fn page_dispatch(&mut self, event: KeyEvent, chord: bool) {
        match self.contract_action(&event, chord) {
            ContractDecision::QuitChord => self.ctrl_c_press(),
            // Whatever key the listener has for it, "close" is the page's own Esc: it goes back a step or closes.
            ContractDecision::Run("ui.escape") => self.page_press(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            ContractDecision::Run(action) => {
                self.notice.clear();
                self.run(action, &Value::Null);
            }
            ContractDecision::Pending | ContractDecision::Swallow => {}
            ContractDecision::Page => self.page_press(event),
        }
    }

    /// Whether a key leaves the open page to the contract (asked without mutating pending state).
    pub fn page_passes(&mut self, event: &KeyEvent) -> bool {
        if event.code == KeyCode::Char('c') && event.modifiers == KeyModifiers::CONTROL {
            return true;
        }
        if event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            let scope = if self.immersive { Scope::Immersive } else { Scope::Window };
            if self.pressed(scope, event) == Pressed::Run("nav.quit") {
                return true;
            }
        }
        if self.page_typing() || self.servers_page.as_ref().is_some_and(|p| *p.mode() != chilpa_chiltuipa_serverlist::Mode::List) {
            return false;
        }
        if self.page_asks() {
            if self.plugins.as_ref().is_some_and(|p| p.asking()) {
                let is_sign = matches!(event.code, KeyCode::F(_)) || matches!(event.code, KeyCode::Char(c) if !c.is_alphanumeric());
                if is_sign || event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
                    return matches!(self.extra_everywhere_action(event), Some("commands.open" | "ui.showShortcuts"));
                }
            }
            return false;
        }
        if self.page_owns_key(event) {
            return false;
        }
        self.both_scope_action(event).is_some() || self.extra_everywhere_action(event).is_some()
    }

    /// Whether one of these pages is what the listener sees; a sheet (the help, the lyrics), a menu, the queue,
    /// or the immersive view opened from it lies above it.
    pub fn page_over(&self) -> bool {
        !self.immersive && self.sheet.is_none() && self.menu.is_none() && self.queue.is_none() && self.active_full_page().is_some()
    }

    /// Whether the page that is open holds a sentence where its list would be: no server, station, folder or blocked artist.
    pub(crate) fn page_is_empty(&self) -> bool {
        self.servers_page.as_ref().is_some_and(|page| page.rows.is_empty() && *page.mode() == chilpa_chiltuipa_serverlist::Mode::List)
            || self.folders.as_ref().is_some_and(|page| page.lines.is_empty())
            || self.blocklist.as_ref().is_some_and(|page| page.rows.is_empty())
            || self.radio_page.as_ref().is_some_and(|page| match &page.mode {
                super::radio::RadioMode::List => self.stations.items.is_empty(),
                super::radio::RadioMode::SearchResults { rows, busy, .. } => rows.is_empty() && !busy,
                _ => false,
            })
    }

    /// Whether the immersive view covers one of these pages: the page is not seen, and the list under it even less.
    pub(super) fn page_beneath(&self) -> bool {
        self.immersive && self.sheet.is_none() && self.active_full_page().is_some()
    }

    /// A key in the immersive view over a page: only what is in the everywhere contract (plus `focus.*`).
    /// The page and the list under it are not seen, so nothing there is played, rated, moved or changed.
    pub(super) fn beneath_key(&mut self, event: &KeyEvent, chord: bool) {
        let plain = event.modifiers.is_empty();
        if !chord {
            if event.code == KeyCode::Esc && plain {
                return self.run("ui.escape", &Value::Null);
            }
            if self.immersive_radio_key(event) {
                return;
            }
        }
        if event.code == KeyCode::Char('c') && event.modifiers == KeyModifiers::CONTROL {
            return self.ctrl_c_press();
        }
        let mut pressed = self.pressed(Scope::Immersive, event);
        if pressed == Pressed::Pass && !self.every_key {
            if let Some(other) = crate::keys::same_byte(event) {
                pressed = self.pressed(Scope::Immersive, &other);
            }
        }
        self.chord = pressed == Pressed::Taken;
        match pressed {
            Pressed::Run(action) if action.starts_with("focus.") || self.is_contract_id(action, event) => {
                if event.kind == KeyEventKind::Press || (event.kind == KeyEventKind::Repeat && repeats_action(action)) {
                    self.notice.clear();
                    for _ in 0..self.api.key_repeat() {
                        self.run(action, &Value::Null);
                    }
                }
            }
            Pressed::Pass if plain && matches!(event.code, KeyCode::Left | KeyCode::Backspace) => {
                self.run("ui.escape", &Value::Null);
            }
            _ => {}
        }
    }

    /// Whether the open page waits for an answer to a question (exception (b)).
    pub(super) fn page_asks(&self) -> bool {
        self.settings.as_ref().is_some_and(|p| p.mode() == chilpa_chiltuipa_settings::Mode::Ask)
            || self.plugins.as_ref().is_some_and(|p| p.asking())
            || self.servers_page.as_ref().is_some_and(|p| p.asking())
            || self.folders.as_ref().is_some_and(|p| p.asking())
            || self.blocklist.as_ref().is_some_and(|p| p.asking())
            || self.radio_page.as_ref().is_some_and(|p| p.asking())
    }

    /// Whether the listener is in the middle of something that takes the keys: a line being typed, a choice, a question,
    /// a sign-in. What arrives by itself then waits, or the next letters would be keys of another page.
    pub(super) fn busy_typing(&self) -> bool {
        self.command.is_some()
            || self.picker.is_some()
            || self.asks()
            || self.page_typing()
            || self.settings.as_ref().is_some_and(|p| p.mode() != chilpa_chiltuipa_settings::Mode::List)
            || self.servers_page.as_ref().is_some_and(|p| *p.mode() != chilpa_chiltuipa_serverlist::Mode::List)
            || self.plugins.as_ref().is_some_and(|p| p.in_settings())
    }

    /// Whether any yes/no question is open: a setting, a plugin, a server, a folder, or the delete of a playlist.
    pub fn asks(&self) -> bool {
        self.page_asks() || self.confirm.is_some()
    }

    /// Whether a key may go to the open question. No (`n`, Escape) always may. Everything else, and so every yes,
    /// only as a fresh press after a frame that showed the question: a key typed ahead, one that came in the same
    /// batch, or a held one answers nothing.
    pub(super) fn may_answer(&mut self, event: &KeyEvent) -> bool {
        let seen = std::mem::take(&mut self.question_seen);
        matches!(event.code, KeyCode::Esc | KeyCode::Char('n' | 'N')) || (seen && event.kind == KeyEventKind::Press)
    }

    /// Whether a key ends the program: the quit chords and Ctrl+C. No page, choice or question takes them.
    pub(super) fn quits(&mut self, event: &KeyEvent) -> bool {
        if event.code == KeyCode::Char('c') && event.modifiers == KeyModifiers::CONTROL {
            return true;
        }
        event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            && self.pressed(if self.immersive { Scope::Immersive } else { Scope::Window }, event) == Pressed::Run("nav.quit")
    }

    /// The same key as from the keyboard, for the mouse.
    fn page_key(&mut self, code: KeyCode) {
        self.page_press(KeyEvent::from(code));
    }

    /// The key as the open page takes it.
    pub(super) fn page_press(&mut self, event: KeyEvent) {
        if self.page_asks() && !self.may_answer(&event) {
            return;
        }
        match self.active_full_page() {
            Some(FullPage::Settings) => self.settings_key(event),
            Some(FullPage::Outputs) => self.outputs_key(event),
            Some(FullPage::Plugins) => self.plugins_key(event),
            Some(FullPage::Folders) => self.folders_key(event),
            Some(FullPage::Blacklist) => self.blacklist_key(event),
            Some(FullPage::Radio) => self.radio_key(event),
            Some(FullPage::Servers) => self.servers_key(event),
            Some(FullPage::Dj) => self.dj_key(event),
            None => {}
        }
        // A page that a row of the settings opened was closed: back to that row.
        if self.settings_behind.is_some() && self.active_full_page().is_none() {
            self.settings_return();
        }
    }

    /// Which lines of the open page as it was drawn are rows, and which one is selected.
    fn page_lines(&mut self) -> (Vec<bool>, Option<usize>) {
        let room = self.pointer.map.list.map_or(0, |list| usize::from(list.area.height));
        if let Some(page) = &mut self.settings {
            let (lines, at) = page.lines(room);
            (lines.iter().map(|l| matches!(l, chilpa_chiltuipa_settings::Line::Row { .. })).collect(), at)
        } else if let Some(page) = &mut self.outputs {
            let (lines, at) = page.lines(room);
            (lines.iter().map(|l| matches!(l, chilpa_chiltuipa_outputs::Line::Row { .. })).collect(), at)
        } else if let Some(page) = &mut self.plugins {
            let (lines, at) = page.interactive_lines(room);
            (
                lines
                    .iter()
                    .map(|l| {
                        matches!(
                            l,
                            chilpa_chiltuipa_plugins::Line::Row { .. }
                                | chilpa_chiltuipa_plugins::Line::Form(
                                    chilpa_chiltuipa_plugins::form::FormLine::Text { .. }
                                        | chilpa_chiltuipa_plugins::form::FormLine::Secret { .. }
                                        | chilpa_chiltuipa_plugins::form::FormLine::Toggle { .. }
                                        | chilpa_chiltuipa_plugins::form::FormLine::Select { .. }
                                        | chilpa_chiltuipa_plugins::form::FormLine::Copy { .. }
                                        | chilpa_chiltuipa_plugins::form::FormLine::Link { .. }
                                        | chilpa_chiltuipa_plugins::form::FormLine::Button { .. }
                                )
                        )
                    })
                    .collect(),
                at,
            )
        } else if let Some(page) = &self.folders {
            (page.lines.iter().skip(page.top).take(room).map(|_| true).collect(), page.cursor.checked_sub(page.top))
        } else if let Some(page) = &self.blocklist {
            (page.rows.iter().skip(page.top).take(room).map(|_| true).collect(), page.cursor.checked_sub(page.top))
        } else if let Some(page) = &self.dj_page {
            (page.lines.iter().skip(page.top).take(room).map(|_| true).collect(), page.cursor.checked_sub(page.top))
        } else if let Some(page) = &self.radio_page {
            match &page.mode {
                super::radio::RadioMode::List | super::radio::RadioMode::ConfirmRemove => {
                    (self.stations.items.iter().skip(page.top).take(room).map(|_| true).collect(), page.cursor.checked_sub(page.top))
                }
                super::radio::RadioMode::SearchResults { rows, cursor, top, .. } => {
                    (rows.iter().skip(*top).take(room).map(|_| true).collect(), cursor.checked_sub(*top))
                }
                _ => (Vec::new(), None),
            }
        } else {
            (Vec::new(), None)
        }
    }

    /// A click on a line of the open page: the cursor goes there; `open` is a second click, which is Enter
    /// when the cursor was already there. A heading or a note is no row and does nothing.
    pub(super) fn page_click(&mut self, line: usize, open: bool) {
        if let Some(page) = &self.servers_page {
            // A server takes several lines; the second click on a library ticks it, because Enter there adds the server.
            let (Some(at), Some(row)) = (page.selected(), self.servers_lines.get(line).copied().flatten()) else { return };
            let second = if page.ticks() { KeyCode::Char(' ') } else { KeyCode::Enter };
            for _ in 0..row.abs_diff(at) {
                self.page_key(if row > at { KeyCode::Down } else { KeyCode::Up });
            }
            if open && row == at {
                self.page_key(second);
            }
            return;
        }
        // A search that is being typed is finished first, as Enter does, or the page would not take the arrows.
        if self.settings.as_ref().is_some_and(|p| p.mode() == chilpa_chiltuipa_settings::Mode::Search) {
            self.page_key(KeyCode::Enter);
        }
        // A line being typed for a setting is not saved by a click somewhere else.
        if self.settings.as_ref().is_some_and(|p| p.mode() == chilpa_chiltuipa_settings::Mode::Type) {
            return;
        }
        let (rows, Some(at)) = self.page_lines() else { return };
        if !rows.get(line).copied().unwrap_or(false) {
            return;
        }
        if line == at {
            if open {
                self.page_key(KeyCode::Enter);
            }
            return;
        }
        let steps = rows[line.min(at)..line.max(at)].iter().filter(|row| **row).count();
        for _ in 0..steps {
            self.page_key(if line > at { KeyCode::Down } else { KeyCode::Up });
        }
    }

    /// The wheel over the open page. A question of the settings page is left alone (any key but `y` cancels
    /// it); the plugins page scrolls whichever side the pointer is over.
    pub(super) fn page_wheel_at(&mut self, rows: i32, pos: Option<(u16, u16)>) {
        if let Some(page) = &mut self.plugins {
            if page.typing() {
                return;
            }
            if page.asking() || !page.in_list_view() {
                let over_right = pos.is_none_or(|(x, y)| {
                    self.pointer.plugins_right.is_none_or(|r| r.contains(x, y))
                });
                if over_right {
                    for _ in 0..rows.unsigned_abs() {
                        self.page_key(if rows > 0 { KeyCode::Down } else { KeyCode::Up });
                    }
                }
                return;
            }
            let over_right = pos.is_some_and(|(x, y)| {
                self.pointer.plugins_right.is_some_and(|r| r.contains(x, y))
                    && !self.pointer.map.over_list(x, y)
            });
            if page.in_narrow_right() || over_right {
                page.scroll_detail(rows as isize);
                return;
            }
            for _ in 0..rows.unsigned_abs() {
                self.page_key(if rows > 0 { KeyCode::Down } else { KeyCode::Up });
            }
            return;
        }
        self.page_wheel(rows);
    }

    /// The wheel over the open page. A question of the settings page is left alone (any key but `y` cancels
    /// it); the plugins page is scrolled by it, because what a plugin asks must be read to the end.
    pub(super) fn page_wheel(&mut self, rows: i32) {
        if self.settings.as_ref().is_some_and(|p| p.mode() != chilpa_chiltuipa_settings::Mode::List)
            || self.servers_page.as_ref().is_some_and(|p| p.selected().is_none())
            || self.radio_page.as_ref().is_some_and(|p| p.typing() || p.asking())
            || self.plugins.as_ref().is_some_and(|p| p.typing())
        {
            return;
        }
        for _ in 0..rows.unsigned_abs() {
            self.page_key(if rows > 0 { KeyCode::Down } else { KeyCode::Up });
        }
    }
}
