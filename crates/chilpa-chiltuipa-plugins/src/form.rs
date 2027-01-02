//! Plugin settings form state, field editing, secret wiping, and
//! integration controls.
//!
//! Invariants: `Secret` field values never enter `values`, `Debug`, notices,
//! or screen-reader text; they live only in [`Secret`] buffers and are wiped
//! when the form closes, switches revision/scope, or submits.

use crate::read::{
    file_url_of, valid_web_url, DestructiveEffect, FormAction, FormControl, FormDoc, FormField,
    FormLink, Item, MAX_PATH_VALUE,
};
use crate::secret::Secret;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use zeroize::Zeroize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    Account,
    Integration,
}

/// One navigable row inside the plugin settings view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormTarget {
    Field(usize),
    Link(usize),
    Action(usize),
    ExportFolder,
    DownloadAccess,
    GrantNetwork,
    RestartPlugin,
    // Integration tab items
    SidebarMove(isize),
    Tint,
    IntegrateAlbums,
    IntegrateTracks,
    IntegrateHome,
    GenresMusicBrainz,
    ComposersMusicBrainz,
    LibraryVisibility,
}

/// Rendered line of the plugin settings view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormLine {
    Tabs {
        account: bool,
        has_integration: bool,
    },
    Status {
        label: String,
        text: String,
    },
    Note(String),
    Text {
        selected: bool,
        label: String,
        value: String,
        required: bool,
    },
    Secret {
        selected: bool,
        label: String,
        dots: usize,
        required: bool,
        clearing: bool,
    },
    Toggle {
        selected: bool,
        label: String,
        on: bool,
    },
    Select {
        selected: bool,
        label: String,
        choice: String,
    },
    Copy {
        selected: bool,
        label: String,
        value: String,
    },
    Link {
        selected: bool,
        label: String,
    },
    /// An address, on rows of its own without borders or indent and never cut, so that it can be copied over SSH.
    Url(String),
    Button {
        selected: bool,
        label: String,
        destructive: bool,
    },
}

/// Outcome of handling an input key inside `FormState`.
#[derive(Debug, PartialEq)]
pub enum FormOutcome {
    Nothing,
    Close,
    Submit {
        action: String,
        fields: Vec<String>,
        revision: Value,
    },
    ConfirmDestructive {
        action: FormAction,
        revision: Value,
    },
    /// A typed path is none, so nothing is sent.
    BadPath,
    OpenLink(FormLink),
    CopyText(String),
    SetDownloadAccess(String),
    OpenExportPrompt,
    AskGrantNetwork,
    RestartPlugin,
    Integration {
        field: &'static str,
        enabled: bool,
    },
    LibraryVisibility(bool),
    SidebarPosition(usize),
    Tint(bool),
    RefreshSettings,
}

pub struct FormState {
    pub id: String,
    pub name: String,
    pub tab: SettingsTab,
    pub doc: FormDoc,
    pub loading: bool,
    pub wait_every_ms: Option<u64>,
    pub wait_over: bool,
    values: BTreeMap<String, Value>,
    secrets: BTreeMap<String, Secret>,
    clear_secrets: BTreeSet<String>,
    focus: usize,
    scope: (String, String, u64),
    pub settled_seen: Option<u64>,
}

impl Drop for FormState {
    fn drop(&mut self) {
        self.wipe_secrets();
    }
}

impl FormState {
    pub fn new(item: &Item, settled_seen: Option<u64>) -> Self {
        Self {
            id: item.id.clone(),
            name: item.name.clone(),
            tab: SettingsTab::Account,
            doc: FormDoc::default(),
            loading: true,
            wait_every_ms: None,
            wait_over: false,
            values: BTreeMap::new(),
            secrets: BTreeMap::new(),
            clear_secrets: BTreeSet::new(),
            focus: 0,
            scope: (item.id.clone(), String::new(), 0),
            settled_seen,
        }
    }

    pub fn wipe_secrets(&mut self) {
        for secret in self.secrets.values_mut() {
            secret.wipe();
        }
        self.secrets.clear();
        self.clear_secrets.clear();
    }

    /// Updates form state from a fresh snapshot. Returns true if a sign-in wait settled.
    pub fn update(
        &mut self,
        doc: Option<FormDoc>,
        loading: bool,
        wait: Option<(u64, bool)>,
        settled: Option<u64>,
    ) -> bool {
        self.loading = loading;
        self.wait_every_ms = wait.map(|(ms, _)| ms);
        self.wait_over = wait.is_some_and(|(_, over)| over);
        let mut just_settled = false;
        if let Some(num) = settled {
            if self.settled_seen.is_some_and(|prev| num > prev) {
                just_settled = true;
                self.wipe_secrets();
            }
            self.settled_seen = Some(num);
        }
        if let Some(new_doc) = doc {
            let step = new_doc.wizard.as_ref().map_or(0, |w| w.step);
            let new_scope = (self.id.clone(), new_doc.page.clone(), step);
            let rev_changed = new_doc.revision != self.doc.revision;
            let scope_changed = new_scope != self.scope;
            if scope_changed || rev_changed {
                self.wipe_secrets();
                self.values = new_doc.values.clone();
                if scope_changed {
                    self.focus = 0;
                }
            } else if self.values.is_empty() && !new_doc.values.is_empty() {
                self.values = new_doc.values.clone();
            }
            self.scope = new_scope;
            self.doc = new_doc;
            // What the page shows for a control the document gave no value is what is submitted.
            for field in &self.doc.fields {
                if self.values.contains_key(&field.key) {
                    continue;
                }
                match &field.control {
                    FormControl::Toggle => {
                        self.values.insert(field.key.clone(), Value::Bool(false));
                    }
                    FormControl::Select { choices } => {
                        if let Some(first) = choices.first() {
                            self.values.insert(field.key.clone(), first.value.clone());
                        }
                    }
                    _ => {}
                }
            }
            for field in &self.doc.fields {
                if let FormControl::Secret { max_length } = field.control {
                    self.secrets
                        .entry(field.key.clone())
                        .or_insert_with(|| Secret::with_max(max_length));
                }
            }
        }
        just_settled
    }

    pub fn targets(&self, item: Option<&Item>, has_error: bool) -> Vec<FormTarget> {
        let mut out = Vec::new();
        if self.tab == SettingsTab::Integration {
            let Some(item) = item else { return out };
            if item.sidebar_position.is_some() {
                out.push(FormTarget::SidebarMove(-1));
                out.push(FormTarget::SidebarMove(1));
            }
            out.push(FormTarget::Tint);
            if item.library_kinds.iter().any(|k| k == "albums") {
                out.push(FormTarget::IntegrateAlbums);
            }
            if item.library_kinds.iter().any(|k| k == "tracks") {
                out.push(FormTarget::IntegrateTracks);
            }
            if item.native {
                out.push(FormTarget::IntegrateHome);
            }
            out.push(FormTarget::GenresMusicBrainz);
            out.push(FormTarget::ComposersMusicBrainz);
            if !item.native && item.library_count > 0 {
                out.push(FormTarget::LibraryVisibility);
            }
            return out;
        }
        for i in 0..self.doc.fields.len() {
            out.push(FormTarget::Field(i));
        }
        for i in 0..self.doc.links.len() {
            out.push(FormTarget::Link(i));
        }
        for i in 0..self.doc.actions.len() {
            out.push(FormTarget::Action(i));
        }
        if let Some(item) = item {
            if item.folder_write {
                out.push(FormTarget::ExportFolder);
            }
            if item.downloads {
                out.push(FormTarget::DownloadAccess);
            }
            if item.limited_network {
                out.push(FormTarget::GrantNetwork);
            }
        }
        if has_error {
            out.push(FormTarget::RestartPlugin);
        }
        out
    }

    pub fn current_target(&self, item: Option<&Item>, has_error: bool) -> Option<FormTarget> {
        let list = self.targets(item, has_error);
        if list.is_empty() {
            None
        } else {
            Some(list[self.focus.min(list.len() - 1)].clone())
        }
    }

    /// Whether the currently focused field accepts typed text characters (including `j`/`k`/digits).
    pub fn typing(&self, item: Option<&Item>, has_error: bool) -> bool {
        if self.tab != SettingsTab::Account {
            return false;
        }
        matches!(
            self.current_target(item, has_error),
            Some(FormTarget::Field(i)) if matches!(
                self.doc.fields.get(i).map(|f| &f.control),
                Some(FormControl::Text { .. } | FormControl::Secret { .. } | FormControl::Number { .. } | FormControl::Path { .. })
            )
        )
    }

    pub fn move_focus(&mut self, delta: isize, item: Option<&Item>, has_error: bool) {
        let len = self.targets(item, has_error).len();
        if len == 0 {
            self.focus = 0;
            return;
        }
        let cur = self.focus.min(len - 1) as isize;
        self.focus = (cur + delta).clamp(0, (len - 1) as isize) as usize;
    }

    pub fn switch_tab(&mut self, item: Option<&Item>) {
        if item.is_some_and(|i| i.integration_available) {
            self.tab = match self.tab {
                SettingsTab::Account => SettingsTab::Integration,
                SettingsTab::Integration => SettingsTab::Account,
            };
            self.focus = 0;
        }
    }

    pub fn push_char(&mut self, c: char, item: Option<&Item>, has_error: bool) -> bool {
        if c.is_control() {
            return false;
        }
        let Some(FormTarget::Field(i)) = self.current_target(item, has_error) else {
            return false;
        };
        let Some(field) = self.doc.fields.get(i) else {
            return false;
        };
        let key = field.key.clone();
        match &field.control {
            FormControl::Secret { max_length } => {
                let cap = *max_length;
                self.clear_secrets.remove(&key);
                self.secrets
                    .entry(key)
                    .or_insert_with(|| Secret::with_max(cap))
                    .push(c)
            }
            FormControl::Text { .. } | FormControl::Path { .. } => {
                let limit = match field.control {
                    FormControl::Text { max_length } => max_length,
                    _ => MAX_PATH_VALUE,
                };
                let mut cur = self.string_val(&key);
                if cur.len() + c.len_utf8() <= limit {
                    cur.push(c);
                    self.values
                        .insert(key, Value::String(crate::read::clean_bytes(&cur, limit)));
                    true
                } else {
                    false
                }
            }
            FormControl::Number { integer, .. } => {
                if !(c.is_ascii_digit() || c == '-' || (!integer && c == '.')) {
                    return false;
                }
                let mut cur = self.string_val(&key);
                if cur.len() < 64 {
                    cur.push(c);
                    self.values.insert(key, Value::String(cur));
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    pub fn backspace(&mut self, item: Option<&Item>, has_error: bool) -> bool {
        let Some(FormTarget::Field(i)) = self.current_target(item, has_error) else {
            return false;
        };
        let Some(field) = self.doc.fields.get(i) else {
            return false;
        };
        let key = field.key.clone();
        match &field.control {
            FormControl::Secret { .. } => {
                // Never marks the stored secret for clearing: a held key runs past the start of what was typed.
                let unmarked = self.clear_secrets.remove(&key);
                match self.secrets.get_mut(&key) {
                    Some(secret) if !secret.is_empty() => {
                        secret.pop();
                        true
                    }
                    _ => unmarked,
                }
            }
            FormControl::Text { .. } | FormControl::Number { .. } | FormControl::Path { .. } => {
                let mut cur = self.string_val(&key);
                cur.pop();
                self.values.insert(key, Value::String(cur));
                true
            }
            _ => false,
        }
    }

    /// Marks the stored value of the focused optional secret to be cleared on save and wipes what was typed.
    /// Marking twice is the same as once; typing or Backspace takes it back.
    pub fn clear_secret(&mut self, item: Option<&Item>, has_error: bool) -> bool {
        let Some(FormTarget::Field(i)) = self.current_target(item, has_error) else {
            return false;
        };
        let Some(field) = self.doc.fields.get(i) else {
            return false;
        };
        if field.required || !matches!(field.control, FormControl::Secret { .. }) {
            return false;
        }
        if let Some(secret) = self.secrets.get_mut(&field.key) {
            secret.wipe();
        }
        self.clear_secrets.insert(field.key.clone());
        true
    }

    pub fn activate(&mut self, step: isize, item: Option<&Item>, has_error: bool) -> FormOutcome {
        if self.loading {
            // A form still loading or being submitted takes no second submission.
            return FormOutcome::Nothing;
        }
        let Some(target) = self.current_target(item, has_error) else {
            return FormOutcome::Nothing;
        };
        match target {
            FormTarget::Field(i) => {
                let Some(field) = self.doc.fields.get(i).cloned() else {
                    return FormOutcome::Nothing;
                };
                match &field.control {
                    FormControl::Toggle => {
                        let next = !self.bool_val(&field.key);
                        self.values.insert(field.key, Value::Bool(next));
                        FormOutcome::Nothing
                    }
                    FormControl::Select { choices } if !choices.is_empty() => {
                        let cur = self.values.get(&field.key);
                        let pos = choices
                            .iter()
                            .position(|c| Some(&c.value) == cur)
                            .unwrap_or(0);
                        let next =
                            (pos as isize + step).rem_euclid(choices.len() as isize) as usize;
                        self.values.insert(field.key, choices[next].value.clone());
                        FormOutcome::Nothing
                    }
                    FormControl::Copy => FormOutcome::CopyText(self.string_val(&field.key)),
                    _ => FormOutcome::Nothing,
                }
            }
            FormTarget::Link(i) => self
                .doc
                .links
                .get(i)
                .cloned()
                .map_or(FormOutcome::Nothing, FormOutcome::OpenLink),
            FormTarget::Action(i) => {
                let Some(action) = self.doc.actions.get(i).cloned() else {
                    return FormOutcome::Nothing;
                };
                if action.fields.iter().any(|key| self.bad_path(key)) {
                    return FormOutcome::BadPath;
                }
                if action.destructive.is_some() {
                    FormOutcome::ConfirmDestructive {
                        action,
                        revision: self.doc.revision.clone(),
                    }
                } else {
                    FormOutcome::Submit {
                        action: action.key,
                        fields: action.fields,
                        revision: self.doc.revision.clone(),
                    }
                }
            }
            FormTarget::ExportFolder => FormOutcome::OpenExportPrompt,
            FormTarget::DownloadAccess => {
                let cur = item.map_or("plugin", |i| i.download_access.as_str());
                let next = match cur {
                    "plugin" => "settings",
                    "settings" => "sidebar",
                    _ => "plugin",
                };
                FormOutcome::SetDownloadAccess(next.to_string())
            }
            FormTarget::GrantNetwork => FormOutcome::AskGrantNetwork,
            FormTarget::RestartPlugin => FormOutcome::RestartPlugin,
            FormTarget::SidebarMove(delta) => {
                let Some(item) = item else {
                    return FormOutcome::Nothing;
                };
                let Some(pos) = item.sidebar_position else {
                    return FormOutcome::Nothing;
                };
                let next = (pos as isize + delta)
                    .clamp(0, item.sidebar_count.saturating_sub(1) as isize)
                    as usize;
                if next != pos {
                    FormOutcome::SidebarPosition(next)
                } else {
                    FormOutcome::Nothing
                }
            }
            FormTarget::Tint => item.map_or(FormOutcome::Nothing, |i| FormOutcome::Tint(!i.tint)),
            FormTarget::IntegrateAlbums => {
                item.map_or(FormOutcome::Nothing, |i| FormOutcome::Integration {
                    field: "integrate_albums",
                    enabled: !i.integration.integrate_albums,
                })
            }
            FormTarget::IntegrateTracks => {
                item.map_or(FormOutcome::Nothing, |i| FormOutcome::Integration {
                    field: "integrate_tracks",
                    enabled: !i.integration.integrate_tracks,
                })
            }
            FormTarget::IntegrateHome => {
                item.map_or(FormOutcome::Nothing, |i| FormOutcome::Integration {
                    field: "integrate_home",
                    enabled: !i.integration.integrate_home,
                })
            }
            FormTarget::GenresMusicBrainz => {
                item.map_or(FormOutcome::Nothing, |i| FormOutcome::Integration {
                    field: "genres_from_musicbrainz",
                    enabled: !i.integration.genres_from_musicbrainz,
                })
            }
            FormTarget::ComposersMusicBrainz => {
                item.map_or(FormOutcome::Nothing, |i| FormOutcome::Integration {
                    field: "composers_from_musicbrainz",
                    enabled: !i.integration.composers_from_musicbrainz,
                })
            }
            FormTarget::LibraryVisibility => item.map_or(FormOutcome::Nothing, |i| {
                FormOutcome::LibraryVisibility(!i.library_visible)
            }),
        }
    }

    /// Serializes the submission payload (reading secrets only inside `f`) and wipes all secrets immediately.
    pub fn with_submission<R>(
        &mut self,
        action: &str,
        fields: &[String],
        revision: &Value,
        f: impl FnOnce(&str, &str) -> R,
    ) -> R {
        let mut payload = serde_json::Map::new();
        for key in fields {
            let field_def = self.doc.fields.iter().find(|d| d.key == *key);
            if matches!(
                field_def.map(|d| &d.control),
                Some(FormControl::Secret { .. })
            ) {
                if let Some(secret) = self.secrets.get(key) {
                    // An optional secret left empty is not sent so the stored one stays,
                    // unless the listener explicitly marked it to be cleared.
                    let optional = field_def.is_some_and(|d| !d.required);
                    if !optional || !secret.is_empty() || self.clear_secrets.contains(key) {
                        payload.insert(key.clone(), Value::String(secret.as_str().to_string()));
                    }
                }
            } else if let Some(val) = self.values.get(key) {
                let cleared = matches!(
                    field_def.map(|d| (&d.control, d.required)),
                    Some((FormControl::Path { .. } | FormControl::Number { .. }, false))
                ) && val.as_str().is_some_and(|s| s.trim().is_empty());
                if cleared {
                    continue;
                }
                let converted = match (field_def.map(|d| &d.control), val) {
                    (Some(FormControl::Number { integer, .. }), Value::String(s)) => {
                        if *integer {
                            s.trim()
                                .parse::<i64>()
                                .map(Value::from)
                                .unwrap_or_else(|_| val.clone())
                        } else {
                            s.trim()
                                .parse::<f64>()
                                .ok()
                                .and_then(serde_json::Number::from_f64)
                                .map(Value::Number)
                                .unwrap_or_else(|| val.clone())
                        }
                    }
                    (Some(FormControl::Path { .. }), Value::String(s)) => file_url_of(s)
                        .map(Value::String)
                        .unwrap_or_else(|| Value::String(String::new())),
                    _ => val.clone(),
                };
                payload.insert(key.clone(), converted);
            }
        }
        let body = json!({
            "id": self.id,
            "submission": {
                "revision": revision,
                "action": action,
                "values": payload,
            }
        });
        let mut json_text = body.to_string();
        // These hold copies of the secrets: they are freed here, not overwritten. Only the text sent and the typed buffers are.
        drop(body);
        drop(payload);
        let result = f(&self.id, &json_text);
        json_text.zeroize();
        self.wipe_secrets();
        result
    }

    /// Whether something is typed in a path field that is not the path of a file here.
    fn bad_path(&self, key: &str) -> bool {
        let path = self.doc.fields.iter().any(|d| d.key == key && matches!(d.control, FormControl::Path { .. }));
        let typed = self.string_val(key);
        path && !typed.trim().is_empty() && file_url_of(&typed).is_none()
    }

    fn string_val(&self, key: &str) -> String {
        match self.values.get(key) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::Bool(b)) => b.to_string(),
            _ => String::new(),
        }
    }

    fn bool_val(&self, key: &str) -> bool {
        self.values
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    fn select_label(&self, field: &FormField) -> String {
        let FormControl::Select { choices } = &field.control else {
            return String::new();
        };
        let cur = self.values.get(&field.key);
        choices
            .iter()
            .find(|c| Some(&c.value) == cur)
            .or_else(|| choices.first())
            .map(|c| c.label.clone())
            .unwrap_or_default()
    }

    /// Builds lines for rendering and returns `(lines, cursor_line_index)`.
    pub fn lines(
        &self,
        item: Option<&Item>,
        has_error: bool,
        is_ssh: bool,
    ) -> (Vec<FormLine>, Option<usize>) {
        let mut lines = Vec::new();
        let has_integration = item.is_some_and(|i| i.integration_available);
        if has_integration {
            lines.push(FormLine::Tabs {
                account: self.tab == SettingsTab::Account,
                has_integration,
            });
        }
        let targets = self.targets(item, has_error);
        let selected_target = targets.get(self.focus.min(targets.len().saturating_sub(1)));
        let mut cursor_at = None;

        if self.tab == SettingsTab::Integration {
            let Some(item) = item else {
                return (lines, None);
            };
            for (idx, target) in targets.iter().enumerate() {
                let selected = Some(target) == selected_target
                    && !targets.is_empty()
                    && idx == self.focus.min(targets.len() - 1);
                if selected {
                    cursor_at = Some(lines.len());
                }
                match target {
                    FormTarget::SidebarMove(-1) => lines.push(FormLine::Button {
                        selected,
                        label: format!(
                            "{} ({}/{})",
                            chilpa_chiltuipa_lang::t("Move up in Streaming"),
                            item.sidebar_position.unwrap_or(0) + 1,
                            item.sidebar_count
                        ),
                        destructive: false,
                    }),
                    FormTarget::SidebarMove(_) => lines.push(FormLine::Button {
                        selected,
                        label: chilpa_chiltuipa_lang::t("Move down in Streaming"),
                        destructive: false,
                    }),
                    FormTarget::Tint => lines.push(FormLine::Toggle {
                        selected,
                        label: chilpa_chiltuipa_lang::t("Apply system tint to the icon"),
                        on: item.tint,
                    }),
                    FormTarget::IntegrateAlbums => lines.push(FormLine::Toggle {
                        selected,
                        label: chilpa_chiltuipa_lang::t("Include source albums in Albums"),
                        on: item.integration.integrate_albums,
                    }),
                    FormTarget::IntegrateTracks => lines.push(FormLine::Toggle {
                        selected,
                        label: chilpa_chiltuipa_lang::t("Show saved tracks in Tracks"),
                        on: item.integration.integrate_tracks,
                    }),
                    FormTarget::IntegrateHome => lines.push(FormLine::Toggle {
                        selected,
                        label: chilpa_chiltuipa_lang::t("Show source recommendations by default in Home"),
                        on: item.integration.integrate_home,
                    }),
                    FormTarget::GenresMusicBrainz => lines.push(FormLine::Toggle {
                        selected,
                        label: chilpa_chiltuipa_lang::t(
                            "Fill missing genres from MusicBrainz (sends barcodes)",
                        ),
                        on: item.integration.genres_from_musicbrainz,
                    }),
                    FormTarget::ComposersMusicBrainz => lines.push(FormLine::Toggle {
                        selected,
                        label: chilpa_chiltuipa_lang::t(
                            "Fill missing composers from MusicBrainz (sends ISRCs)",
                        ),
                        on: item.integration.composers_from_musicbrainz,
                    }),
                    FormTarget::LibraryVisibility => lines.push(FormLine::Toggle {
                        selected,
                        label: chilpa_chiltuipa_lang::t("Show imported albums and tracks"),
                        on: item.library_visible,
                    }),
                    _ => {}
                }
            }
            return (lines, cursor_at);
        }

        if let Some(wizard) = &self.doc.wizard {
            if !wizard.title.is_empty() {
                let prefix = if wizard.step > 0 && !wizard.steps.is_empty() {
                    format!("[{}/{}] ", wizard.step, wizard.steps.len())
                } else {
                    String::new()
                };
                lines.push(FormLine::Status {
                    label: format!("{prefix}{}", wizard.title),
                    text: wizard.description.clone(),
                });
            }
        }
        if !self.doc.status.label.is_empty()
            || !self.doc.status.description.is_empty()
            || self.loading
        {
            let label = if self.loading {
                chilpa_chiltuipa_lang::t("Loading…")
            } else {
                self.doc.status.label.clone()
            };
            let mut text = self.doc.status.description.clone();
            if let Some((done, total)) = self.doc.progress {
                let prog = format!("({done}/{total})");
                text = if text.is_empty() {
                    prog
                } else {
                    format!("{text} {prog}")
                };
            }
            lines.push(FormLine::Status { label, text });
        }
        for n in &self.doc.notices {
            lines.push(FormLine::Note(n.clone()));
        }
        for c in &self.doc.content {
            lines.push(FormLine::Note(c.clone()));
        }
        if !self.doc.unsupported.is_empty() {
            lines.push(FormLine::Note(chilpa_chiltuipa_lang::t(
                "Some controls in this plugin cannot be shown in the terminal.",
            )));
        }

        for (idx, target) in targets.iter().enumerate() {
            let selected = !targets.is_empty() && idx == self.focus.min(targets.len() - 1);
            if selected {
                cursor_at = Some(lines.len());
            }
            match target {
                FormTarget::Field(fi) => {
                    let field = &self.doc.fields[*fi];
                    match &field.control {
                        FormControl::Text { .. }
                        | FormControl::Number { .. }
                        | FormControl::Path { .. } => {
                            lines.push(FormLine::Text {
                                selected,
                                label: field.label.clone(),
                                value: self.string_val(&field.key),
                                required: field.required,
                            });
                        }
                        FormControl::Secret { .. } => {
                            let dots = self.secrets.get(&field.key).map_or(0, Secret::char_len);
                            let clearing = self.clear_secrets.contains(&field.key);
                            lines.push(FormLine::Secret {
                                selected,
                                label: field.label.clone(),
                                dots,
                                required: field.required,
                                clearing,
                            });
                        }
                        FormControl::Toggle => {
                            lines.push(FormLine::Toggle {
                                selected,
                                label: field.label.clone(),
                                on: self.bool_val(&field.key),
                            });
                        }
                        FormControl::Select { .. } => {
                            lines.push(FormLine::Select {
                                selected,
                                label: field.label.clone(),
                                choice: self.select_label(field),
                            });
                        }
                        FormControl::Copy => {
                            lines.push(FormLine::Copy {
                                selected,
                                label: field.label.clone(),
                                value: self.string_val(&field.key),
                            });
                        }
                    }
                    if selected && !field.description.is_empty() {
                        lines.push(FormLine::Note(field.description.clone()));
                    }
                }
                FormTarget::Link(li) => {
                    let link = &self.doc.links[*li];
                    let label = if link.label.is_empty() {
                        chilpa_chiltuipa_lang::t("Open sign-in page")
                    } else {
                        link.label.clone()
                    };
                    lines.push(FormLine::Link { selected, label });
                    if valid_web_url(&link.url) {
                        lines.push(FormLine::Url(link.url.clone()));
                        if is_ssh {
                            lines.push(FormLine::Note(chilpa_chiltuipa_lang::t(
                                "SSH session: copy the address above to open it in your browser.",
                            )));
                        }
                    }
                }
                FormTarget::Action(ai) => {
                    let action = &self.doc.actions[*ai];
                    lines.push(FormLine::Button {
                        selected,
                        label: action.label.clone(),
                        destructive: action.destructive.is_some(),
                    });
                }
                FormTarget::ExportFolder => {
                    let folder = item.map_or("", |i| i.export_folder.as_str());
                    let shown = if folder.is_empty() {
                        chilpa_chiltuipa_lang::t("No download folder selected")
                    } else {
                        folder.to_string()
                    };
                    lines.push(FormLine::Button {
                        selected,
                        label: format!("{}: {shown}", chilpa_chiltuipa_lang::t("Download folder")),
                        destructive: false,
                    });
                }
                FormTarget::DownloadAccess => {
                    let access = item.map_or("plugin", |i| i.download_access.as_str());
                    let word = match access {
                        "settings" => chilpa_chiltuipa_lang::t("From settings menu"),
                        "sidebar" => chilpa_chiltuipa_lang::t("From main sidebar"),
                        _ => chilpa_chiltuipa_lang::t("From plugin"),
                    };
                    lines.push(FormLine::Select {
                        selected,
                        label: chilpa_chiltuipa_lang::t("Access to downloader"),
                        choice: word,
                    });
                }
                FormTarget::GrantNetwork => lines.push(FormLine::Button {
                    selected,
                    label: chilpa_chiltuipa_lang::t("Approve network permission"),
                    destructive: false,
                }),
                FormTarget::RestartPlugin => lines.push(FormLine::Button {
                    selected,
                    label: chilpa_chiltuipa_lang::t("Restart plugin"),
                    destructive: false,
                }),
                _ => {}
            }
        }
        (lines, cursor_at)
    }

    /// What the screen reader says on reaching a field you type in: its name, and for a secret how many characters, never which.
    pub fn field_prompt(&self, item: Option<&Item>, has_error: bool) -> Option<String> {
        if self.tab != SettingsTab::Account {
            return None;
        }
        let Some(FormTarget::Field(i)) = self.current_target(item, has_error) else {
            return None;
        };
        let field = self.doc.fields.get(i)?;
        match field.control {
            FormControl::Secret { .. } | FormControl::Copy => {
                self.reader_detail(item, has_error)
            }
            FormControl::Text { .. } | FormControl::Number { .. } | FormControl::Path { .. } => {
                Some(field.label.clone())
            }
            _ => None,
        }
    }

    /// Screen-reader summary of the focused control. NEVER speaks a secret's characters.
    pub fn reader_detail(&self, item: Option<&Item>, has_error: bool) -> Option<String> {
        let target = self.current_target(item, has_error)?;
        match target {
            FormTarget::Field(i) => {
                let field = self.doc.fields.get(i)?;
                match &field.control {
                    FormControl::Secret { .. } => {
                        if self.clear_secrets.contains(&field.key) {
                            Some(format!("{}, {}", field.label, chilpa_chiltuipa_lang::t("clear")))
                        } else {
                            let count = self.secrets.get(&field.key).map_or(0, Secret::char_len);
                            let said = chilpa_chiltuipa_lang::t_args(
                                "{}, secret, {} characters",
                                &[&field.label, &count.to_string()],
                            );
                            if count == 0 && !field.required {
                                Some(format!("{said}. {}", chilpa_chiltuipa_lang::t("Delete clears the stored value")))
                            } else {
                                Some(said)
                            }
                        }
                    }
                    FormControl::Copy => {
                        Some(format!("{}: {}", field.label, self.string_val(&field.key)))
                    }
                    _ if !field.description.is_empty() => Some(field.description.clone()),
                    _ => None,
                }
            }
            FormTarget::Link(i) => self.doc.links.get(i).map(|l| l.url.clone()),
            _ => None,
        }
    }
}

/// Whether this effect needs a second yes, as Chilpa's form contract requires.
pub fn needs_second_confirmation(effect: DestructiveEffect) -> bool {
    !matches!(effect, DestructiveEffect::Settings)
}

/// Chilpa's destructive action confirmation message.
pub fn destructive_message(effect: DestructiveEffect) -> String {
    match effect {
        DestructiveEffect::Account => chilpa_chiltuipa_lang::t(
            "This removes the plugin's saved account session and account-related data from this device. You will need to sign in again.",
        ),
        DestructiveEffect::Files => chilpa_chiltuipa_lang::t(
            "This permanently deletes files managed by the plugin. Review the affected files in the plugin's description.",
        ),
        DestructiveEffect::Settings => chilpa_chiltuipa_lang::t(
            "This replaces the plugin's saved settings. Review the affected settings before proceeding.",
        ),
        DestructiveEffect::Cache => chilpa_chiltuipa_lang::t(
            "This permanently clears cached plugin data. Content may need to be downloaded again.",
        ),
    }
}
