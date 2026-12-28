//! The plugins page as data: installed plugins, official and third-party
//! catalogs, updates, repositories, ZIP installation, permission reviews, and
//! plugin settings forms.
//!
//! Nothing is judged here. The rows repeat what the plugin centre reports; a
//! step is returned as a [`Request`] for the program to carry out through the
//! facade, which owns every format and decides whether it is allowed.
//!
//! Invariants: a plugin is turned on or updated with new permissions only
//! after the permissions of the very revision the facade reviewed were shown
//! to the last line, the question was on screen for a moment, and the listener
//! said yes with a fresh press; removing a plugin, a repository, or an account,
//! files, or cache asks twice; every text read from the document is stripped of control and
//! format characters and cut to a size; secret fields live only in [`secret::Secret`]
//! buffers and are never drawn, logged, or placed in screen-reader text.

pub mod form;
mod input;
mod prompt;
pub mod read;
pub mod secret;
mod view;

use form::{FormLine, FormOutcome, FormState};
pub use read::{
    automatic, clean, file_url_of, read, read_updates, with_package_name, Error, Item, Snapshot,
    MAX_TEXT,
};
use read::{
    valid_web_url, CatalogOffer, DestructiveEffect, FormLink, LinkCapture, Proposal,
    UpdatesSnapshot,
};
use serde_json::Value;
use std::time::{Duration, Instant};

/// Whether `offered` is a newer version than `installed`: numbers compared part by part, a missing part as 0.
fn version_newer(offered: &str, installed: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> {
        v.trim_start_matches('v')
            .split(|c: char| !c.is_ascii_digit())
            .filter(|p| !p.is_empty())
            .map(|p| p.parse().unwrap_or(0))
            .collect()
    };
    let (a, b) = (parts(offered), parts(installed));
    (0..a.len().max(b.len()))
        .map(|i| {
            (
                a.get(i).copied().unwrap_or(0),
                b.get(i).copied().unwrap_or(0),
            )
        })
        .find(|(x, y)| x != y)
        .is_some_and(|(x, y)| x > y)
}

/// How long a question must have been on screen before a yes counts.
const ARM: Duration = Duration::from_millis(500);
/// A yes counts only when no other yes came this shortly before it. A held key pauses longest before its first repeat
/// (660 ms by default in X.Org, 600 ms in KDE and sway, up to a second in Windows); after that it repeats fast.
const QUIET: Duration = Duration::from_millis(1200);
/// How long the facade has to prepare a review or inspection.
const REVIEW_WAIT: Duration = Duration::from_secs(10);

/// Which top-level list of `:plugins` is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Installed,
    Catalog,
    Updates,
}

/// A key of the page, independent of the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Tab,
    /// Turn the plugin on, or off when it is on; or activate inside a form/dialog.
    Toggle,
    /// Remove the plugin or repository (asks once more).
    Remove,
    /// Install the selected catalog plugin (`i`).
    Install,
    /// Open or apply updates (`U`).
    Update,
    /// Check for updates (`c`) or copy (`c` on a link/copy field).
    CheckUpdates,
    /// Open plugin settings (`s`).
    Settings,
    /// Open local ZIP installer (`z`).
    Zip,
    /// Open repositories view (`R`).
    Repositories,
    /// Start search (`/`), or add repository (`a` in Repositories).
    Search,
    /// Toggle automatic updates (`A` in Updates), or space in forms.
    Space,
    Char(char),
    Backspace,
    Yes,
    No,
    Esc,
}

/// What the page asks the program to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Nothing,
    Close,
    /// Have the facade prepare the permission review of this plugin.
    Review(String),
    /// Turn it on; the revision is the one the shown review carried.
    Enable {
        id: String,
        revision: String,
    },
    Disable(String),
    Uninstall(String),
    CancelPermissions,
    /// Install or update a native catalog entry.
    InstallNative {
        id: String,
        repository: String,
        permission_revision: Option<String>,
    },
    /// Inspect a compatible catalog entry before installing.
    Prepare {
        repository: String,
        id: String,
    },
    /// Install an inspected compatible plugin with approved domains.
    InstallCompatible {
        domains: Vec<String>,
    },
    /// Install from a local ZIP path (validated and converted to file:// by caller).
    InstallLocal {
        path: String,
        permission_revision: Option<String>,
    },
    /// Grant wildcard network access to an installed plugin after review.
    GrantNetwork {
        id: String,
    },
    /// Open a plugin's settings form.
    OpenSettings {
        id: String,
        page: Option<String>,
    },
    /// Close settings form so Chilpa stops background wait polling.
    CloseSettings,
    /// Submit settings form (caller must read secrets via `Model::with_submission`).
    SubmitSettings {
        id: String,
        action: String,
        fields: Vec<String>,
        revision: Value,
    },
    /// Open a browser sign-in URL (via web sign-in window or system browser, or SSH display).
    OpenSignIn {
        id: String,
        url: String,
        capture: Option<LinkCapture>,
        revision: Value,
    },
    /// Copy text to clipboard / notify user to copy.
    CopyText(String),
    /// Change plugin download access (`plugin` | `settings` | `sidebar`).
    DownloadAccess {
        id: String,
        value: String,
    },
    /// Set plugin export folder from local path.
    ExportFolder {
        id: String,
        path: String,
    },
    /// Restart plugin after an error.
    RestartPlugin(String),
    /// Change integration preference.
    Integration {
        id: String,
        field: &'static str,
        enabled: bool,
    },
    /// Change imported library visibility for compatible plugins.
    LibraryVisibility {
        id: String,
        enabled: bool,
    },
    /// Move plugin sidebar position.
    SidebarPosition {
        id: String,
        position: usize,
    },
    /// Toggle icon tint.
    Tint {
        id: String,
        enabled: bool,
    },
    /// Check for plugin updates now.
    UpdatesCheck,
    /// Apply available plugin updates.
    UpdatesApply,
    /// Toggle automatic plugin updates.
    UpdatesAutomatic(bool),
    /// Add a repository URL.
    AddRepository(String),
    /// Refresh a repository (`native`, `third-party`, or id).
    RefreshRepository(String),
    /// Remove a user-added repository.
    RemoveRepository(String),
    /// Update compatible catalog filter.
    FilterCatalog {
        text: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
enum Step {
    List,
    /// Waiting for the facade's review (no repository) or for the inspection of the plugin of this repository.
    Reviewing(String, Option<String>, Instant),
    /// Waiting for an install/update to produce an approval or complete.
    Installing(String, Instant),
    /// The permissions are shown; yes turns it on or completes update.
    Allow {
        id: String,
        name: String,
        version: String,
        permissions: Vec<String>,
        revision: String,
        complete: bool,
        update: bool,
        local_update: bool,
        path: String,
        repository: String,
        network_only: bool,
    },
    /// Compatible plugin inspection passed; yes installs it.
    ConfirmCompatible(Proposal),
    /// Warning before installing a third-party catalog plugin.
    ConfirmThirdParty(CatalogOffer),
    ConfirmRemove {
        id: String,
        name: String,
    },
    ConfirmDestructive {
        id: String,
        plugin_name: String,
        action_key: String,
        action_label: String,
        effect: DestructiveEffect,
        fields: Vec<String>,
        revision: Value,
        again: bool,
    },
    ZipPrompt {
        input: String,
    },
    ExportPrompt {
        id: String,
        input: String,
    },
    Repositories {
        at: usize,
        adding: bool,
        url: String,
        confirm_remove: Option<(String, String)>,
        confirm_again: bool,
    },
    Settings,
}

/// What the page waits to see in the document before it says a step is done.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Expect {
    On(String),
    Off(String),
    Gone(String),
    Installed(String),
    Updated { id: String, version: String },
}

/// One drawn line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Heading(String),
    Row {
        selected: bool,
        text: String,
        marks: String,
    },
    Note(String),
    /// Settings form line (rendered by `chilpa-chiltuipa-tui-plugins`).
    Form(FormLine),
}

/// A question that gates a step: pinned head, the part that scrolls, pinned foot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub head: Vec<String>,
    pub body: Vec<String>,
    pub foot: String,
}

/// An update row shown on the Updates tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateRow {
    pub id: String,
    pub name: String,
    pub version: String,
    pub repository: String,
    /// `native` or the adapter of a compatible plugin, which is inspected before it is updated.
    pub adapter: String,
    pub phase: String,
    pub description: String,
    pub message: String,
    pub third_party: bool,
}

/// The page.
pub struct Model {
    snapshot: Snapshot,
    updates: UpdatesSnapshot,
    tab: Tab,
    cursor: Option<usize>,
    catalog_cursor: Option<usize>,
    updates_cursor: Option<usize>,
    query: String,
    searching: bool,
    step: Step,
    expect: Option<Expect>,
    answered_approval: Option<String>,
    /// What the page asked for last still waits to be sent to Chilpa.
    held: bool,
    form: Option<FormState>,
    ssh: bool,
    /// What the last step or the facade said; shown under the list.
    pub notice: String,
    /// Whether the plugin centre updates plugins by itself, which it then also does in this program; said beside the count.
    pub automatic: bool,
    seen_error: String,
    room: usize,
    /// Columns the page is drawn in; 0 leaves notes in one line each. Notes are cut into rows here so a line is a row.
    width: usize,
    /// The question as it was drawn last, for the screen reader.
    shown: Option<Question>,
    /// First line of the question's body on screen, whether its last line was seen, and since when it is drawn.
    offset: usize,
    seen_last: bool,
    drawn_since: Option<Instant>,
    /// How far a screen reader has told the question.
    telling: prompt::Telling,
    /// When the last yes came, counted or not.
    last_answer: Option<Instant>,
    arm: Duration,
    quiet: Duration,
}

impl Model {
    pub fn new(snapshot: Snapshot) -> Self {
        let cursor = if snapshot.items.is_empty() {
            None
        } else {
            Some(0)
        };
        let mut model = Model {
            snapshot,
            updates: UpdatesSnapshot::default(),
            tab: Tab::Installed,
            cursor,
            catalog_cursor: None,
            updates_cursor: None,
            query: String::new(),
            searching: false,
            step: Step::List,
            expect: None,
            answered_approval: None,
            held: false,
            form: None,
            ssh: false,
            notice: String::new(),
            automatic: false,
            seen_error: String::new(),
            room: 10,
            width: 0,
            shown: None,
            offset: 0,
            seen_last: false,
            drawn_since: None,
            telling: prompt::Telling::default(),
            last_answer: None,
            arm: ARM,
            quiet: QUIET,
        };
        model.catalog_cursor = if model.filtered_catalog().is_empty() {
            None
        } else {
            Some(0)
        };
        let err = model.snapshot.error.clone();
        model.take_error(&err);
        model
    }

    /// Records whether the session runs over SSH (where local browser windows cannot open).
    /// Tells the page how many columns it is drawn in, so that `lines` hands out one line per terminal row.
    pub fn set_width(&mut self, width: usize) {
        self.width = width;
    }

    pub fn set_ssh(&mut self, ssh: bool) {
        self.ssh = ssh;
    }

    /// For tests: how long a question must be on screen before a yes counts.
    pub fn set_arm(&mut self, arm: Duration) {
        self.arm = arm;
        self.quiet = arm;
    }

    pub fn tab(&self) -> Tab {
        self.tab
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn searching(&self) -> bool {
        self.searching
    }

    pub fn in_settings(&self) -> bool {
        matches!(
            self.step,
            Step::Settings | Step::ConfirmDestructive { .. } | Step::ExportPrompt { .. }
        )
    }

    /// True while the repositories view is open.
    pub fn in_repositories(&self) -> bool {
        matches!(self.step, Step::Repositories { .. })
    }

    /// True while the ZIP path prompt is open.
    pub fn zip_prompt(&self) -> bool {
        matches!(self.step, Step::ZipPrompt { .. })
    }

    /// True while the page is waiting for Chilpa to finish an install.
    pub fn installing(&self) -> bool {
        matches!(self.step, Step::Installing(..))
    }

    /// True while the page waits for a review, an inspection or an install it asked for.
    pub fn waiting(&self) -> bool {
        matches!(self.step, Step::Reviewing(..) | Step::Installing(..))
    }

    /// Whether what the page asked for still waits to be sent. Until it is sent, no answer can come and none is
    /// missed; the time Chilpa has for its answer starts when it is.
    pub fn set_held(&mut self, held: bool) {
        if self.held && !held {
            if let Step::Reviewing(_, _, since) | Step::Installing(_, since) = &mut self.step {
                *since = Instant::now();
            }
        }
        self.held = held;
    }

    pub fn held(&self) -> bool {
        self.held
    }

    /// Enter Installing after a local ZIP path became a `file://` URL.
    pub fn begin_local_install(&mut self) {
        self.step = Step::Installing(String::new(), Instant::now());
        self.notice = chilpa_i18n::t("Checking ZIP package…");
    }

    pub fn web_sign_in_available(&self) -> bool {
        self.snapshot.web_sign_in
    }

    /// True once the plugin centre has published an initial snapshot (repositories or items populated).
    pub fn has_loaded(&self) -> bool {
        !self.snapshot.native_repository.is_empty()
            || !self.snapshot.items.is_empty()
            || !self.snapshot.native_catalog.is_empty()
    }

    /// Whether a text input is currently taking characters (search, ZIP path, repo URL, export path, or a text/secret/number form field).
    pub fn typing(&self) -> bool {
        if self.searching {
            return true;
        }
        match &self.step {
            Step::ZipPrompt { .. } | Step::ExportPrompt { .. } => true,
            Step::Repositories { adding, .. } => *adding,
            Step::Settings => self.form.as_ref().is_some_and(|f| {
                let item = self.snapshot.items.iter().find(|i| i.id == f.id);
                f.typing(item, !self.snapshot.error.is_empty())
            }),
            _ => false,
        }
    }

    /// Whether a foreground command is running on the plugin centre.
    /// Also true while a native plugin loads or submits its form: that runs off to the side and the plugin centre is not busy then.
    pub fn busy(&self) -> bool {
        self.snapshot.busy || self.snapshot.settings_loading_id.is_some()
    }

    /// Returns `(plugin_id, interval_ms)` when settings is open and Chilpa asks for quiet background polling.
    pub fn settings_wait(&self) -> Option<(&str, u64)> {
        if !matches!(self.step, Step::Settings) {
            return None;
        }
        let form = self.form.as_ref()?;
        if form.loading || form.wait_over {
            return None;
        }
        form.wait_every_ms.map(|ms| (form.id.as_str(), ms))
    }

    /// Serializes a settings submission and immediately wipes all typed secrets.
    pub fn with_submission<R>(
        &mut self,
        action: &str,
        fields: &[String],
        revision: &Value,
        f: impl FnOnce(&str, &str) -> R,
    ) -> Option<R> {
        self.form
            .as_mut()
            .map(|form| form.with_submission(action, fields, revision, f))
    }

    /// Drops all typed secrets (used on typed-ahead bursts or closing).
    pub fn wipe_secrets(&mut self) {
        if let Some(form) = &mut self.form {
            form.wipe_secrets();
        }
    }

    /// An error the plugin centre reports now and did not before; true when there is one.
    fn take_error(&mut self, error: &str) -> bool {
        let fresh = !error.is_empty() && error != self.seen_error;
        self.seen_error = error.to_string();
        if fresh {
            self.notice = with_package_name(error);
            self.expect = None;
        }
        fresh
    }

    pub fn count(&self) -> usize {
        self.snapshot.items.len()
    }

    pub fn current(&self) -> Option<&Item> {
        self.cursor.and_then(|at| self.snapshot.items.get(at))
    }

    /// Whether a question (permissions, removal, warning, confirmation) is open or being prepared.
    pub fn asking(&self) -> bool {
        matches!(
            self.step,
            Step::Reviewing(..)
                | Step::Installing(..)
                | Step::Allow { .. }
                | Step::ConfirmCompatible(..)
                | Step::ConfirmThirdParty(..)
                | Step::ConfirmRemove { .. }
                | Step::ConfirmDestructive { .. }
                | Step::Repositories {
                    confirm_remove: Some(_),
                    ..
                }
        )
    }

    /// Whether the permissions are on screen and a yes can turn the plugin on or update it.
    pub fn allowing(&self) -> bool {
        matches!(self.step, Step::Allow { .. } | Step::ConfirmCompatible(..))
    }

    fn reset_question(&mut self) {
        self.offset = 0;
        self.seen_last = false;
        self.drawn_since = None;
        self.telling.restart();
    }

    /// System requirements missing before install, always naming the missing package (`bubblewrap`, `chilpa-web-sign-in`).
    pub fn system_warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.snapshot.process_available && !self.snapshot.process_reason.is_empty() {
            out.push(with_package_name(&self.snapshot.process_reason));
        }
        if !self.snapshot.compatibility_available
            && !self.snapshot.compatibility_reason.is_empty()
            && !self.snapshot.repositories.is_empty()
        {
            out.push(with_package_name(&self.snapshot.compatibility_reason));
        }
        if !self.snapshot.web_sign_in {
            out.push(chilpa_i18n::t(
                "No sign-in web engine (chilpa-web-sign-in): browser sign-in opens your browser or shows an address to copy.",
            ));
        }
        out
    }

    pub fn filtered_catalog(&self) -> Vec<CatalogOffer> {
        let q = self.query.trim().to_lowercase();
        let matches_q = |o: &CatalogOffer| {
            q.is_empty()
                || o.name.to_lowercase().contains(&q)
                || o.author.to_lowercase().contains(&q)
                || o.description.to_lowercase().contains(&q)
                || o.id.to_lowercase().contains(&q)
                || o.category.to_lowercase().contains(&q)
        };
        let mut out: Vec<CatalogOffer> = self
            .snapshot
            .native_catalog
            .iter()
            .filter(|o| matches_q(o))
            .cloned()
            .collect();
        out.extend(
            self.snapshot
                .compatible_catalog
                .iter()
                .filter(|o| matches_q(o))
                .cloned(),
        );
        out
    }

    pub fn update_rows(&self) -> Vec<UpdateRow> {
        let mut out = Vec::new();
        for n in &self.updates.items {
            if n.phase == "new" {
                continue;
            }
            // Updated by hand since the check: the plugin is at that version or past it.
            if n.phase != "updated"
                && self
                    .snapshot
                    .items
                    .iter()
                    .find(|i| i.id == n.id)
                    .is_some_and(|i| !version_newer(&n.version, &i.version))
            {
                continue;
            }
            let desc = self
                .snapshot
                .native_catalog
                .iter()
                .find(|c| c.id == n.id)
                .map(|c| c.description.clone())
                .unwrap_or_default();
            out.push(UpdateRow {
                id: n.id.clone(),
                name: n.name.clone(),
                version: n.version.clone(),
                repository: n.repository.clone(),
                adapter: n.adapter.clone(),
                phase: n.phase.clone(),
                description: desc,
                message: n.message.clone(),
                third_party: n.third_party,
            });
        }
        for c in self.snapshot.native_catalog.iter().filter(|c| c.update) {
            if !out.iter().any(|u| u.id == c.id) {
                out.push(UpdateRow {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    version: c.version.clone(),
                    repository: c.repository_id.clone(),
                    adapter: c.adapter.clone(),
                    phase: "available".into(),
                    description: c.description.clone(),
                    message: String::new(),
                    third_party: c.third_party,
                });
            }
        }
        out
    }

    pub fn update_notifications(&mut self, updates: UpdatesSnapshot) {
        self.automatic = updates.automatic;
        if !updates.error.is_empty() && self.tab == Tab::Updates {
            self.notice = updates.error.clone();
        }
        self.updates = updates;
        let count = self.update_rows().len();
        self.updates_cursor = if count == 0 {
            None
        } else {
            Some(self.updates_cursor.unwrap_or(0).min(count - 1))
        };
    }

    /// The facade answered again: the cursor stays on the same plugin, reviews/proposals/forms open, and steps complete.
    pub fn update(&mut self, snapshot: Snapshot) {
        let keep = self.current().map(|i| i.id.clone());
        let was = self.cursor.unwrap_or(0);
        let cat_keep = self.current_catalog().map(|c| c.id);
        let cat_was = self.catalog_cursor.unwrap_or(0);
        let err = snapshot.error.clone();
        self.snapshot = snapshot;
        let at = keep
            .as_ref()
            .and_then(|id| self.snapshot.items.iter().position(|i| i.id == *id));
        self.cursor = at.or(if self.snapshot.items.is_empty() {
            None
        } else {
            Some(was.min(self.snapshot.items.len() - 1))
        });

        let cat = self.filtered_catalog();
        self.catalog_cursor = cat_keep
            .as_ref()
            .and_then(|id| cat.iter().position(|c| c.id == *id))
            .or(if cat.is_empty() {
                None
            } else {
                Some(cat_was.min(cat.len() - 1))
            });
        let upd_len = self.update_rows().len();
        self.updates_cursor = if upd_len == 0 {
            None
        } else {
            Some(self.updates_cursor.unwrap_or(0).min(upd_len - 1))
        };

        let failed = self.take_error(&err);
        if let Some(expect) = self.expect.clone() {
            let (id, done) = match &expect {
                Expect::On(id) => (
                    id.as_str(),
                    self.snapshot.items.iter().any(|i| i.id == *id && i.enabled),
                ),
                Expect::Off(id) => (
                    id.as_str(),
                    self.snapshot
                        .items
                        .iter()
                        .any(|i| i.id == *id && !i.enabled),
                ),
                Expect::Gone(id) => (
                    id.as_str(),
                    !self.snapshot.items.iter().any(|i| i.id == *id),
                ),
                Expect::Installed(id) => {
                    (id.as_str(), self.snapshot.items.iter().any(|i| i.id == *id))
                }
                Expect::Updated { id, version } => (
                    id.as_str(),
                    self.snapshot
                        .items
                        .iter()
                        .any(|i| i.id == *id && i.version == *version)
                        || (!self.snapshot.busy
                            && self.snapshot.error.is_empty()
                            && !self.update_rows().iter().any(|u| u.id == *id)),
                ),
            };
            if done {
                let name = self.name_of(id);
                self.notice = match &expect {
                    Expect::On(_) => chilpa_i18n::t_args("{} is on.", &[&name]),
                    Expect::Off(_) => chilpa_i18n::t_args("{} is off.", &[&name]),
                    Expect::Gone(_) => chilpa_i18n::t("The plugin was removed."),
                    Expect::Installed(_) => chilpa_i18n::t_args("{} is installed.", &[&name]),
                    Expect::Updated { version, .. } => {
                        chilpa_i18n::t_args("{} updated to {}.", &[&name, version])
                    }
                };
                self.expect = None;
            }
        } else if keep.is_some() && at.is_none() && self.tab == Tab::Installed {
            self.notice = chilpa_i18n::t("The plugin you were on is gone.");
        }
        if keep.is_some()
            && at.is_none()
            && matches!(
                self.step,
                Step::ConfirmRemove { .. }
                    | Step::Settings
                    | Step::ConfirmDestructive { .. }
                    | Step::ExportPrompt { .. }
            )
        {
            self.step = Step::List;
            self.form = None;
        }

        // What Chilpa answers or refuses while the page's own request still waits belongs to an earlier command.
        let own_waits = self.held && self.waiting();
        let failed = failed && !own_waits;

        // Open permission review if we asked for one or an install/update produced one.
        if !failed && !own_waits {
            if let Some(approval) = self.snapshot.approval.clone() {
                let fresh = self.answered_approval.as_deref() != Some(approval.revision.as_str());
                let should_open = match &self.step {
                    Step::Reviewing(want, None, _) => *want == approval.id,
                    // The id in a ZIP is not known before: only the answer at the end of the work is surely about it.
                    Step::Installing(want, _) => (want.is_empty() && !self.snapshot.busy) || *want == approval.id,
                    Step::List => fresh && (approval.update || approval.local_update),
                    _ => false,
                };
                if should_open {
                    self.answered_approval = None;
                    let name = if approval.name.is_empty() {
                        self.name_of(&approval.id)
                    } else {
                        approval.name.clone()
                    };
                    self.reset_question();
                    self.expect = None;
                    self.step = Step::Allow {
                        id: approval.id,
                        name,
                        version: approval.version,
                        permissions: approval.permissions,
                        revision: approval.revision,
                        complete: approval.complete,
                        update: approval.update,
                        local_update: approval.local_update,
                        path: approval.path,
                        repository: approval.repository,
                        network_only: false,
                    };
                    self.notice.clear();
                    return;
                }
            }
        }
        if self.snapshot.approval.is_none() {
            self.answered_approval = None;
        }

        // While the plugin centre inspects, the document still holds the proposal of the time before.
        let proposal = self.snapshot.proposal.clone().filter(|_| !self.snapshot.busy && !own_waits);
        if let Step::Reviewing(want, repository, _) = self.step.clone() {
            if let Some(proposal) = proposal.filter(|p| {
                (p.catalog_id == want || p.id == want) && Some(&p.repository_id) == repository.as_ref()
            }) {
                self.reset_question();
                self.step = Step::ConfirmCompatible(proposal);
                self.notice.clear();
            } else if failed {
                self.step = Step::List;
            }
        } else if let (Step::ConfirmCompatible(shown), false) = (&self.step, self.snapshot.busy) {
            // A yes installs what the plugin centre holds now, so the question is always about that.
            match proposal {
                Some(p) if p == *shown => {}
                Some(p) if (&p.catalog_id, &p.repository_id) == (&shown.catalog_id, &shown.repository_id) => {
                    self.reset_question();
                    self.step = Step::ConfirmCompatible(p);
                }
                _ => {
                    self.step = Step::List;
                    self.notice = chilpa_i18n::t("The plugin was not installed.");
                }
            }
        } else if let Step::Installing(..) = self.step {
            if failed || (!own_waits && !self.snapshot.busy && self.snapshot.approval.is_none()) {
                self.step = Step::List;
            }
        }

        if matches!(self.step, Step::Settings) {
            if let Some(form_state) = &mut self.form {
                let matching_form =
                    if self.snapshot.settings_id.as_deref() == Some(form_state.id.as_str()) {
                        self.snapshot.form.clone()
                    } else {
                        None
                    };
                let loading =
                    self.snapshot.settings_loading_id.as_deref() == Some(form_state.id.as_str());
                let wait = self.snapshot.wait.as_ref().map(|w| (w.every_ms, w.over));
                let settled = self.snapshot.settled.as_ref().map(|s| s.number);
                if form_state.update(matching_form, loading, wait, settled) {
                    self.notice = chilpa_i18n::t("Sign-in finished.");
                }
            }
        }
    }

    fn current_catalog(&self) -> Option<CatalogOffer> {
        let list = self.filtered_catalog();
        self.catalog_cursor.and_then(|at| list.into_iter().nth(at))
    }

    fn name_of(&self, id: &str) -> String {
        self.snapshot
            .items
            .iter()
            .find(|i| i.id == id)
            .map(|i| i.name.clone())
            .or_else(|| {
                self.snapshot
                    .native_catalog
                    .iter()
                    .find(|c| c.id == id)
                    .map(|c| c.name.clone())
            })
            .unwrap_or_else(|| id.to_string())
    }

    /// Time passes: a review the facade does not prepare in time is given up. True when something drawn changed.
    pub fn tick(&mut self) -> bool {
        // While the request waits or Chilpa is at work the step stays: the question that follows must find it.
        if self.held || self.snapshot.busy {
            return false;
        }
        match &self.step {
            Step::Reviewing(_, _, since) if since.elapsed() > REVIEW_WAIT => {
                self.step = Step::List;
                self.notice = chilpa_i18n::t("Chilpa did not answer. The plugin stays off.");
                true
            }
            Step::Installing(_, since) if since.elapsed() > Duration::from_secs(30) => {
                self.step = Step::List;
                self.notice = chilpa_i18n::t("Chilpa did not answer.");
                true
            }
            _ => false,
        }
    }

    fn scroll(&mut self, input: Input) {
        let jump = self.room.max(1);
        self.telling.go(input);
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

    /// Whether the question was shown to its last line (told to its end, with a screen reader) and has been on screen long enough for a yes to be meant.
    fn armed(&mut self) -> bool {
        let quiet = self.last_answer.is_none_or(|at| at.elapsed() >= self.quiet);
        self.last_answer = Some(Instant::now());
        quiet
            && if self.telling.on { self.telling.all() } else { self.seen_last }
            && self
                .drawn_since
                .is_some_and(|since| since.elapsed() >= self.arm)
    }

    /// Pasted text into the active text input (search, ZIP path, repo URL, export path, or form field).
    pub fn paste(&mut self, text: &str) {
        for c in text
            .trim_start_matches(['\r', '\n'])
            .chars()
            .take_while(|c| !matches!(c, '\r' | '\n'))
        {
            self.input(Input::Char(c));
        }
    }

    pub fn input(&mut self, input: Input) -> Request {
        match self.step.clone() {
            Step::Allow {
                id,
                version,
                revision,
                complete,
                update,
                local_update,
                path,
                repository,
                network_only,
                ..
            } => {
                match input {
                    Input::Yes if !complete => {
                        self.notice = chilpa_i18n::t(
                            "Chilpa lists more than can be shown. The plugin stays off.",
                        )
                    }
                    Input::Yes if self.armed() => {
                        self.step = Step::List;
                        self.answered_approval = Some(revision.clone());
                        if network_only {
                            self.notice =
                                chilpa_i18n::t("Waiting for Chilpa to grant network access.");
                            return Request::GrantNetwork { id };
                        }
                        if local_update {
                            self.expect = Some(Expect::Updated { id, version });
                            self.notice =
                                chilpa_i18n::t("Waiting for Chilpa to update the plugin.");
                            return Request::InstallLocal {
                                path,
                                permission_revision: Some(revision),
                            };
                        }
                        if update {
                            self.expect = Some(Expect::Updated {
                                id: id.clone(),
                                version,
                            });
                            self.notice =
                                chilpa_i18n::t("Waiting for Chilpa to update the plugin.");
                            return Request::InstallNative {
                                id,
                                repository,
                                permission_revision: Some(revision),
                            };
                        }
                        self.expect = Some(Expect::On(id.clone()));
                        self.notice = chilpa_i18n::t("Waiting for Chilpa to turn the plugin on.");
                        return Request::Enable { id, revision };
                    }
                    Input::Yes => {
                        self.notice =
                            chilpa_i18n::t("Read all of what it asks first: Down scrolls.")
                    }
                    Input::No | Input::Esc => {
                        self.step = Step::List;
                        self.answered_approval = Some(revision);
                        self.notice = chilpa_i18n::t("The plugin stays off.");
                        return Request::CancelPermissions;
                    }
                    other => self.scroll(other),
                }
                return Request::Nothing;
            }
            Step::ConfirmCompatible(proposal) => {
                match input {
                    Input::Yes if !proposal.complete => {
                        self.notice = chilpa_i18n::t(
                            "Chilpa lists more than can be shown. The plugin was not installed.",
                        );
                    }
                    Input::Yes if self.armed() => {
                        self.step = Step::List;
                        self.expect = Some(Expect::Installed(proposal.id));
                        self.notice = chilpa_i18n::t("Waiting for Chilpa to install the plugin.");
                        return Request::InstallCompatible {
                            domains: proposal.domains,
                        };
                    }
                    Input::Yes => {
                        self.notice =
                            chilpa_i18n::t("Read all of what it asks first: Down scrolls.")
                    }
                    Input::No | Input::Esc => {
                        self.step = Step::List;
                        self.notice = chilpa_i18n::t("The plugin was not installed.");
                    }
                    other => self.scroll(other),
                }
                return Request::Nothing;
            }
            Step::ConfirmThirdParty(entry) => {
                match input {
                    Input::Yes if self.armed() => {
                        self.step = Step::Installing(entry.id.clone(), Instant::now());
                        self.notice = chilpa_i18n::t_args("Installing {}…", &[&entry.name]);
                        return Request::InstallNative {
                            id: entry.id,
                            repository: entry.repository_id,
                            permission_revision: None,
                        };
                    }
                    Input::Yes => self.notice = chilpa_i18n::t("Read the warning first."),
                    Input::No | Input::Esc => {
                        self.step = Step::List;
                        self.notice = chilpa_i18n::t("The plugin was not installed.");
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
                    other => self.scroll(other),
                }
                return Request::Nothing;
            }
            Step::ConfirmDestructive {
                id,
                plugin_name,
                action_key,
                action_label,
                effect,
                fields,
                revision,
                again,
            } => {
                match input {
                    Input::Yes if self.armed() => {
                        if form::needs_second_confirmation(effect) && !again {
                            self.reset_question();
                            self.step = Step::ConfirmDestructive {
                                id,
                                plugin_name,
                                action_key,
                                action_label,
                                effect,
                                fields,
                                revision,
                                again: true,
                            };
                            self.notice = chilpa_i18n::t("Confirm again: this cannot be undone.");
                            return Request::Nothing;
                        }
                        self.step = Step::Settings;
                        self.notice = chilpa_i18n::t("Sending…");
                        return Request::SubmitSettings {
                            id,
                            action: action_key,
                            fields,
                            revision,
                        };
                    }
                    Input::Yes => self.notice = chilpa_i18n::t("Read the warning first."),
                    Input::No | Input::Esc => {
                        self.step = Step::Settings;
                        self.notice = chilpa_i18n::t("Cancelled.");
                    }
                    other => self.scroll(other),
                }
                return Request::Nothing;
            }
            Step::Reviewing(..) | Step::Installing(..) => {
                if matches!(input, Input::Esc | Input::No) {
                    self.step = Step::List;
                    self.notice = chilpa_i18n::t("Cancelled.");
                }
                return Request::Nothing;
            }
            Step::ZipPrompt { input: mut path } => {
                match input {
                    Input::Esc => {
                        self.step = Step::List;
                        self.notice.clear();
                    }
                    Input::Toggle => {
                        let trimmed = path.trim().to_string();
                        if trimmed.is_empty() {
                            self.notice =
                                chilpa_i18n::t("Enter a path to a local plugin ZIP file.");
                            self.step = Step::ZipPrompt { input: path };
                        } else {
                            self.step = Step::ZipPrompt { input: path };
                            return Request::InstallLocal {
                                path: trimmed,
                                permission_revision: None,
                            };
                        }
                    }
                    Input::Backspace => {
                        path.pop();
                        self.step = Step::ZipPrompt { input: path };
                    }
                    Input::Char(c) if !c.is_control() && path.len() < 1024 => {
                        path.push(c);
                        self.step = Step::ZipPrompt { input: path };
                    }
                    _ => self.step = Step::ZipPrompt { input: path },
                }
                return Request::Nothing;
            }
            Step::ExportPrompt {
                id,
                input: mut path,
            } => {
                match input {
                    Input::Esc => {
                        self.step = Step::Settings;
                        self.notice.clear();
                    }
                    Input::Toggle => {
                        let trimmed = path.trim().to_string();
                        self.step = Step::Settings;
                        if !trimmed.is_empty() {
                            return Request::ExportFolder { id, path: trimmed };
                        }
                    }
                    Input::Backspace => {
                        path.pop();
                        self.step = Step::ExportPrompt { id, input: path };
                    }
                    Input::Char(c) if !c.is_control() && path.len() < 1024 => {
                        path.push(c);
                        self.step = Step::ExportPrompt { id, input: path };
                    }
                    _ => self.step = Step::ExportPrompt { id, input: path },
                }
                return Request::Nothing;
            }
            Step::Repositories { .. } => return self.repositories_input(input),
            Step::Settings => return self.settings_input(input),
            Step::List => {}
        }

        if self.searching {
            return self.search_input(input);
        }

        match input {
            Input::Esc if self.tab == Tab::Catalog && !self.query.is_empty() => {
                self.query.clear();
                self.reset_catalog_cursor();
                return Request::FilterCatalog {
                    text: String::new(),
                };
            }
            Input::Esc => return Request::Close,
            Input::Tab | Input::Right => {
                self.tab = match self.tab {
                    Tab::Installed => Tab::Catalog,
                    Tab::Catalog => Tab::Updates,
                    Tab::Updates => Tab::Installed,
                };
                self.notice.clear();
                return Request::Nothing;
            }
            Input::Left => {
                self.tab = match self.tab {
                    Tab::Installed => Tab::Updates,
                    Tab::Catalog => Tab::Installed,
                    Tab::Updates => Tab::Catalog,
                };
                self.notice.clear();
                return Request::Nothing;
            }
            Input::Char('1') => {
                self.tab = Tab::Installed;
                self.notice.clear();
                return Request::Nothing;
            }
            Input::Char('2') => {
                self.tab = Tab::Catalog;
                self.notice.clear();
                return Request::Nothing;
            }
            Input::Char('3') => {
                self.tab = Tab::Updates;
                self.notice.clear();
                return Request::Nothing;
            }
            Input::Search => {
                self.tab = Tab::Catalog;
                self.searching = true;
                self.notice.clear();
                return Request::Nothing;
            }
            Input::Zip => {
                self.step = Step::ZipPrompt {
                    input: String::new(),
                };
                self.notice.clear();
                return Request::Nothing;
            }
            Input::Repositories => {
                self.step = Step::Repositories {
                    at: 0,
                    adding: false,
                    url: String::new(),
                    confirm_remove: None,
                    confirm_again: false,
                };
                self.notice.clear();
                return Request::Nothing;
            }
            Input::CheckUpdates => {
                self.notice = chilpa_i18n::t("Checking for plugin updates…");
                return Request::UpdatesCheck;
            }
            Input::Space if self.tab == Tab::Updates => {
                return Request::UpdatesAutomatic(!self.automatic);
            }
            Input::Update => {
                return self.apply_update_input();
            }
            _ => {}
        }

        match self.tab {
            Tab::Installed => self.installed_input(input),
            Tab::Catalog => self.catalog_input(input),
            Tab::Updates => self.updates_input(input),
        }
    }
}

#[cfg(test)]
mod tests;
