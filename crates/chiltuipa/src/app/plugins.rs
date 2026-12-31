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
use chilpa_chiltuipa_plugins::read::{CatalogOffer, Item};
use chilpa_chiltuipa_plugins::{file_url_of, Input, Model, Request, Snapshot};
use crossterm::event::{KeyEvent, KeyEventKind};
use serde_json::json;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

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
    /// The last request for a tab came back with an error and without that tab.
    refused: bool,
    held: Vec<Request>,
}

impl CatalogMerge {
    fn reset_keeping_actions(&mut self) {
        let held: Vec<Request> = self
            .held
            .drain(..)
            .filter(stays_after_close)
            .collect();
        *self = Self::default();
        self.held = held;
    }

    pub(super) fn merging(&self) -> bool {
        self.waiting.is_some() || !self.held.is_empty()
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

/// The program that hands an address to the browser, called directly and never through a shell; `None` where no browser can show.
/// Only Linux (and what is like it) names its display in the environment.
fn browser_opener(system: &str, display: bool) -> Option<(&'static str, &'static [&'static str])> {
    match system {
        "macos" => Some(("open", &[])),
        "windows" => Some(("rundll32.exe", &["url.dll,FileProtocolHandler"])),
        _ => display.then_some(("xdg-open", &[])),
    }
}

impl App {
    pub fn open_plugins(&mut self) {
        self.close_pages();
        self.plugins_seen = None;
        self.plugins_known = false;
        self.plugins_updates = None;
        self.plugins_ahead = None;
        self.plugins_wait_poll = None;
        self.plugins_catalog.reset_keeping_actions();
        self.plugins_catalog.ask(String::new());
        let document = self.api.plugin_center_json();
        let mut snapshot = chilpa_chiltuipa_plugins::read(&document).unwrap_or_default();
        self.overlay(&mut snapshot);
        let mut model = Model::new(snapshot);
        model.set_ssh(is_ssh());
        if let Some((revision, updates_doc)) = self.api.plugin_notifications(u64::MAX) {
            self.plugins_updates = Some(revision);
            if let Ok(updates) = chilpa_chiltuipa_plugins::read_updates(&updates_doc) {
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
        self.plugins_catalog.reset_keeping_actions();
    }

    pub(super) fn plugins_key(&mut self, event: KeyEvent) {
        let Some(page) = &self.plugins else { return };
        let typing = page.typing();
        let Some(input) = chilpa_chiltuipa_tui_plugins::input_for(event, typing) else {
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
        let unsent = page.waiting() && page.held();
        let request = page.input(input);
        if unsent && !page.waiting() {
            // Cancelled before it was sent: it is not sent later either. The page's own request is the last of its kind.
            if let Some(at) = self.plugins_catalog.held.iter().rposition(page_waits_for) {
                self.plugins_catalog.held.remove(at);
            }
            page.set_held(false);
        }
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
        page.notice = crate::lang::t("Typed too early: that was not used. Type it again.");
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
        // Chilpa drops a command that comes while another one runs, so what must not get lost waits for its turn.
        let center_busy = one_at_a_time(&request)
            && chilpa_chiltuipa_plugins::read(&self.api.plugin_center_json())
                .is_ok_and(|s| s.busy);
        if (self.plugins_catalog.waiting.is_some() && holds_for_catalog(&request))
            || ((page.busy() || center_busy || !self.plugins_catalog.held.is_empty())
                && one_at_a_time(&request))
        {
            if let Request::InstallLocal { path, permission_revision: None } = &request {
                if file_url_of(path).is_none() {
                    page.notice = crate::lang::t("Choose a local ZIP file.");
                    return;
                }
                page.begin_local_install();
            }
            if page_waits_for(&request) {
                page.set_held(true);
            }
            self.plugins_catalog.held.push(request);
            return;
        }
        match request {
            Request::Nothing => {}
            Request::Close => {
                page.wipe_secrets();
                self.plugins_ahead = None;
                self.plugins_wait_poll = None;
                self.plugins_catalog.reset_keeping_actions();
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
            } => match file_url_of(&path) {
                Some(uri) => {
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
                None => page.notice = crate::lang::t("Choose a local ZIP file."),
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
                id,
                action,
                fields,
                revision,
            } => {
                let api = &mut self.api;
                if page
                    .with_submission(&id, &action, &fields, &revision, |_, submission_json| {
                        api.plugin_center_command("submit", submission_json);
                    })
                    .is_none()
                {
                    page.notice.clear();
                }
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
                    page.notice = crate::lang::t("SSH session: copy the address shown on the page to open it in your browser.");
                } else {
                    match self.open_browser_url(&url) {
                        Ok(()) => {
                            page.notice = crate::lang::t(
                                "Opened sign-in address in browser. Complete sign-in there.",
                            )
                        }
                        Err(err) => page.notice = err,
                    }
                }
            }
            Request::CopyText(text) => {
                page.notice = crate::lang::t_args("Copy: {}", &[&text]);
            }
            Request::DownloadAccess { id, value } => {
                self.api.plugin_center_command(
                    "download_access",
                    &json!({"id": id, "value": value}).to_string(),
                );
            }
            Request::ExportFolder { id, path } => match file_url_of(&path) {
                Some(uri) => self.api.plugin_center_command(
                    "export_folder",
                    &json!({"id": id, "path": uri}).to_string(),
                ),
                None => page.notice = crate::lang::t("Choose a local folder."),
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

    pub(super) fn open_browser_url(&mut self, url: &str) -> Result<(), String> {
        if !chilpa_chiltuipa_plugins::read::valid_web_url(url) {
            return Err(crate::lang::t("Refused to open an invalid web address."));
        }
        self.open_with_system(url)
    }

    /// Opens a folder of this computer in its file manager. The address comes from the facade, never from a tag or a server.
    pub(super) fn open_folder_url(&mut self, url: &str) -> Result<(), String> {
        if !url.starts_with("file:///") {
            return Err(crate::lang::t("Refused to open an invalid web address."));
        }
        self.open_with_system(url)
    }

    fn open_with_system(&mut self, url: &str) -> Result<(), String> {
        if let Some(hook) = self.open_url.as_mut() {
            return hook(url);
        }
        let opener = browser_opener(std::env::consts::OS, has_display()).filter(|_| !is_ssh());
        let Some((opener, args)) = opener else {
            return Err(crate::lang::t(
                "No local browser available. Copy the address shown on the page.",
            ));
        };
        Command::new(opener)
            .args(args)
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|_| {
                crate::lang::t(
                    "Could not launch your web browser. Copy the address shown on the page.",
                )
            })
    }

    /// True after opening the plugins page until a document with a list of plugins, or with an error, was read. The first
    /// document may come before Chilpa has looked at the plugins at all: it has no list, which is not an empty one (#210).
    pub fn plugins_loading(&self) -> bool {
        !self.plugins_known && self.plugins.as_ref().is_some_and(|p| p.count() == 0)
    }

    /// What the screen reader mode shows and says in place of the list while the plugins are being read. The first list can
    /// take half a minute on a slow network when no plugin is installed, because Chilpa asks for its catalogs first (#210).
    pub(crate) fn plugins_loading_line(&self) -> Option<String> {
        self.plugins.as_ref().filter(|_| self.reader.on && self.plugins_loading()).and_then(Model::loading_line)
    }

    /// The facade's document again, when it changed; true when the page now shows something else.
    pub fn plugins_refresh(&mut self) -> bool {
        if self.plugins.is_none() {
            if !self.plugins_catalog.held.is_empty() {
                let busy = chilpa_chiltuipa_plugins::read(&self.api.plugin_center_json())
                    .is_ok_and(|s| s.busy);
                if !busy {
                    let request = self.plugins_catalog.held.remove(0);
                    self.send_deferred_plugin_request(request);
                }
            }
            return false;
        }
        let mut waited = self.plugins.as_mut().is_some_and(|page| page.tick());
        if let Some((revision, updates_doc)) = self
            .api
            .plugin_notifications(self.plugins_updates.unwrap_or(u64::MAX))
        {
            self.plugins_updates = Some(revision);
            if let Some(page) = &mut self.plugins {
                if let Ok(updates) = chilpa_chiltuipa_plugins::read_updates(&updates_doc) {
                    let before = page.automatic;
                    page.update_notifications(updates);
                    waited |= before != page.automatic || !updates_doc.is_empty();
                } else {
                    let automatic = chilpa_chiltuipa_plugins::automatic(&updates_doc);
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
            if let Ok(mut snapshot) = chilpa_chiltuipa_plugins::read(&document) {
                self.plugins_known |= snapshot.listed || !snapshot.error.is_empty();
                self.advance_catalog_merge(&snapshot);
                self.overlay(&mut snapshot);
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
            if let Ok(mut snapshot) = chilpa_chiltuipa_plugins::read(&document) {
                self.advance_catalog_merge(&snapshot);
                self.overlay(&mut snapshot);
                if let Some(page) = &mut self.plugins {
                    page.update(snapshot);
                }
            }
        }
        if self.plugins_catalog.waiting.is_none() && !self.plugins.as_ref().is_some_and(Model::busy) {
            self.flush_held_plugin_requests();
        }
        // The centre says nothing new while it waits for the network, and Chilpa may have been busy with its plugins before.
        let mut found = false;
        if self.plugins_loading() {
            let mut snapshot = chilpa_chiltuipa_plugins::read(&self.api.plugin_center_json()).unwrap_or_default();
            self.overlay(&mut snapshot);
            found = !snapshot.items.is_empty();
            if let (true, Some(page)) = (found, &mut self.plugins) {
                page.update(snapshot);
            }
        }
        waited || snapshot_changed || found
    }

    /// Fills in what the plugin centre's document does not have, or not yet.
    fn overlay(&self, snapshot: &mut Snapshot) {
        // With an error an empty list may be one that was never read: the centre starts with it.
        if snapshot.items.is_empty() && (!snapshot.listed || !snapshot.error.is_empty()) {
            snapshot.items = installed_here(&self.api.plugins());
            snapshot.early = !snapshot.items.is_empty();
        }
        if self.plugins_catalog.ready {
            snapshot.compatible_catalog = self.plugins_catalog.merged.clone();
        }
        // An inspection that waits for the catalog has not begun: the proposal there is the one of the time before.
        if self.plugins_catalog.held.iter().any(|request| matches!(request, Request::Prepare { .. })) {
            snapshot.proposal = None;
        }
    }

    fn start_catalog_merge(&mut self) {
        if self.plugins.as_ref().is_some_and(Model::busy) {
            self.plugins_catalog.needed = true;
            return;
        }
        self.plugins_catalog.collected.clear();
        self.plugins_catalog.waiting = Some(0);
        self.plugins_catalog.refused = false;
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
            // The error can be that of the command before, so the tab is asked for once more. After that there is none to wait
            // for: Chilpa does not get as far as the tab when it cannot read its list of repositories.
            if !snapshot.error.is_empty() && self.plugins_catalog.refused {
                self.plugins_catalog.waiting = None;
                return;
            }
            self.plugins_catalog.refused = !snapshot.error.is_empty();
            self.send_catalog_filter(at);
            return;
        }
        self.plugins_catalog.refused = false;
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
        if self.plugins_catalog.held.is_empty() {
            return;
        }
        let busy = chilpa_chiltuipa_plugins::read(&self.api.plugin_center_json())
            .is_ok_and(|s| s.busy);
        if busy {
            return;
        }
        let Some(mut page) = self.plugins.take() else {
            return;
        };
        // One at a time: Chilpa is busy with it from now on and would drop the next one.
        let mut rest = std::mem::take(&mut self.plugins_catalog.held);
        let request = rest.remove(0);
        page.set_held(rest.iter().any(page_waits_for));
        // The queue is empty during the call: a request that sees others waiting goes to their end, and none is ever sent.
        self.plugins_handle(&mut page, request);
        // What the call itself put back keeps its place before the others.
        self.plugins_catalog.held.append(&mut rest);
        self.plugins = Some(page);
    }

    fn send_deferred_plugin_request(&mut self, request: Request) {
        match request {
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
            Request::Enable { id, revision } => {
                self.api.plugin_center_command(
                    "enable",
                    &json!({"id": id, "permission_revision": revision}).to_string(),
                );
            }
            Request::GrantNetwork { id } => {
                self.api.plugin_center_command(
                    "grant_network",
                    &json!({"id": id, "domain": "*"}).to_string(),
                );
            }
            _ => {}
        }
    }
}

/// The plugins Chilpa has loaded from this computer, for as long as the plugin centre has no list: it asks for its catalogs
/// first, and without an answer from the network that takes half a minute (#510), or it ends in an error before its list.
/// They go through the same reader as the centre's own document. What only the centre knows (settings, integration, who
/// publishes it) comes with its list.
fn installed_here(plugins: &[chilpa_api::PluginInfo]) -> Vec<Item> {
    let rows: Vec<_> = plugins
        .iter()
        .map(|plugin| {
            json!({
                "id": plugin.id,
                "name": plugin.name,
                "version": plugin.version,
                "author": plugin.author,
                "description": plugin.description,
                "problem": plugin.problem,
                "permissions": plugin.asks,
                // On as the centre means it: approved before, and nothing new asked for since. A manifest that cannot be read
                // has no version.
                "enabled": plugin.wants_more && plugin.pending.is_empty() && !plugin.version.is_empty(),
            })
        })
        .collect();
    chilpa_chiltuipa_plugins::read(&json!({"installed": rows}).to_string()).map(|snapshot| snapshot.items).unwrap_or_default()
}

/// Actions the listener confirmed before closing the page while the catalog loaded.
fn stays_after_close(request: &Request) -> bool {
    matches!(
        request,
        Request::Disable(_)
            | Request::Uninstall(_)
            | Request::CancelPermissions
            | Request::Enable { .. }
            | Request::GrantNetwork { .. }
    )
}

/// What the page stays on its step for until the answer is there.
fn page_waits_for(request: &Request) -> bool {
    matches!(
        request,
        Request::Review(_)
            | Request::Prepare { .. }
            | Request::InstallNative { permission_revision: None, .. }
            | Request::InstallLocal { permission_revision: None, .. }
    )
}

/// What must not get lost while Chilpa is busy: the page tells the listener that it is being done.
fn one_at_a_time(request: &Request) -> bool {
    page_waits_for(request)
        || matches!(
            request,
            Request::Enable { .. }
                | Request::Disable(_)
                | Request::Uninstall(_)
                | Request::CancelPermissions
                | Request::GrantNetwork { .. }
                | Request::InstallNative { .. }
                | Request::InstallCompatible { .. }
                | Request::InstallLocal { .. }
        )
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

#[cfg(test)]
mod tests {
    use super::{browser_opener, App, Request};
    use std::time::{Duration, Instant};

    fn refresh_until(app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
        let until = Instant::now() + Duration::from_secs(60);
        while !done(app) {
            app.plugins_refresh();
            assert!(Instant::now() < until, "never: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn two_actions_held_while_the_catalog_loads_are_both_done_with_the_page_open() {
        let (api, _profile) = crate::services::capture_facade();
        let root = chilpa_api::Chilpa::plugins_dir();
        for id in ["app.example.first", "app.example.second"] {
            std::fs::create_dir_all(root.join(id)).unwrap();
            let manifest = format!(
                r#"{{"id":"{id}","name":"{id}","version":"1.0.0","api_version":1,"kind":"source","capabilities":[{{"type":"register_source"}}]}}"#
            );
            std::fs::write(root.join(id).join("manifest.json"), manifest).unwrap();
            std::fs::write(root.join(id).join("plugin.wasm"), b"\0asm\x01\0\0\0").unwrap();
        }
        let terminal = crate::term::Terminal { name: "test".into(), tmux: false, colors: None, text: None, dark: true, art: crate::art::Kind::Off };
        let mut app = App::new(api, terminal, false);
        app.open_plugins();
        refresh_until(&mut app, "both plugins listed and the catalog read", |app| {
            app.plugins.as_ref().is_some_and(|page| page.count() == 2 && !page.busy())
                && app.plugins_catalog.waiting.is_none()
                && !app.plugins_catalog.needed
        });
        app.start_catalog_merge();
        assert!(app.plugins_catalog.waiting.is_some(), "the catalog loads");
        let mut page = app.plugins.take().unwrap();
        for id in ["app.example.first", "app.example.second"] {
            app.plugins_handle(&mut page, Request::Uninstall(id.into()));
        }
        app.plugins = Some(page);
        assert_eq!(app.plugins_catalog.held.len(), 2, "both wait for the catalog");
        refresh_until(&mut app, "both actions carried out", |app| app.plugins.as_ref().is_some_and(|page| page.count() == 0));
        assert!(app.plugins_catalog.held.is_empty());
    }

    #[test]
    fn the_browser_opens_on_every_system_and_only_linux_needs_a_display() {
        assert_eq!(browser_opener("macos", false), Some(("open", &[][..])));
        assert_eq!(browser_opener("windows", false), Some(("rundll32.exe", &["url.dll,FileProtocolHandler"][..])));
        assert_eq!(browser_opener("linux", true), Some(("xdg-open", &[][..])));
        assert_eq!(browser_opener("linux", false), None);
    }
}
