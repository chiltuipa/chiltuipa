//! Key handling per tab and step: the part of [`Model`] that turns input into requests.

use super::*;

impl Model {
    pub(crate) fn search_input(&mut self, input: Input) -> Request {
        match input {
            Input::Esc => {
                self.searching = false;
                self.query.clear();
                self.reset_catalog_cursor();
                return Request::FilterCatalog {
                    text: String::new(),
                };
            }
            Input::Toggle => {
                self.searching = false;
                self.reset_catalog_cursor();
                return Request::FilterCatalog {
                    text: self.query.clone(),
                };
            }
            Input::Backspace => {
                self.query.pop();
                self.reset_catalog_cursor();
                return Request::FilterCatalog {
                    text: self.query.clone(),
                };
            }
            Input::Char(c) if !c.is_control() && self.query.len() < 120 => {
                self.query.push(c);
                self.reset_catalog_cursor();
                return Request::FilterCatalog {
                    text: self.query.clone(),
                };
            }
            _ => {}
        }
        Request::Nothing
    }

    pub(crate) fn reset_catalog_cursor(&mut self) {
        let len = self.filtered_catalog().len();
        self.catalog_cursor = if len == 0 { None } else { Some(0) };
    }

    pub(crate) fn installed_input(&mut self, input: Input) -> Request {
        let last = self.count().saturating_sub(1);
        let jump = self.room.max(1);
        let Some(at) = self.cursor else {
            return Request::Nothing;
        };
        match input {
            Input::Up => self.cursor = Some(at.saturating_sub(1)),
            Input::Down => self.cursor = Some((at + 1).min(last)),
            Input::PageUp => self.cursor = Some(at.saturating_sub(jump)),
            Input::PageDown => self.cursor = Some((at + jump).min(last)),
            Input::Home => self.cursor = Some(0),
            Input::End => self.cursor = Some(last),
            Input::Toggle => {
                let Some(item) = self.current().cloned() else {
                    return Request::Nothing;
                };
                if item.enabled {
                    self.expect = Some(Expect::Off(item.id.clone()));
                    self.notice = chilpa_i18n::t("Waiting for Chilpa to turn the plugin off.");
                    return Request::Disable(item.id);
                }
                if !item.unavailable.is_empty() {
                    self.notice = with_package_name(&item.unavailable);
                    return Request::Nothing;
                }
                self.notice = chilpa_i18n::t("Asking Chilpa what the plugin may do.");
                self.step = Step::Reviewing(item.id.clone(), Instant::now());
                return Request::Review(item.id);
            }
            Input::Remove => {
                if let Some(item) = self.current() {
                    self.step = Step::ConfirmRemove {
                        id: item.id.clone(),
                        name: item.name.clone(),
                    };
                    self.reset_question();
                }
            }
            Input::Settings => {
                let Some(item) = self.current().cloned() else {
                    return Request::Nothing;
                };
                let has_form = item.enabled && (item.settings || item.has_origin);
                let has_host = item.folder_write || item.downloads || item.limited_network;
                if !has_form && !item.integration_available && !has_host {
                    self.notice = if item.enabled {
                        chilpa_i18n::t("This plugin has no settings.")
                    } else {
                        chilpa_i18n::t("Turn the plugin on first to open its settings.")
                    };
                    return Request::Nothing;
                }
                let settled_seen = self.snapshot.settled.as_ref().map(|s| s.number);
                let mut form_state = FormState::new(&item, settled_seen);
                if !has_form {
                    // Nothing to load: the page is the host's own controls.
                    form_state.loading = false;
                    if item.integration_available {
                        form_state.tab = form::SettingsTab::Integration;
                    }
                }
                self.form = Some(form_state);
                self.step = Step::Settings;
                self.notice.clear();
                if has_form {
                    return Request::OpenSettings {
                        id: item.id,
                        page: None,
                    };
                }
            }
            _ => {}
        }
        Request::Nothing
    }

    pub(crate) fn catalog_input(&mut self, input: Input) -> Request {
        let list = self.filtered_catalog();
        let last = list.len().saturating_sub(1);
        let jump = self.room.max(1);
        let Some(at) = self.catalog_cursor else {
            return Request::Nothing;
        };
        match input {
            Input::Up => self.catalog_cursor = Some(at.saturating_sub(1)),
            Input::Down => self.catalog_cursor = Some((at + 1).min(last)),
            Input::PageUp => self.catalog_cursor = Some(at.saturating_sub(jump)),
            Input::PageDown => self.catalog_cursor = Some((at + jump).min(last)),
            Input::Home => self.catalog_cursor = Some(0),
            Input::End => self.catalog_cursor = Some(last),
            Input::Install | Input::Toggle => {
                let Some(entry) = list.get(at).cloned() else {
                    return Request::Nothing;
                };
                if !entry.unavailable.is_empty() {
                    self.notice = with_package_name(&entry.unavailable);
                    return Request::Nothing;
                }
                if !entry.problem.is_empty() {
                    self.notice = with_package_name(&entry.problem);
                    return Request::Nothing;
                }
                if entry.compatible {
                    self.notice = chilpa_i18n::t_args("Inspecting {}…", &[&entry.name]);
                    self.step = Step::Reviewing(entry.id.clone(), Instant::now());
                    return Request::Prepare {
                        repository: entry.repository_id,
                        id: entry.id,
                    };
                }
                if entry.third_party {
                    self.step = Step::ConfirmThirdParty(entry);
                    self.reset_question();
                    return Request::Nothing;
                }
                self.step = Step::Installing(entry.id.clone(), Instant::now());
                self.notice = chilpa_i18n::t_args("Installing {}…", &[&entry.name]);
                return Request::InstallNative {
                    id: entry.id,
                    repository: entry.repository_id,
                    permission_revision: None,
                };
            }
            _ => {}
        }
        Request::Nothing
    }

    pub(crate) fn updates_input(&mut self, input: Input) -> Request {
        let list = self.update_rows();
        let last = list.len().saturating_sub(1);
        let jump = self.room.max(1);
        let Some(at) = self.updates_cursor else {
            return Request::Nothing;
        };
        match input {
            Input::Up => self.updates_cursor = Some(at.saturating_sub(1)),
            Input::Down => self.updates_cursor = Some((at + 1).min(last)),
            Input::PageUp => self.updates_cursor = Some(at.saturating_sub(jump)),
            Input::PageDown => self.updates_cursor = Some((at + jump).min(last)),
            Input::Home => self.updates_cursor = Some(0),
            Input::End => self.updates_cursor = Some(last),
            Input::Toggle => return self.apply_update_input(),
            _ => {}
        }
        Request::Nothing
    }

    pub(crate) fn apply_update_input(&mut self) -> Request {
        if self.tab != Tab::Updates {
            let has_on_row =
                self.tab == Tab::Catalog && self.current_catalog().is_some_and(|c| c.update);
            if !has_on_row {
                self.notice = chilpa_i18n::t("Open Updates (Tab) to review and install updates.");
                return Request::Nothing;
            }
            if let Some(entry) = self.current_catalog() {
                if !entry.unavailable.is_empty() {
                    self.notice = with_package_name(&entry.unavailable);
                    return Request::Nothing;
                }
                if !entry.problem.is_empty() {
                    self.notice = with_package_name(&entry.problem);
                    return Request::Nothing;
                }
                if entry.compatible {
                    self.notice = chilpa_i18n::t_args("Inspecting {}…", &[&entry.name]);
                    self.step = Step::Reviewing(entry.id.clone(), Instant::now());
                    return Request::Prepare {
                        repository: entry.repository_id,
                        id: entry.id,
                    };
                }
                self.step = Step::Installing(entry.id.clone(), Instant::now());
                self.notice = chilpa_i18n::t_args("Updating {}…", &[&entry.name]);
                return Request::InstallNative {
                    id: entry.id,
                    repository: entry.repository_id,
                    permission_revision: None,
                };
            }
        }
        let rows = self.update_rows();
        if rows.is_empty() {
            self.notice = chilpa_i18n::t("No plugin updates available.");
            return Request::Nothing;
        }
        let selected = self.updates_cursor.and_then(|at| rows.get(at));
        if let Some(row) = selected {
            if !row.repository.is_empty()
                && row.phase != "updated"
                && row.adapter != "native"
                && !row.adapter.is_empty()
            {
                // A compatible plugin is inspected first, as from the catalog.
                self.notice = chilpa_i18n::t_args("Inspecting {}…", &[&row.name]);
                self.step = Step::Reviewing(row.id.clone(), Instant::now());
                return Request::Prepare {
                    repository: row.repository.clone(),
                    id: row.id.clone(),
                };
            }
            if !row.repository.is_empty() && row.phase != "updated" {
                self.step = Step::Installing(row.id.clone(), Instant::now());
                self.notice = chilpa_i18n::t_args("Updating {}…", &[&row.name]);
                return Request::InstallNative {
                    id: row.id.clone(),
                    repository: row.repository.clone(),
                    permission_revision: None,
                };
            }
        }
        self.notice = chilpa_i18n::t("Applying plugin updates…");
        Request::UpdatesApply
    }

    pub(crate) fn repo_entries(&self) -> Vec<(String, String, bool)> {
        let mut out = Vec::new();
        if !self.snapshot.native_repository.is_empty() {
            out.push((
                "native".into(),
                format!(
                    "{} — {}",
                    chilpa_i18n::t("Chilpa plugins"),
                    self.snapshot.native_repository
                ),
                false,
            ));
        }
        if !self.snapshot.third_party_repository.is_empty() {
            out.push((
                "third-party".into(),
                format!(
                    "{} — {}",
                    chilpa_i18n::t("Third-party plugins"),
                    self.snapshot.third_party_repository
                ),
                false,
            ));
        }
        for r in &self.snapshot.repositories {
            out.push((r.id.clone(), r.url.clone(), true));
        }
        out
    }

    pub(crate) fn repositories_input(&mut self, input: Input) -> Request {
        let Step::Repositories {
            mut at,
            mut adding,
            mut url,
            confirm_remove,
            confirm_again,
        } = self.step.clone()
        else {
            return Request::Nothing;
        };
        if let Some((repo_id, repo_url)) = confirm_remove {
            match input {
                Input::Yes if self.armed() => {
                    if !confirm_again {
                        self.reset_question();
                        self.step = Step::Repositories {
                            at,
                            adding: false,
                            url,
                            confirm_remove: Some((repo_id, repo_url)),
                            confirm_again: true,
                        };
                        self.notice = chilpa_i18n::t("Confirm again: this cannot be undone.");
                        return Request::Nothing;
                    }
                    self.step = Step::Repositories {
                        at: at.saturating_sub(1),
                        adding: false,
                        url,
                        confirm_remove: None,
                        confirm_again: false,
                    };
                    self.notice = chilpa_i18n::t("Removing repository…");
                    return Request::RemoveRepository(repo_id);
                }
                Input::Yes => self.notice = chilpa_i18n::t("Read the question first."),
                Input::No | Input::Esc => {
                    self.step = Step::Repositories {
                        at,
                        adding: false,
                        url,
                        confirm_remove: None,
                        confirm_again: false,
                    };
                    self.notice.clear();
                }
                _ => {
                    self.step = Step::Repositories {
                        at,
                        adding: false,
                        url,
                        confirm_remove: Some((repo_id, repo_url)),
                        confirm_again,
                    }
                }
            }
            return Request::Nothing;
        }
        if adding {
            match input {
                Input::Esc => {
                    adding = false;
                    url.clear();
                }
                Input::Toggle => {
                    let trimmed = url.trim().to_string();
                    adding = false;
                    url.clear();
                    self.step = Step::Repositories {
                        at,
                        adding,
                        url,
                        confirm_remove: None,
                        confirm_again: false,
                    };
                    if !trimmed.is_empty() {
                        self.notice = chilpa_i18n::t("Adding plugin repository…");
                        return Request::AddRepository(trimmed);
                    }
                    return Request::Nothing;
                }
                Input::Backspace => {
                    url.pop();
                }
                Input::Char(c) if !c.is_control() && url.len() < 1024 => {
                    url.push(c);
                }
                _ => {}
            }
            self.step = Step::Repositories {
                at,
                adding,
                url,
                confirm_remove: None,
                confirm_again: false,
            };
            return Request::Nothing;
        }
        let entries = self.repo_entries();
        let last = entries.len().saturating_sub(1);
        match input {
            Input::Esc => {
                self.step = Step::List;
                self.notice.clear();
                return Request::Nothing;
            }
            Input::Up => at = at.saturating_sub(1),
            Input::Down => at = (at + 1).min(last),
            Input::PageUp => at = at.saturating_sub(self.room.max(1)),
            Input::PageDown => at = (at + self.room.max(1)).min(last),
            Input::Home => at = 0,
            Input::End => at = last,
            Input::Search | Input::Char('a') => {
                adding = true;
                url.clear();
            }
            Input::Toggle | Input::Char('r') => {
                if let Some((id, ..)) = entries.get(at) {
                    let id = id.clone();
                    self.step = Step::Repositories {
                        at,
                        adding,
                        url,
                        confirm_remove: None,
                        confirm_again: false,
                    };
                    self.notice = chilpa_i18n::t("Refreshing repository…");
                    return Request::RefreshRepository(id);
                }
            }
            Input::Remove => {
                if let Some((id, rurl, true)) = entries.get(at) {
                    self.reset_question();
                    self.step = Step::Repositories {
                        at,
                        adding: false,
                        url,
                        confirm_remove: Some((id.clone(), rurl.clone())),
                        confirm_again: false,
                    };
                    return Request::Nothing;
                } else {
                    self.notice = chilpa_i18n::t("Built-in catalogs cannot be removed.");
                }
            }
            _ => {}
        }
        self.step = Step::Repositories {
            at,
            adding,
            url,
            confirm_remove: None,
            confirm_again: false,
        };
        Request::Nothing
    }

    pub(crate) fn settings_input(&mut self, input: Input) -> Request {
        let Some(mut form_state) = self.form.take() else {
            self.step = Step::List;
            return Request::Nothing;
        };
        let item = self
            .snapshot
            .items
            .iter()
            .find(|i| i.id == form_state.id)
            .cloned();
        let has_error = !self.snapshot.error.is_empty();
        let typing = form_state.typing(item.as_ref(), has_error);
        let outcome = match input {
            Input::Esc => {
                form_state.wipe_secrets();
                self.step = Step::List;
                self.notice.clear();
                return Request::CloseSettings;
            }
            Input::Tab => {
                form_state.switch_tab(item.as_ref());
                FormOutcome::Nothing
            }
            Input::Up => {
                form_state.move_focus(-1, item.as_ref(), has_error);
                FormOutcome::Nothing
            }
            Input::Down => {
                form_state.move_focus(1, item.as_ref(), has_error);
                FormOutcome::Nothing
            }
            Input::Home if !typing => {
                form_state.move_focus(-1000, item.as_ref(), has_error);
                FormOutcome::Nothing
            }
            Input::End if !typing => {
                form_state.move_focus(1000, item.as_ref(), has_error);
                FormOutcome::Nothing
            }
            Input::PageUp if !typing => {
                form_state.move_focus(-(self.room.max(1) as isize), item.as_ref(), has_error);
                FormOutcome::Nothing
            }
            Input::PageDown if !typing => {
                form_state.move_focus(self.room.max(1) as isize, item.as_ref(), has_error);
                FormOutcome::Nothing
            }
            Input::Left if !typing => form_state.activate(-1, item.as_ref(), has_error),
            Input::Right if !typing => form_state.activate(1, item.as_ref(), has_error),
            Input::Space if !typing => form_state.activate(1, item.as_ref(), has_error),
            Input::Toggle => form_state.activate(1, item.as_ref(), has_error),
            Input::CheckUpdates if !typing => {
                match form_state.current_target(item.as_ref(), has_error) {
                    Some(form::FormTarget::Link(_)) | Some(form::FormTarget::Field(_)) => {
                        form_state.activate(1, item.as_ref(), has_error)
                    }
                    _ => FormOutcome::RefreshSettings,
                }
            }
            Input::Backspace if typing => {
                form_state.backspace(item.as_ref(), has_error);
                FormOutcome::Nothing
            }
            Input::Char(c) if typing => {
                form_state.push_char(c, item.as_ref(), has_error);
                FormOutcome::Nothing
            }
            _ => FormOutcome::Nothing,
        };
        let plugin_id = form_state.id.clone();
        let plugin_name = form_state.name.clone();
        let revision = form_state.doc.revision.clone();
        self.form = Some(form_state);
        match outcome {
            FormOutcome::Nothing => Request::Nothing,
            FormOutcome::Close => {
                self.form = None;
                self.step = Step::List;
                Request::CloseSettings
            }
            FormOutcome::Submit {
                action,
                fields,
                revision,
            } => {
                self.notice = chilpa_i18n::t("Sending…");
                Request::SubmitSettings {
                    id: plugin_id,
                    action,
                    fields,
                    revision,
                }
            }
            FormOutcome::ConfirmDestructive { action, revision } => {
                if let Some(effect) = action.destructive {
                    self.reset_question();
                    self.step = Step::ConfirmDestructive {
                        id: plugin_id,
                        plugin_name,
                        action_key: action.key,
                        action_label: action.label,
                        effect,
                        fields: action.fields,
                        revision,
                        again: false,
                    };
                }
                Request::Nothing
            }
            FormOutcome::OpenLink(FormLink { url, capture, .. }) => {
                if valid_web_url(&url) {
                    Request::OpenSignIn {
                        id: plugin_id,
                        url,
                        capture,
                        revision,
                    }
                } else {
                    let page = url.trim_start_matches('/').to_string();
                    Request::OpenSettings {
                        id: plugin_id,
                        page: Some(page),
                    }
                }
            }
            FormOutcome::CopyText(text) => {
                if text.is_empty() {
                    Request::Nothing
                } else {
                    self.notice = chilpa_i18n::t_args("Copied: {}", &[&text]);
                    Request::CopyText(text)
                }
            }
            FormOutcome::SetDownloadAccess(value) => Request::DownloadAccess {
                id: plugin_id,
                value,
            },
            FormOutcome::OpenExportPrompt => {
                let current = item.map(|i| i.export_folder).unwrap_or_default();
                self.step = Step::ExportPrompt {
                    id: plugin_id,
                    input: current,
                };
                Request::Nothing
            }
            FormOutcome::AskGrantNetwork => {
                self.reset_question();
                self.step = Step::Allow {
                    id: plugin_id,
                    name: plugin_name,
                    version: String::new(),
                    permissions: vec![chilpa_i18n::t(
                        "Network access, including authentication, artwork and audio servers discovered by the plugin",
                    )],
                    revision: String::new(),
                    complete: true,
                    update: false,
                    local_update: false,
                    path: String::new(),
                    repository: String::new(),
                    network_only: true,
                };
                Request::Nothing
            }
            FormOutcome::RestartPlugin => Request::RestartPlugin(plugin_id),
            FormOutcome::Integration { field, enabled } => Request::Integration {
                id: plugin_id,
                field,
                enabled,
            },
            FormOutcome::LibraryVisibility(enabled) => Request::LibraryVisibility {
                id: plugin_id,
                enabled,
            },
            FormOutcome::SidebarPosition(position) => Request::SidebarPosition {
                id: plugin_id,
                position,
            },
            FormOutcome::Tint(enabled) => Request::Tint {
                id: plugin_id,
                enabled,
            },
            FormOutcome::RefreshSettings => Request::OpenSettings {
                id: plugin_id,
                page: None,
            },
        }
    }
}
