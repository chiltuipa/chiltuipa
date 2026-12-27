//! The plugins page's seam: opens it, hands it the keys, and carries out
//! what it asks through the facade.
//!
//! Invariants: the page is `Some` exactly while it is open and then takes
//! every key but the global ones (`page_passes`); a key it does not use
//! does nothing; every step goes through `plugin_center_command`, so
//! the facade alone decides what is allowed, verifies checksums, and keeps
//! credentials only where Chilpa keeps them; typed secrets go straight into
//! Chilpa's submission and are wiped immediately; keys typed ahead while the
//! plugin centre is busy are dropped until hands rest.

use super::App;
use chilpa_plugins::read::CatalogOffer;
use chilpa_plugins::{Input, Model, Request, Snapshot};
use crossterm::event::{KeyEvent, KeyEventKind};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use url::Url;

const CATALOG_TABS: [&str; 3] = ["uninspected", "valid", "incompatible"];

/// Loads Chilpa's three compatible-catalog tabs and merges them.
#[derive(Default)]
pub(super) struct CatalogMerge {
    query: String,
    needed: bool,
    waiting: Option<usize>,
    collected: Vec<CatalogOffer>,
    merged: Vec<CatalogOffer>,
    ready: bool,
    held: Vec<Request>,
}

impl CatalogMerge {
    fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) fn merging(&self) -> bool {
        self.waiting.is_some()
    }

    fn ask(&mut self, query: String) {
        self.query = query;
        self.needed = true;
        self.waiting = None;
        self.collected.clear();
    }
}

fn is_ssh() -> bool {
    std::env::var_os("SSH_CONNECTION").is_some() || std::env::var_os("SSH_TTY").is_some()
}

fn has_display() -> bool {
    std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some()
}

fn resolve_local_path(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(chilpa_i18n::t("Enter a path to a local plugin ZIP file."));
    }
    if let Ok(url) = Url::parse(trimmed) {
        if url.scheme() == "file" {
            return url
                .to_file_path()
                .map_err(|()| chilpa_i18n::t("Choose a local ZIP file."));
        }
    }
    let expanded = if let Some(rest) = trimmed.strip_prefix("~/") {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        home.join(rest)
    } else {
        PathBuf::from(trimmed)
    };
    if expanded.is_absolute() {
        Ok(expanded)
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(expanded))
            .map_err(|_| chilpa_i18n::t("Could not resolve that path."))
    }
}

fn to_file_url(path: &Path) -> Option<String> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(path)
    };
    Url::from_file_path(abs).ok().map(Into::into)
}

impl App {
    pub fn open_plugins(&mut self) {
        self.close_pages();
        self.plugins_seen = None;
        self.plugins_updates = None;
        self.plugins_ahead = None;
        self.plugins_wait_poll = None;
        self.plugins_catalog.reset();
        self.plugins_catalog.ask(String::new());
        let document = self.api.plugin_center_json();
        let mut snapshot = chilpa_plugins::read(&document).unwrap_or_default();
        self.overlay_catalog(&mut snapshot);
        let mut model = Model::new(snapshot);
        model.set_ssh(is_ssh());
        if let Some((revision, updates_doc)) = self.api.plugin_notifications(u64::MAX) {
            self.plugins_updates = Some(revision);
            if let Ok(updates) = chilpa_plugins::read_updates(&updates_doc) {
                model.update_notifications(updates);
            }
        }
        self.plugins = Some(model);
    }

    pub(super) fn close_plugins(&mut self) {
        if let Some(mut page) = self.plugins.take() {
            if page.in_settings() {
                self.api.plugin_center_command("settings_closed", "{}");
            }
            page.wipe_secrets();
        }
        self.plugins_ahead = None;
        self.plugins_wait_poll = None;
        self.plugins_catalog.reset();
    }

    pub(super) fn plugins_key(&mut self, event: KeyEvent) {
        let Some(page) = &self.plugins else { return };
        let typing = page.typing();
        let Some(input) = chilpa_tui_plugins::input_for(event, typing) else {
            return;
        };
        let held = if typing {
            matches!(
                input,
                Input::Char(_)
                    | Input::Backspace
                    | Input::Up
                    | Input::Down
                    | Input::Left
                    | Input::Right
            )
        } else {
            matches!(
                input,
                Input::Up
                    | Input::Down
                    | Input::Left
                    | Input::Right
                    | Input::PageUp
                    | Input::PageDown
                    | Input::Home
                    | Input::End
            )
        };
        if event.kind == KeyEventKind::Repeat && !held {
            return;
        }
        if !matches!(input, Input::Esc | Input::No) && self.plugins_typed_ahead() {
            return;
        }
        let Some(mut page) = self.plugins.take() else {
            return;
        };
        let request = page.input(input);
        let close = matches!(request, Request::Close);
        self.plugins_handle(&mut page, request);
        if self.plugins.is_none() && !close {
            self.plugins = Some(page);
        }
    }

    /// Drops typed-ahead bursts arriving while the plugin centre is busy, and wipes any open secret buffer.
    fn plugins_typed_ahead(&mut self) -> bool {
        let Some(page) = &mut self.plugins else {
            return false;
        };
        let busy = page.busy() && page.in_settings();
        let before = self
            .plugins_ahead
            .filter(|at| busy || at.elapsed() < self.plugins_rest);
        if !busy && before.is_none() {
            if self.plugins_ahead.take().is_some() {
                page.notice.clear();
            }
            return false;
        }
        page.wipe_secrets();
        page.notice = chilpa_i18n::t("Typed too early: that was not used. Type it again.");
        self.plugins_ahead = Some(Instant::now());
        true
    }

    /// Pastes text into the active search bar, ZIP/URL/folder prompt, or settings form field.
    pub(super) fn plugins_paste(&mut self, text: &str) {
        if !self.plugins.as_ref().is_some_and(Model::typing) || self.plugins_typed_ahead() {
            return;
        }
        if let Some(page) = &mut self.plugins {
            page.paste(text);
        }
    }

    fn plugins_handle(&mut self, page: &mut Model, request: Request) {
        if self.plugins_catalog.waiting.is_some() && holds_for_catalog(&request) {
            self.plugins_catalog.held.push(request);
            return;
        }
        match request {
            Request::Nothing => {}
            Request::Close => {
                page.wipe_secrets();
                self.plugins_ahead = None;
                self.plugins_wait_poll = None;
                self.plugins_catalog.reset();
            }
            Request::Review(id) => {
                self.api
                    .plugin_center_command("review_permissions", &json!({"id": id}).to_string());
            }
            Request::Enable { id, revision } => {
                self.api.plugin_center_command(
                    "enable",
                    &json!({"id": id, "permission_revision": revision}).to_string(),
                );
            }
            Request::Disable(id) => {
                self.api
                    .plugin_center_command("disable", &json!({"id": id}).to_string());
            }
            Request::Uninstall(id) => {
                self.api
                    .plugin_center_command("uninstall", &json!({"id": id}).to_string());
            }
            Request::CancelPermissions => {
                self.api.plugin_center_command("cancel_permissions", "{}");
            }
            Request::InstallNative {
                id,
                repository,
                permission_revision,
            } => {
                let mut payload = json!({"id": id, "repository": repository});
                if let Some(rev) = permission_revision {
                    payload["permission_revision"] = rev.into();
                }
                self.api
                    .plugin_center_command("install_native", &payload.to_string());
            }
            Request::Prepare { repository, id } => {
                self.api.plugin_center_command(
                    "prepare",
                    &json!({"repository": repository, "id": id}).to_string(),
                );
                self.plugins_catalog.needed = true;
            }
            Request::InstallCompatible { domains } => {
                self.api
                    .plugin_center_command("install", &json!({"domains": domains}).to_string());
                self.plugins_catalog.needed = true;
            }
            Request::InstallLocal {
                path,
                permission_revision,
            } => match resolve_local_path(&path).and_then(|p| {
                to_file_url(&p).ok_or_else(|| chilpa_i18n::t("Choose a local ZIP file."))
            }) {
                Ok(uri) => {
                    if permission_revision.is_none() {
                        page.begin_local_install();
                    }
                    let mut payload = json!({"path": uri});
                    if let Some(rev) = permission_revision {
                        payload["permission_revision"] = rev.into();
                    }
                    self.api
                        .plugin_center_command("install_local", &payload.to_string());
                    self.plugins_catalog.needed = true;
                }
                Err(msg) => page.notice = msg,
            },
            Request::GrantNetwork { id } => {
                self.api.plugin_center_command(
                    "grant_network",
                    &json!({"id": id, "domain": "*"}).to_string(),
                );
            }
            Request::OpenSettings { id, page: subpage } => {
                self.plugins_wait_poll = None;
                let mut payload = json!({"id": id});
                if let Some(p) = subpage {
                    payload["page"] = p.into();
                }
                self.api
                    .plugin_center_command("settings", &payload.to_string());
            }
            Request::CloseSettings => {
                self.plugins_wait_poll = None;
                self.api.plugin_center_command("settings_closed", "{}");
            }
            Request::SubmitSettings {
                id: _,
                action,
                fields,
                revision,
            } => {
                let api = &mut self.api;
                page.with_submission(&action, &fields, &revision, |_, submission_json| {
                    api.plugin_center_command("submit", submission_json);
                });
            }
            Request::OpenSignIn {
                id,
                url,
                capture,
                revision,
            } => {
                let ssh = is_ssh();
                if !ssh && capture.is_some() && page.web_sign_in_available() {
                    if let Some(cap) = capture {
                        let payload = json!({
                            "id": id,
                            "url": url,
                            "capture": {
                                "until": cap.until,
                                "action": cap.action,
                                "field": cap.field,
                                "user_agent": cap.user_agent,
                            },
                            "revision": revision,
                        });
                        self.api
                            .plugin_center_command("web_sign_in", &payload.to_string());
                    }
                } else if ssh {
                    page.notice = chilpa_i18n::t("SSH session: copy the address shown on the page to open it in your browser.");
                } else {
                    match self.open_browser_url(&url) {
                        Ok(()) => {
                            page.notice = chilpa_i18n::t(
                                "Opened sign-in address in browser. Complete sign-in there.",
                            )
                        }
                        Err(err) => page.notice = err,
                    }
                }
            }
            Request::CopyText(text) => {
                page.notice = chilpa_i18n::t_args("Copy: {}", &[&text]);
            }
            Request::DownloadAccess { id, value } => {
                self.api.plugin_center_command(
                    "download_access",
                    &json!({"id": id, "value": value}).to_string(),
                );
            }
            Request::ExportFolder { id, path } => match resolve_local_path(&path).and_then(|p| {
                to_file_url(&p).ok_or_else(|| chilpa_i18n::t("Choose a local folder."))
            }) {
                Ok(uri) => self.api.plugin_center_command(
                    "export_folder",
                    &json!({"id": id, "path": uri}).to_string(),
                ),
                Err(msg) => page.notice = msg,
            },
            Request::RestartPlugin(id) => {
                self.api
                    .plugin_center_command("restart", &json!({"id": id}).to_string());
            }
            Request::Integration { id, field, enabled } => {
                self.api.plugin_center_command(
                    "integration",
                    &json!({"id": id, "field": field, "enabled": enabled}).to_string(),
                );
            }
            Request::LibraryVisibility { id, enabled } => {
                self.api.plugin_center_command(
                    "library_visibility",
                    &json!({"id": id, "enabled": enabled}).to_string(),
                );
            }
            Request::SidebarPosition { id, position } => {
                self.api.plugin_center_command(
                    "sidebar_position",
                    &json!({"id": id, "position": position}).to_string(),
                );
            }
            Request::Tint { id, enabled } => {
                self.api.plugin_center_command(
                    "tint",
                    &json!({"id": id, "enabled": enabled}).to_string(),
                );
            }
            Request::UpdatesCheck => {
                self.api.plugin_updates_command("updates_check", "{}");
            }
            Request::UpdatesApply => {
                self.api.plugin_updates_command("updates_apply", "{}");
            }
            Request::UpdatesAutomatic(enabled) => {
                self.api.plugin_updates_command(
                    "updates_automatic",
                    &json!({"enabled": enabled}).to_string(),
                );
            }
            Request::AddRepository(url) => {
                self.api
                    .plugin_center_command("add", &json!({"url": url}).to_string());
                self.plugins_catalog.needed = true;
            }
            Request::RefreshRepository(id) => {
                if id == "native" {
                    self.api.plugin_center_command("refresh", "{}");
                } else {
                    self.api.plugin_center_command(
                        "refresh_repository",
                        &json!({"id": id}).to_string(),
                    );
                }
                self.plugins_catalog.needed = true;
            }
            Request::RemoveRepository(id) => {
                self.api
                    .plugin_center_command("remove_repository", &json!({"id": id}).to_string());
                self.plugins_catalog.needed = true;
            }
            Request::FilterCatalog { text } => {
                self.plugins_catalog.query = text;
                self.plugins_catalog.needed = true;
                if self.plugins_catalog.waiting.is_none() {
                    self.start_catalog_merge();
                }
            }
        }
    }

    fn open_browser_url(&mut self, url: &str) -> Result<(), String> {
        if !chilpa_plugins::read::valid_web_url(url) {
            return Err(chilpa_i18n::t("Refused to open an invalid web address."));
        }
        if let Some(hook) = self.open_url.as_mut() {
            return hook(url);
        }
        if is_ssh() || !has_display() {
            return Err(chilpa_i18n::t(
                "No local browser available. Copy the address shown on the page.",
            ));
        }
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        Command::new(opener)
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|_| {
                chilpa_i18n::t(
                    "Could not launch your web browser. Copy the address shown on the page.",
                )
            })
    }

    /// The facade's document again, when it changed; true when the page now shows something else.
    pub fn plugins_refresh(&mut self) -> bool {
        if self.plugins.is_none() {
            return false;
        }
        let mut waited = self.plugins.as_mut().is_some_and(|page| page.tick());
        if let Some((revision, updates_doc)) = self
            .api
            .plugin_notifications(self.plugins_updates.unwrap_or(u64::MAX))
        {
            self.plugins_updates = Some(revision);
            if let Some(page) = &mut self.plugins {
                if let Ok(updates) = chilpa_plugins::read_updates(&updates_doc) {
                    let before = page.automatic;
                    page.update_notifications(updates);
                    waited |= before != page.automatic || !updates_doc.is_empty();
                } else {
                    let automatic = chilpa_plugins::automatic(&updates_doc);
                    waited |= page.automatic != automatic;
                    page.automatic = automatic;
                }
            }
        }
        if let Some((id, every_ms)) = self.plugins.as_ref().and_then(|p| p.settings_wait()) {
            let interval = Duration::from_millis(every_ms.max(250));
            let due = self
                .plugins_wait_poll
                .is_none_or(|at| at.elapsed() >= interval);
            if due {
                self.plugins_wait_poll = Some(Instant::now());
                let payload = json!({"id": id, "refresh": true}).to_string();
                self.api.plugin_center_command("settings", &payload);
            }
        } else {
            self.plugins_wait_poll = None;
        }
        let snapshot_changed = if let Some((revision, document)) =
            self.api.plugin_center_snapshot(self.plugins_seen)
        {
            self.plugins_seen = Some(revision);
            if let Ok(mut snapshot) = chilpa_plugins::read(&document) {
                self.advance_catalog_merge(&snapshot);
                self.overlay_catalog(&mut snapshot);
                if let Some(page) = &mut self.plugins {
                    page.update(snapshot);
                }
                true
            } else {
                false
            }
        } else {
            false
        };
        if self.plugins_catalog.needed
            && self.plugins_catalog.waiting.is_none()
            && !self.plugins.as_ref().is_some_and(Model::busy)
        {
            self.start_catalog_merge();
        }
        if self.plugins_catalog.waiting.is_some() && !self.plugins.as_ref().is_some_and(Model::busy)
        {
            let document = self.api.plugin_center_json();
            if let Ok(mut snapshot) = chilpa_plugins::read(&document) {
                self.advance_catalog_merge(&snapshot);
                self.overlay_catalog(&mut snapshot);
                if let Some(page) = &mut self.plugins {
                    page.update(snapshot);
                }
            }
        }
        if self.plugins_catalog.waiting.is_none() {
            self.flush_held_plugin_requests();
        }
        waited || snapshot_changed
    }

    fn overlay_catalog(&self, snapshot: &mut Snapshot) {
        if self.plugins_catalog.ready {
            snapshot.compatible_catalog = self.plugins_catalog.merged.clone();
        }
    }

    fn start_catalog_merge(&mut self) {
        if self.plugins.as_ref().is_some_and(Model::busy) {
            self.plugins_catalog.needed = true;
            return;
        }
        self.plugins_catalog.collected.clear();
        self.plugins_catalog.waiting = Some(0);
        self.plugins_catalog.needed = false;
        self.send_catalog_filter(0);
    }

    fn send_catalog_filter(&mut self, tab: usize) {
        let text = self.plugins_catalog.query.clone();
        self.api.plugin_center_command(
            "filter",
            &json!({"text": text, "tab": CATALOG_TABS[tab]}).to_string(),
        );
    }

    fn advance_catalog_merge(&mut self, snapshot: &Snapshot) {
        let Some(at) = self.plugins_catalog.waiting else {
            return;
        };
        if snapshot.busy {
            return;
        }
        if self.plugins_catalog.needed {
            self.start_catalog_merge();
            return;
        }
        let want_query = self.plugins_catalog.query.to_lowercase();
        if snapshot.catalog_tab != CATALOG_TABS[at] || snapshot.catalog_query != want_query {
            self.send_catalog_filter(at);
            return;
        }
        merge_offers(
            &mut self.plugins_catalog.collected,
            &snapshot.compatible_catalog,
        );
        if at + 1 < CATALOG_TABS.len() {
            self.plugins_catalog.waiting = Some(at + 1);
            self.send_catalog_filter(at + 1);
        } else {
            self.plugins_catalog.merged = std::mem::take(&mut self.plugins_catalog.collected);
            self.plugins_catalog.waiting = None;
            self.plugins_catalog.ready = true;
            if self.plugins_catalog.needed {
                self.start_catalog_merge();
            }
        }
    }

    fn flush_held_plugin_requests(&mut self) {
        let held = std::mem::take(&mut self.plugins_catalog.held);
        if held.is_empty() {
            return;
        }
        let Some(mut page) = self.plugins.take() else {
            return;
        };
        for request in held {
            let close = matches!(request, Request::Close);
            self.plugins_handle(&mut page, request);
            if close {
                return;
            }
        }
        self.plugins = Some(page);
    }
}

fn holds_for_catalog(request: &Request) -> bool {
    !matches!(
        request,
        Request::Nothing
            | Request::Close
            | Request::CopyText(_)
            | Request::FilterCatalog { .. }
            | Request::OpenSignIn { .. }
    )
}

fn merge_offers(into: &mut Vec<CatalogOffer>, extra: &[CatalogOffer]) {
    for offer in extra {
        if !into
            .iter()
            .any(|seen| seen.id == offer.id && seen.repository_id == offer.repository_id)
        {
            into.push(offer.clone());
        }
    }
}
