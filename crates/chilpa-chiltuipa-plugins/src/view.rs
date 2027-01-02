//! View projection for the plugins page: summary, headers, context hints,
//! screen-reader detail, permission questions, and list lines.

use crate::form::{destructive_message, FormLine};
use crate::{with_package_name, Line, Model, Question, Step, Tab};
use std::time::Instant;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// One rendered line of the right detail pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DetailLine {
    Title(String),
    Heading(String),
    Text(String),
    Dim(String),
    Blank,
}

impl Model {
    /// The first line of the page: how many plugins and how many are on, plus catalog/update counts.
    pub fn summary(&self) -> String {
        let on = self
            .snapshot
            .items
            .iter()
            .filter(|i| i.enabled)
            .count()
            .to_string();
        let unread = !self.snapshot.listed && self.count() == 0;
        let count = chilpa_chiltuipa_lang::t_args("{} installed, {} on", &[&self.count().to_string(), &on]);
        let avail = self.snapshot.native_catalog.len() + self.snapshot.compatible_catalog.len();
        let updates = self
            .update_rows()
            .iter()
            .filter(|r| r.phase != "updated")
            .count();
        // Nobody is told of "0 installed" before there is a list to count.
        let mut parts = if unread { Vec::new() } else { vec![count] };
        if self.automatic {
            parts.push(chilpa_chiltuipa_lang::t("Automatic updates are on, here too"));
        }
        if avail > 0 {
            parts.push(chilpa_chiltuipa_lang::t_args("{} available", &[&avail.to_string()]));
        }
        if updates > 0 {
            parts.push(chilpa_chiltuipa_lang::t_args("{} updates", &[&updates.to_string()]));
        }
        parts.join(" · ")
    }

    /// The plugin centre has given neither its list nor an error yet, so what is empty is still being read.
    pub(crate) fn unread(&self) -> bool {
        !self.snapshot.listed && self.snapshot.error.is_empty()
    }

    /// What stands in place of the installed plugins when there is none to show.
    fn no_plugin(&self) -> String {
        if self.unread() { chilpa_chiltuipa_lang::t("Loading…") } else { chilpa_chiltuipa_lang::t("No plugin is installed.") }
    }

    /// The same for the catalog.
    fn no_offer(&self) -> String {
        if self.unread() {
            chilpa_chiltuipa_lang::t("Reading the catalog…")
        } else if self.query.is_empty() {
            chilpa_chiltuipa_lang::t("No plugins in catalog.")
        } else {
            chilpa_chiltuipa_lang::t("No matching plugins")
        }
    }

    /// The same for the updates, which are found in the catalog.
    pub(crate) fn no_update(&self) -> String {
        if self.unread() { chilpa_chiltuipa_lang::t("Reading the catalog…") } else { chilpa_chiltuipa_lang::t("No plugin updates available.") }
    }

    /// The title shown in the page header for the current sub-view.
    pub fn header_title(&self) -> String {
        match &self.step {
            Step::Settings => self.form.as_ref().map_or_else(
                || chilpa_chiltuipa_lang::t("Plugin Settings"),
                |f| format!("{} — {}", chilpa_chiltuipa_lang::t("Plugins"), f.name),
            ),
            Step::Repositories { .. } => chilpa_chiltuipa_lang::t("Plugin Repositories"),
            Step::ZipPrompt { .. } => chilpa_chiltuipa_lang::t("Install plugin from ZIP"),
            _ => chilpa_chiltuipa_lang::t("Plugins"),
        }
    }

    /// What stands in the place of a list that has nothing in it yet, while the plugins are being read: the name of the
    /// list and that it loads. `None` where the page has something else to show: a row, a prompt, a question or a search.
    pub fn loading_line(&self) -> Option<String> {
        if !self.in_list_view() || self.asking() || self.searching {
            return None;
        }
        let (name, empty) = match self.tab {
            Tab::Installed => (chilpa_chiltuipa_lang::t("Plugins"), self.count() == 0),
            Tab::Catalog => (chilpa_chiltuipa_lang::t("Catalog"), self.filtered_catalog().is_empty()),
            Tab::Updates => (chilpa_chiltuipa_lang::t("Updates"), self.update_rows().is_empty()),
        };
        empty.then(|| format!("{name}: {}", chilpa_chiltuipa_lang::t("Loading…")))
    }

    /// Context hints for the bottom keyline.
    pub fn keys_hint(&self) -> String {
        if self.allowing() {
            return chilpa_chiltuipa_lang::t("↓ scroll · y yes · n or Esc no");
        }
        if self.asking() {
            return chilpa_chiltuipa_lang::t("y yes · n or Esc no");
        }
        match &self.step {
            Step::ZipPrompt { .. } => {
                chilpa_chiltuipa_lang::t("type path · Enter install · Esc cancel")
            }
            Step::ExportPrompt { .. } => {
                chilpa_chiltuipa_lang::t("type · Enter save · Esc cancel")
            }
            Step::Repositories { adding: true, .. } => chilpa_chiltuipa_lang::t("type URL · Enter add · Esc cancel"),
            Step::Repositories { .. } => chilpa_chiltuipa_lang::t("↑↓ move · a add · r refresh · u remove · Esc back"),
            Step::Settings => chilpa_chiltuipa_lang::t("↑↓ move · Tab section · Enter activate · c copy or refresh · Esc back"),
            Step::List if self.searching => chilpa_chiltuipa_lang::t("type to search · Enter keep · Esc clear"),
            Step::List if self.in_narrow_right() => match self.tab {
                Tab::Installed => chilpa_chiltuipa_lang::t("↑↓ scroll · e turn on or off · s settings · u remove · Esc back"),
                Tab::Catalog => chilpa_chiltuipa_lang::t("↑↓ scroll · i install · / search · Esc back"),
                Tab::Updates => chilpa_chiltuipa_lang::t("↑↓ scroll · U install updates · c check · Space automatic · Esc back"),
            },
            Step::List if self.narrow() => match self.tab {
                Tab::Installed => chilpa_chiltuipa_lang::t("↑↓ move · Tab · Enter info · e · s · u · z · R · Esc close"),
                Tab::Catalog => chilpa_chiltuipa_lang::t("↑↓ move · Tab Installed/Updates · Enter details · i install · / search · z ZIP · R repos · Esc close"),
                Tab::Updates => chilpa_chiltuipa_lang::t("↑↓ move · Tab Installed/Catalog · Enter details · U install updates · c check · Space automatic · Esc close"),
            },
            Step::List => match self.tab {
                Tab::Installed => {
                    // The words where they fit beside the quit hint the program adds, the bare letters where they do not.
                    let words = chilpa_chiltuipa_lang::t("↑↓ move · Tab Catalog/Updates · Enter turn on or off · s settings · u remove · z ZIP · R repos · Esc close");
                    if text_width(&words) + QUIT_ROOM <= self.width {
                        words
                    } else {
                        chilpa_chiltuipa_lang::t("↑↓ move · Tab · Enter on/off · s · u · z · R · Esc close")
                    }
                }
                Tab::Catalog => chilpa_chiltuipa_lang::t("↑↓ move · Tab Installed/Updates · i install · / search · z ZIP · R repos · Esc close"),
                Tab::Updates => chilpa_chiltuipa_lang::t("↑↓ move · Tab Installed/Catalog · U install updates · c check · Space automatic · Esc close"),
            },
            _ => chilpa_chiltuipa_lang::t("Esc cancel"),
        }
    }

    /// Screen-reader extra detail for the selected item when not on Installed.
    pub fn reader_detail(&self) -> Option<String> {
        match &self.step {
            Step::Settings => {
                let form = self.form.as_ref()?;
                let item = self.snapshot.items.iter().find(|i| i.id == form.id);
                form.reader_detail(item, !self.snapshot.error.is_empty())
            }
            Step::List if self.tab == Tab::Installed => {
                let item = self.current()?;
                let mut parts = Vec::new();
                if !item.author.is_empty() {
                    parts.push(chilpa_chiltuipa_lang::t_args("Author: {}", &[&item.author]));
                }
                if !item.description.is_empty() {
                    parts.push(item.description.clone());
                }
                if !item.unavailable.is_empty() {
                    parts.push(with_package_name(&item.unavailable));
                } else if !item.problem.is_empty() {
                    parts.push(with_package_name(&item.problem));
                }
                if item.third_party {
                    let tag = if item.third_party_by.is_empty() {
                        chilpa_chiltuipa_lang::t("Third-party")
                    } else {
                        chilpa_chiltuipa_lang::t_args("Third-party by {}", &[&item.third_party_by])
                    };
                    parts.push(tag);
                }
                if !item.permissions.is_empty() {
                    parts.push(format!(
                        "{} {}",
                        chilpa_chiltuipa_lang::t("It asks to be allowed to:"),
                        item.permissions.join(", ")
                    ));
                }
                (!parts.is_empty()).then(|| parts.join(" "))
            }
            Step::List if self.tab == Tab::Catalog => {
                let entry = self.current_catalog()?;
                let mut parts = Vec::new();
                if !entry.author.is_empty() {
                    parts.push(chilpa_chiltuipa_lang::t_args("Author: {}", &[&entry.author]));
                }
                if !entry.description.is_empty() {
                    parts.push(entry.description.clone());
                }
                if !entry.unavailable.is_empty() {
                    parts.push(with_package_name(&entry.unavailable));
                } else if !entry.problem.is_empty() {
                    parts.push(with_package_name(&entry.problem));
                } else {
                    parts.push(chilpa_chiltuipa_lang::t("Runs on this system."));
                }
                if let Some(repo) = self.added_repository(&entry) {
                    parts.push(repo_name(repo).to_string());
                }
                if entry.third_party {
                    parts.push(chilpa_chiltuipa_lang::t("Third-party plugin, not part of chiltuipa."));
                }
                Some(parts.join(" "))
            }
            Step::List if self.tab == Tab::Updates => {
                let row = self
                    .updates_cursor
                    .and_then(|at| self.update_rows().into_iter().nth(at))?;
                let mut parts = Vec::new();
                if !row.author.is_empty() {
                    parts.push(chilpa_chiltuipa_lang::t_args("Author: {}", &[&row.author]));
                }
                if !row.version.is_empty() {
                    parts.push(chilpa_chiltuipa_lang::t_args("Version: {}", &[&row.version]));
                }
                parts.push(update_phase_text(&row.phase));
                if !row.description.is_empty() {
                    parts.push(row.description);
                }
                if !row.message.is_empty() {
                    parts.push(row.message);
                }
                if row.third_party {
                    parts.push(chilpa_chiltuipa_lang::t("Third-party plugin, not part of chiltuipa."));
                }
                if let Some(inst) = self.snapshot.items.iter().find(|i| i.id == row.id) {
                    if !inst.permissions.is_empty() {
                        parts.push(format!(
                            "{} {}",
                            chilpa_chiltuipa_lang::t("It asks to be allowed to:"),
                            inst.permissions.join(", ")
                        ));
                    }
                }
                Some(parts.join(" "))
            }
            _ => None,
        }
    }

    /// The question in `width` columns and `height` rows, when one is open and its permissions are known. Calling it is drawing it: it records how far the listener has read and since when.
    pub fn question(&mut self, width: usize, height: usize) -> Option<Question> {
        let drawn = self.question_in(width, height);
        self.shown = drawn.clone();
        drawn
    }

    /// The words of the open question: what it asks, the parts of it, and whether a yes allows permissions.
    pub(crate) fn question_text(&self) -> Option<(String, Vec<String>, bool)> {
        Some(match &self.step {
            Step::Allow { id, name, version, permissions, update, network_only, .. } => {
                let head = if *network_only {
                    chilpa_chiltuipa_lang::t_args("Allow network access for \"{}\" ({})?", &[name, id])
                } else if *update {
                    chilpa_chiltuipa_lang::t_args("Update \"{}\" ({}) to {}? It asks to be allowed to:", &[name, id, version])
                } else {
                    chilpa_chiltuipa_lang::t_args("Turn on \"{}\" ({})? It asks to be allowed to:", &[name, id])
                };
                let body = if permissions.is_empty() { vec![chilpa_chiltuipa_lang::t("nothing")] } else { permissions.clone() };
                (head, body, true)
            }
            Step::ConfirmCompatible(proposal) => {
                let mut body = Vec::new();
                let version = if !proposal.version.is_empty() {
                    proposal.version.clone()
                } else {
                    self.snapshot
                        .compatible_catalog
                        .iter()
                        .find(|c| {
                            (c.id == proposal.catalog_id || c.id == proposal.id)
                                && c.repository_id == proposal.repository_id
                        })
                        .map(|c| c.version.clone())
                        .unwrap_or_default()
                };
                if !version.is_empty() {
                    body.push(chilpa_chiltuipa_lang::t_args("Version: {}", &[&version]));
                }
                body.push(chilpa_chiltuipa_lang::t(
                    "chiltuipa can run some plugins made for other platforms. Compatibility is not guaranteed; chiltuipa is not responsible for these plugins' behavior.",
                ));
                if !proposal.domains.is_empty() {
                    body.push(chilpa_chiltuipa_lang::t_args("Domains: {}", &[&proposal.domains.join(", ")]));
                }
                body.extend(proposal.permissions.clone());
                body.extend(proposal.limitations.clone());
                (
                    chilpa_chiltuipa_lang::t_args("Install compatible plugin \"{}\" ({})?", &[&proposal.name, &proposal.id]),
                    body,
                    true,
                )
            }
            Step::ConfirmThirdParty(entry) => {
                let by = if entry.third_party_by.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", entry.third_party_by)
                };
                (
                    chilpa_chiltuipa_lang::t_args("Install third-party plugin \"{}\"{}?", &[&entry.name, &by]),
                    vec![chilpa_chiltuipa_lang::t("It is published by an independent author, not chiltuipa.")],
                    false,
                )
            }
            Step::ConfirmRemove { id, name } => (
                chilpa_chiltuipa_lang::t_args("Remove \"{}\" ({})? Remove this plugin, its account, settings and cached library from Chilpa?", &[name, id]),
                vec![],
                false,
            ),
            Step::ConfirmDestructive { plugin_name, action_label, effect, again, .. } => (
                if *again {
                    chilpa_chiltuipa_lang::t_args("Confirm again: \"{}\" for {} cannot be undone.", &[action_label, plugin_name])
                } else {
                    chilpa_chiltuipa_lang::t_args("Confirm \"{}\" for {}?", &[action_label, plugin_name])
                },
                vec![destructive_message(*effect)],
                false,
            ),
            Step::Repositories { confirm_remove: Some((_, url)), confirm_again, .. } => (
                if *confirm_again {
                    chilpa_chiltuipa_lang::t_args("Confirm again: remove plugin repository {}? This cannot be undone.", &[url])
                } else {
                    chilpa_chiltuipa_lang::t_args("Remove plugin repository {}? chiltuipa will stop checking it for plugins and updates.", &[url])
                },
                vec![],
                false,
            ),
            _ => return None,
        })
    }

    fn question_in(&mut self, width: usize, height: usize) -> Option<Question> {
        let (head_text, body_items, foot) = self.question_text()?;
        let width = width.max(8);
        let all_head = wrap_words_marked(&head_text, width);
        let (head, head_overflow) = if all_head.len() <= 3 {
            (all_head.into_iter().map(|(line, _)| line).collect(), Vec::new())
        } else {
            // Keep 3 pinned head lines with an ellipsis and move every unshown word into the scrolled body so seen_last gates y.
            let (shown2, rest2) = split_at_ellipsis(&all_head[2].0, width);
            let mut rest_words = String::new();
            let mut continues_word = all_head[2].1;
            if !rest2.is_empty() {
                rest_words.push_str(&rest2);
            }
            for (line, line_continues) in &all_head[3..] {
                if !rest_words.is_empty() && !line.is_empty() && !continues_word {
                    rest_words.push(' ');
                }
                rest_words.push_str(line);
                continues_word = *line_continues;
            }
            let overflow = if rest_words.is_empty() {
                Vec::new()
            } else {
                wrap_words(&rest_words, width)
            };
            (vec![all_head[0].0.clone(), all_head[1].0.clone(), shown2], overflow)
        };
        let mut body = head_overflow;
        body.extend(body_items.iter().flat_map(|p| wrap_bullet(p, width)));
        if height < head.len() + 2 {
            // No room for the head, one line of what it asks and the keys: nothing can be read, so nothing can be allowed.
            self.seen_last = false;
            self.drawn_since = None;
            return Some(Question {
                head,
                body: vec![],
                foot: chilpa_chiltuipa_lang::t("The window is too small to ask. Make it larger."),
            });
        }
        let room = height - head.len() - 1;
        self.room = room;
        let start = self.offset.min(body.len().saturating_sub(room));
        self.offset = start;
        self.seen_last = start + room >= body.len();
        self.drawn_since.get_or_insert_with(Instant::now);
        let foot = if !self.seen_last {
            chilpa_chiltuipa_lang::t("More below: Down scrolls. y and n wait until you have read it all.")
        } else if foot {
            chilpa_chiltuipa_lang::t("Allow this and turn it on? y yes, n no")
        } else {
            chilpa_chiltuipa_lang::t("y yes, n no")
        };
        Some(Question {
            head,
            body: body[start..(start + room).min(body.len())].to_vec(),
            foot,
        })
    }

    /// The list lines that fit in `height`, and the index of the cursor row among them.
    pub fn lines(&mut self, height: usize) -> (Vec<Line>, Option<usize>) {
        self.room = height;
        let (all, at) = self.all_lines();
        let (all, at) = self.one_row_each(all, at);
        window_lines(all, at, height)
    }

    /// Only the left plugin list rows (one row per plugin) windowed to `height`.
    pub fn left_lines(&mut self, height: usize) -> (Vec<Line>, Option<usize>) {
        self.room = height;
        let mut all = Vec::new();
        let mut at = None;
        match self.tab {
            Tab::Installed => self.push_installed_lines(&mut all, &mut at),
            Tab::Catalog => {
                if self.narrow() {
                    for warn in self.system_warnings() {
                        all.push(Line::Note(warn));
                    }
                }
                self.push_catalog_lines(&mut all, &mut at);
            }
            Tab::Updates => self.push_updates_lines(&mut all, &mut at),
        }
        let (all, at) = self.one_row_each(all, at);
        window_lines(all, at, height)
    }

    /// Total lines in the left list (at least 1 for the empty note).
    pub fn left_count(&self) -> usize {
        let count = match self.tab {
            Tab::Installed => self.snapshot.items.len(),
            Tab::Catalog => self.filtered_catalog().len(),
            Tab::Updates => self.update_rows().len(),
        };
        count.max(1)
    }

    /// Lines corresponding to the currently clickable list area for mouse hit testing.
    pub fn interactive_lines(&mut self, height: usize) -> (Vec<Line>, Option<usize>) {
        if self.in_narrow_right() || self.asking() {
            return (Vec::new(), None);
        }
        if self.in_list_view() {
            return self.left_lines(height);
        }
        self.lines(height)
    }

    /// Whether `Step::Settings` has a sign-in address or copy code wider than `right_width`.
    pub fn settings_need_full_width(&self, right_width: usize) -> bool {
        if !matches!(self.step, Step::Settings) {
            return false;
        }
        let Some(form_state) = &self.form else {
            return false;
        };
        let item = self.snapshot.items.iter().find(|i| i.id == form_state.id);
        let (flines, _) = form_state.lines(item, !self.snapshot.error.is_empty(), self.ssh);
        let room = copy_text_room(right_width, text_width(&chilpa_chiltuipa_lang::t("copy")));
        flines.iter().any(|line| match line {
            FormLine::Url(url) => text_width(url) > right_width,
            FormLine::Copy { label, value, .. } if !value.is_empty() => {
                text_width(&format!("{label}: {value}")) > room
            }
            _ => false,
        })
    }

    /// Total number of detail lines at `width`.
    pub fn detail_count(&self, width: usize) -> usize {
        self.all_detail_lines(width).len()
    }

    /// The right detail pane lines for `width` columns and `height` rows, and whether more lines lie below.
    pub fn detail_lines(&mut self, width: usize, height: usize) -> (Vec<DetailLine>, bool) {
        let all = self.all_detail_lines(width);
        let height = height.max(1);
        let max_offset = all.len().saturating_sub(height);
        if self.detail_offset > max_offset {
            self.detail_offset = max_offset;
        }
        let more_below = self.detail_offset < max_offset && height >= 2;
        let visible = if more_below { height - 1 } else { height };
        self.detail_room = visible;
        let start = self.detail_offset;
        let end = (start + visible).min(all.len());
        (all[start..end].to_vec(), more_below)
    }

    fn all_detail_lines(&self, width: usize) -> Vec<DetailLine> {
        let w = width.max(8);
        let mut out = Vec::new();
        let push_wrapped = |out: &mut Vec<DetailLine>, text: &str, dim: bool| {
            for line in wrap_words(text, w) {
                out.push(if dim {
                    DetailLine::Dim(line)
                } else {
                    DetailLine::Text(line)
                });
            }
        };
        let push_perms = |out: &mut Vec<DetailLine>, perms: &[String]| {
            out.push(DetailLine::Blank);
            out.push(DetailLine::Heading(chilpa_chiltuipa_lang::t(
                "It asks to be allowed to:",
            )));
            if perms.is_empty() {
                out.push(DetailLine::Dim(chilpa_chiltuipa_lang::t("nothing")));
            } else {
                for perm in perms {
                    for line in wrap_words(&format!("- {perm}"), w) {
                        out.push(DetailLine::Text(line));
                    }
                }
            }
        };

        match self.tab {
            Tab::Installed => {
                if let Some(item) = self.current() {
                    for line in wrap_words(&item.name, w) {
                        out.push(DetailLine::Title(line));
                    }
                    if !item.author.is_empty() {
                        push_wrapped(
                            &mut out,
                            &chilpa_chiltuipa_lang::t_args("Author: {}", &[&item.author]),
                            true,
                        );
                    }
                    if !item.version.is_empty() {
                        push_wrapped(
                            &mut out,
                            &chilpa_chiltuipa_lang::t_args("Version: {}", &[&item.version]),
                            true,
                        );
                    }
                    if !item.description.is_empty() {
                        out.push(DetailLine::Blank);
                        push_wrapped(&mut out, &item.description, false);
                    }
                    out.push(DetailLine::Blank);
                    if !item.unavailable.is_empty() {
                        out.push(DetailLine::Heading(chilpa_chiltuipa_lang::t("unavailable")));
                        push_wrapped(&mut out, &with_package_name(&item.unavailable), false);
                    } else if item.enabled {
                        out.push(DetailLine::Text(chilpa_chiltuipa_lang::t("State: on")));
                    } else {
                        out.push(DetailLine::Dim(chilpa_chiltuipa_lang::t("State: off")));
                    }
                    if item.third_party {
                        let tag = if item.third_party_by.is_empty() {
                            chilpa_chiltuipa_lang::t("Third-party")
                        } else {
                            chilpa_chiltuipa_lang::t_args("Third-party by {}", &[&item.third_party_by])
                        };
                        push_wrapped(&mut out, &tag, true);
                    }
                    if !item.problem.is_empty() {
                        for line in wrap_words(&with_package_name(&item.problem), w) {
                            out.push(DetailLine::Heading(line));
                        }
                    }
                    push_perms(&mut out, &item.permissions);
                    if item.enabled
                        && (item.settings
                            || item.has_origin
                            || item.integration_available
                            || item.folder_write
                            || item.downloads
                            || item.limited_network)
                    {
                        out.push(DetailLine::Blank);
                        push_wrapped(
                            &mut out,
                            &chilpa_chiltuipa_lang::t("Open the selected plugin's settings"),
                            true,
                        );
                    }
                } else if !self.reader() {
                    // A screen reader has it from the list above, and would say it twice.
                    push_wrapped(&mut out, &self.no_plugin(), true);
                }
            }
            Tab::Catalog => {
                if let Some(entry) = self.current_catalog() {
                    for line in wrap_words(&entry.name, w) {
                        out.push(DetailLine::Title(line));
                    }
                    if !entry.author.is_empty() {
                        push_wrapped(
                            &mut out,
                            &chilpa_chiltuipa_lang::t_args("Author: {}", &[&entry.author]),
                            true,
                        );
                    }
                    if !entry.version.is_empty() {
                        push_wrapped(
                            &mut out,
                            &chilpa_chiltuipa_lang::t_args("Version: {}", &[&entry.version]),
                            true,
                        );
                    }
                    if !entry.description.is_empty() {
                        out.push(DetailLine::Blank);
                        push_wrapped(&mut out, &entry.description, false);
                    }
                    out.push(DetailLine::Blank);
                    if !entry.unavailable.is_empty() {
                        for line in wrap_words(&with_package_name(&entry.unavailable), w) {
                            out.push(DetailLine::Heading(line));
                        }
                    } else if !entry.problem.is_empty() {
                        for line in wrap_words(&with_package_name(&entry.problem), w) {
                            out.push(DetailLine::Heading(line));
                        }
                    } else {
                        push_wrapped(&mut out, &chilpa_chiltuipa_lang::t("Runs on this system."), false);
                    }
                    if entry.update {
                        push_wrapped(&mut out, &chilpa_chiltuipa_lang::t("update"), true);
                    }
                    if entry.compatible {
                        push_wrapped(&mut out, &chilpa_chiltuipa_lang::t("compatible"), true);
                    }
                    if let Some(repo) = self.added_repository(&entry) {
                        push_wrapped(&mut out, repo, true);
                    }
                    if entry.third_party {
                        let by = if entry.third_party_by.is_empty() {
                            chilpa_chiltuipa_lang::t("Third-party plugin by an independent author.")
                        } else {
                            chilpa_chiltuipa_lang::t_args("Third-party plugin by {}.", &[&entry.third_party_by])
                        };
                        push_wrapped(&mut out, &by, true);
                    }
                    if !entry.digest_val.is_empty() {
                        let short: String = entry.digest_val.chars().take(12).collect();
                        push_wrapped(&mut out, &format!("{}: {short}…", entry.digest_alg), true);
                    }
                    let warns = self.system_warnings();
                    if !warns.is_empty() {
                        out.push(DetailLine::Blank);
                        for warn in warns {
                            push_wrapped(&mut out, &warn, true);
                        }
                    }
                    if let Some(inst) = self.snapshot.items.iter().find(|i| i.id == entry.id) {
                        push_perms(&mut out, &inst.permissions);
                    }
                } else {
                    push_wrapped(&mut out, &self.no_offer(), true);
                    let warns = self.system_warnings();
                    if !warns.is_empty() {
                        out.push(DetailLine::Blank);
                        for warn in warns {
                            push_wrapped(&mut out, &warn, true);
                        }
                    }
                }
            }
            Tab::Updates => {
                if let Some(row) = self
                    .updates_cursor
                    .and_then(|at| self.update_rows().into_iter().nth(at))
                {
                    for line in wrap_words(&row.name, w) {
                        out.push(DetailLine::Title(line));
                    }
                    if !row.author.is_empty() {
                        push_wrapped(
                            &mut out,
                            &chilpa_chiltuipa_lang::t_args("Author: {}", &[&row.author]),
                            true,
                        );
                    }
                    if !row.version.is_empty() {
                        push_wrapped(
                            &mut out,
                            &chilpa_chiltuipa_lang::t_args("Version: {}", &[&row.version]),
                            true,
                        );
                    }
                    if !row.description.is_empty() {
                        out.push(DetailLine::Blank);
                        push_wrapped(&mut out, &row.description, false);
                    }
                    out.push(DetailLine::Blank);
                    let phase = update_phase_text(&row.phase);
                    if matches!(row.phase.as_str(), "review" | "failed") {
                        for line in wrap_words(&phase, w) {
                            out.push(DetailLine::Heading(line));
                        }
                    } else {
                        push_wrapped(&mut out, &phase, false);
                    }
                    if row.third_party {
                        push_wrapped(
                            &mut out,
                            &chilpa_chiltuipa_lang::t("Third-party plugin, not part of chiltuipa."),
                            true,
                        );
                    }
                    if let Some(inst) = self.snapshot.items.iter().find(|i| i.id == row.id) {
                        push_perms(&mut out, &inst.permissions);
                    }
                    if !row.message.is_empty() {
                        out.push(DetailLine::Blank);
                        push_wrapped(&mut out, &row.message, false);
                    }
                } else {
                    push_wrapped(&mut out, &self.no_update(), true);
                }
            }
        }

        if self.waiting() && !self.notice.is_empty() {
            out.push(DetailLine::Blank);
            for line in wrap_words(&self.notice, w) {
                out.push(DetailLine::Heading(line));
            }
        }
        let warns = if self.tab != Tab::Catalog {
            self.system_warnings()
        } else {
            Vec::new()
        };
        if !warns.is_empty() {
            out.push(DetailLine::Blank);
            for warn in warns {
                push_wrapped(&mut out, &warn, true);
            }
        }
        out.push(DetailLine::Blank);
        let keys = if self.reader() {
            self.keys_hint()
                .replace("↑↓", &chilpa_chiltuipa_lang::t("Up or Down"))
                .replace('↑', &chilpa_chiltuipa_lang::t("Up"))
                .replace('↓', &chilpa_chiltuipa_lang::t("Down"))
                .replace(" · ", ", ")
        } else {
            self.keys_hint()
        };
        push_wrapped(&mut out, &keys, true);
        out
    }

    /// Every line of the page as it stands, before the window and the wrapping.
    pub(crate) fn all_lines(&self) -> (Vec<Line>, Option<usize>) {
        let mut all = Vec::new();
        let mut at = None;
        match &self.step {
            Step::ZipPrompt { input } => {
                all.push(Line::Note(chilpa_chiltuipa_lang::t(
                    "Warning: installing from a local ZIP file bypasses the official catalog. Only install packages you trust.",
                )));
                all.push(Line::Heading(chilpa_chiltuipa_lang::t("Path to plugin ZIP file:")));
                at = Some(all.len());
                all.push(Line::Form(FormLine::Text {
                    selected: true,
                    label: chilpa_chiltuipa_lang::t("ZIP file"),
                    value: input.clone(),
                    required: true,
                }));
            }
            Step::ExportPrompt { input, .. } => {
                all.push(Line::Heading(chilpa_chiltuipa_lang::t(
                    "Download folder for this plugin:",
                )));
                at = Some(all.len());
                all.push(Line::Form(FormLine::Text {
                    selected: true,
                    label: chilpa_chiltuipa_lang::t("Folder"),
                    value: input.clone(),
                    required: true,
                }));
            }
            Step::Repositories {
                at: cursor,
                adding,
                url,
                ..
            } => {
                all.push(Line::Note(chilpa_chiltuipa_lang::t(
                    "Warning: compatibility is not guaranteed for plugins from external repositories; chiltuipa is not responsible for their behavior.",
                )));
                if *adding {
                    all.push(Line::Heading(chilpa_chiltuipa_lang::t(
                        "Add plugin repository URL (http:// or https://):",
                    )));
                    at = Some(all.len());
                    all.push(Line::Form(FormLine::Text {
                        selected: true,
                        label: chilpa_chiltuipa_lang::t("Repository URL"),
                        value: url.clone(),
                        required: true,
                    }));
                } else {
                    for (n, (_, label, removable)) in self.repo_entries().into_iter().enumerate() {
                        let selected = *cursor == n;
                        if selected {
                            at = Some(all.len());
                        }
                        let marks = if removable {
                            chilpa_chiltuipa_lang::t("added")
                        } else {
                            chilpa_chiltuipa_lang::t("built-in")
                        };
                        all.push(Line::Row {
                            selected,
                            text: label,
                            marks,
                        });
                    }
                }
            }
            Step::Settings => {
                if let Some(form_state) = &self.form {
                    let item = self.snapshot.items.iter().find(|i| i.id == form_state.id);
                    let (flines, fat) =
                        form_state.lines(item, !self.snapshot.error.is_empty(), self.ssh);
                    at = fat;
                    all.extend(flines.into_iter().map(Line::Form));
                }
            }
            Step::List | Step::Reviewing(..) | Step::Installing(..) => {
                let mut tab_line = self.tab_bar_line();
                if self.searching || (self.tab == Tab::Catalog && !self.query.is_empty()) {
                    tab_line = format!("{tab_line}   /{}", self.query);
                }
                all.push(Line::Heading(tab_line));
                match self.tab {
                    Tab::Installed => self.push_installed_lines(&mut all, &mut at),
                    Tab::Catalog => self.push_catalog_lines(&mut all, &mut at),
                    Tab::Updates => self.push_updates_lines(&mut all, &mut at),
                }
            }
            _ => {}
        }
        (all, at)
    }

    /// Notes and status lines cut into the rows they take at the drawn width, so that the window, the cursor and the mouse count rows.
    fn one_row_each(&self, all: Vec<Line>, at: Option<usize>) -> (Vec<Line>, Option<usize>) {
        if self.pane_width == 0 {
            return (all, at);
        }
        let note = self.pane_width.saturating_sub(6).max(8);
        let status = self.pane_width.saturating_sub(4).max(8);
        let mut out = Vec::with_capacity(all.len());
        let mut new_at = None;
        for (n, line) in all.into_iter().enumerate() {
            if at == Some(n) {
                new_at = Some(out.len());
            }
            match line {
                Line::Note(text) => out.extend(wrap_words(&text, note).into_iter().map(Line::Note)),
                Line::Form(FormLine::Note(text)) => out.extend(
                    wrap_words(&text, note)
                        .into_iter()
                        .map(|t| Line::Form(FormLine::Note(t))),
                ),
                Line::Form(FormLine::Url(url)) => out.extend(
                    wrap(&url, self.pane_width)
                        .into_iter()
                        .map(|t| Line::Form(FormLine::Url(t))),
                ),
                Line::Form(FormLine::Status { label, text }) => {
                    let all = if text.is_empty() {
                        label
                    } else {
                        format!("{label}: {text}")
                    };
                    out.extend(wrap(&all, status).into_iter().map(|label| {
                        Line::Form(FormLine::Status {
                            label,
                            text: String::new(),
                        })
                    }));
                }
                other => out.push(other),
            }
        }
        (out, new_at)
    }

    /// The tab bar `[Installed]  Catalog  Updates`.
    pub fn tab_bar_line(&self) -> String {
        let mark = |active: bool, label: String| {
            if active {
                format!("[{label}]")
            } else {
                format!(" {label} ")
            }
        };
        let inst = mark(self.tab == Tab::Installed, chilpa_chiltuipa_lang::t("Installed"));
        let cat = mark(self.tab == Tab::Catalog, chilpa_chiltuipa_lang::t("Catalog"));
        let upd = mark(self.tab == Tab::Updates, chilpa_chiltuipa_lang::t("Updates"));
        format!("{inst}  {cat}  {upd}")
    }

    fn push_installed_lines(&self, all: &mut Vec<Line>, at: &mut Option<usize>) {
        if self.snapshot.items.is_empty() {
            all.push(Line::Note(self.no_plugin()));
        }
        for (n, item) in self.snapshot.items.iter().enumerate() {
            let selected = self.cursor == Some(n);
            if selected {
                *at = Some(all.len());
            }
            let marks = if !item.unavailable.is_empty() {
                chilpa_chiltuipa_lang::t("unavailable")
            } else if item.enabled {
                chilpa_chiltuipa_lang::t("on")
            } else {
                chilpa_chiltuipa_lang::t("off")
            };
            let text = if self.reader() {
                let mut row = format!("{} {}", item.name, item.version);
                if item.third_party {
                    let tag = if item.third_party_by.is_empty() {
                        chilpa_chiltuipa_lang::t("Third-party")
                    } else {
                        chilpa_chiltuipa_lang::t_args("Third-party by {}", &[&item.third_party_by])
                    };
                    row = format!("{row} · {tag}");
                }
                if !item.problem.is_empty() {
                    row = format!("{row} · {}", with_package_name(&item.problem));
                }
                row
            } else {
                item.name.clone()
            };
            all.push(Line::Row {
                selected,
                text,
                marks,
            });
        }
    }

    fn push_catalog_lines(&self, all: &mut Vec<Line>, at: &mut Option<usize>) {
        let entries = self.filtered_catalog();
        if entries.is_empty() {
            all.push(Line::Note(self.no_offer()));
            return;
        }
        for (n, entry) in entries.iter().enumerate() {
            let selected = self.catalog_cursor == Some(n);
            if selected {
                *at = Some(all.len());
            }
            let added_repo = self.added_repository(entry);
            let marks = if !entry.unavailable.is_empty() || !entry.problem.is_empty() {
                chilpa_chiltuipa_lang::t("unavailable")
            } else if entry.update {
                chilpa_chiltuipa_lang::t("update")
            } else if entry.third_party {
                chilpa_chiltuipa_lang::t("third-party")
            } else if entry.compatible {
                chilpa_chiltuipa_lang::t("compatible")
            } else if added_repo.is_some() {
                repo_name(added_repo.unwrap_or_default()).to_string()
            } else {
                chilpa_chiltuipa_lang::t("runs here")
            };
            let mut text = if self.reader() {
                let author = if entry.author.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", entry.author)
                };
                format!("{} {}{author}", entry.name, entry.version)
            } else {
                entry.name.clone()
            };
            if let Some(repo) = added_repo {
                text = format!("{text} · {}", repo_name(repo));
            }
            all.push(Line::Row {
                selected,
                text,
                marks,
            });
        }
    }

    fn push_updates_lines(&self, all: &mut Vec<Line>, at: &mut Option<usize>) {
        let rows = self.update_rows();
        if rows.is_empty() {
            all.push(Line::Note(self.no_update()));
            return;
        }
        for (n, row) in rows.iter().enumerate() {
            let selected = self.updates_cursor == Some(n);
            if selected {
                *at = Some(all.len());
            }
            let marks = if self.reader() {
                update_phase_text(&row.phase)
            } else if row.phase == "updated" {
                chilpa_chiltuipa_lang::t("Updated")
            } else {
                chilpa_chiltuipa_lang::t("update")
            };
            let text = if self.reader() {
                format!("{} · {}", row.name, row.version)
            } else {
                row.name.clone()
            };
            all.push(Line::Row {
                selected,
                text,
                marks,
            });
        }
    }
}

/// Characters that draw nothing and change the order text reads in or hide text; joiners stay.
fn is_format(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'
            | '\u{200E}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E0001}'
            | '\u{E0020}'..='\u{E007F}'
    )
}

/// Graphemes of `text` without control, format or placeholder characters, each with its terminal column width.
/// Trailing joiners are stripped so a terminal cannot join the next grapheme onto the end of a piece.
pub fn pieces(text: &str) -> Vec<(String, usize)> {
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_control() && !is_format(*c) && *c != '\u{10EEEE}')
        .collect();
    cleaned
        .graphemes(true)
        .map(|g| g.trim_end_matches('\u{200D}'))
        .map(|symbol| (symbol.to_string(), symbol.width()))
        .collect()
}

/// Columns kept free in the key line for the quit hint the program puts behind it.
const QUIT_ROOM: usize = 30;

/// Display width of `text` in terminal columns, matching [`pieces`] and `ui::fit`.
pub fn text_width(text: &str) -> usize {
    pieces(text).iter().map(|(_, wide)| wide).sum()
}

/// Columns available for `label: value` in a [`FormLine::Copy`] row of `width` columns.
pub fn copy_text_room(width: usize, copy_tag_width: usize) -> usize {
    width.saturating_sub(4 + copy_tag_width + 6)
}

/// Wraps a `- {text}` bullet on word boundaries while keeping a single-word token unbroken past `"- "`.
fn wrap_bullet(text: &str, width: usize) -> Vec<String> {
    let bullet = format!("- {text}");
    if text_width(&bullet) <= width || !text.contains(char::is_whitespace) {
        return wrap(&bullet, width);
    }
    wrap_words(&bullet, width)
}

fn split_at_ellipsis(line: &str, width: usize) -> (String, String) {
    if text_width(line) < width {
        return (format!("{line}…"), String::new());
    }
    if let Some((prefix, tail)) = line.rsplit_once(' ') {
        if text_width(prefix) < width {
            return (format!("{prefix}…"), tail.to_string());
        }
    }
    let cap = width.saturating_sub(1);
    let mut used = 0;
    let mut shown = String::new();
    let mut rest = String::new();
    let mut cutting = false;
    for (piece, w) in pieces(line) {
        if !cutting && used + w <= cap {
            shown.push_str(&piece);
            used += w;
        } else {
            cutting = true;
            rest.push_str(&piece);
        }
    }
    (format!("{shown}…"), rest)
}

fn update_phase_text(phase: &str) -> String {
    match phase {
        "updated" => chilpa_chiltuipa_lang::t("Updated"),
        "deferred" => chilpa_chiltuipa_lang::t("Waiting for playback to stop"),
        "review" => chilpa_chiltuipa_lang::t("Permission review required"),
        "failed" => chilpa_chiltuipa_lang::t("Update failed; the previous version is kept"),
        _ => chilpa_chiltuipa_lang::t("Update available"),
    }
}

fn window_lines(all: Vec<Line>, at: Option<usize>, height: usize) -> (Vec<Line>, Option<usize>) {
    let start = at.map_or(0, |a| {
        if a < height
            && matches!(
                all.first(),
                Some(
                    Line::Note(_)
                        | Line::Form(
                            FormLine::Note(_) | FormLine::Status { .. } | FormLine::Tabs { .. }
                        )
                )
            )
        {
            return 0;
        }
        // The address under a link stays whole in the window where it has room.
        let url = all[a + 1..]
            .iter()
            .take_while(|l| matches!(l, Line::Form(FormLine::Url(_))))
            .count();
        a.saturating_sub(height.saturating_sub(1))
            .max(a.saturating_sub(height / 2))
            .max((a + 1 + url).saturating_sub(height).min(a))
            .min(all.len().saturating_sub(height))
    });
    let end = (start + height).min(all.len());
    (all[start..end].to_vec(), at.map(|a| a - start))
}

/// `text` broken into lines of at most `width` columns, preferring word boundaries.
impl Model {
    /// URL of the user-added repository this catalog offer came from, if any.
    fn added_repository(&self, entry: &crate::read::CatalogOffer) -> Option<&str> {
        if entry.repository_id.is_empty()
            || matches!(entry.repository_id.as_str(), "native" | "third-party")
        {
            return None;
        }
        self.snapshot
            .repositories
            .iter()
            .find(|r| r.id == entry.repository_id)
            .map(|r| r.url.as_str())
    }
}

fn repo_name(url: &str) -> &str {
    url.strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url)
        .trim_end_matches('/')
}

fn wrap_words(text: &str, width: usize) -> Vec<String> {
    wrap_words_marked(text, width)
        .into_iter()
        .map(|(line, _)| line)
        .collect()
}

/// `text` broken into lines of at most `width` columns, noting whether each line continues mid-word.
fn wrap_words_marked(text: &str, width: usize) -> Vec<(String, bool)> {
    let width = width.max(1);
    let mut lines: Vec<(String, bool)> = Vec::new();
    let mut cur = String::new();
    let mut used = 0;
    for word in text.split_whitespace() {
        let ww = text_width(word);
        if used > 0 && used + 1 + ww <= width {
            cur.push(' ');
            cur.push_str(word);
            used += 1 + ww;
        } else if ww <= width {
            if !cur.is_empty() {
                lines.push((cur, false));
            }
            cur = word.to_string();
            used = ww;
        } else {
            if !cur.is_empty() {
                lines.push((cur, false));
                cur = String::new();
                used = 0;
            }
            let chunks = wrap(word, width);
            let last_idx = chunks.len().saturating_sub(1);
            for (idx, chunk) in chunks.into_iter().enumerate() {
                if idx < last_idx {
                    lines.push((chunk, true));
                } else {
                    used = text_width(&chunk);
                    cur = chunk;
                }
            }
        }
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push((cur, false));
    }
    lines
}

/// `text` broken into lines of at most `width` columns on grapheme boundaries, so nothing of it is cut.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = vec![String::new()];
    let mut used = 0;
    for (piece, w) in pieces(text) {
        if used > 0 && used + w > width {
            lines.push(String::new());
            used = 0;
        }
        if let Some(line) = lines.last_mut() {
            line.push_str(&piece);
        }
        used += w;
    }
    lines
}
