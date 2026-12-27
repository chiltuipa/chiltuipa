//! View projection for the plugins page: summary, headers, context hints,
//! screen-reader detail, permission questions, and list lines.

use crate::form::{destructive_message, FormLine};
use crate::{with_package_name, Line, Model, Question, Step, Tab};
use std::time::Instant;
use unicode_width::UnicodeWidthChar;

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
        let count = chilpa_i18n::t_args("{} installed, {} on", &[&self.count().to_string(), &on]);
        let avail = self.snapshot.native_catalog.len() + self.snapshot.compatible_catalog.len();
        let updates = self
            .update_rows()
            .iter()
            .filter(|r| r.phase != "updated")
            .count();
        let mut parts = vec![count];
        if self.automatic {
            parts.push(chilpa_i18n::t("Automatic updates are on, here too"));
        }
        if avail > 0 {
            parts.push(chilpa_i18n::t_args("{} available", &[&avail.to_string()]));
        }
        if updates > 0 {
            parts.push(chilpa_i18n::t_args("{} updates", &[&updates.to_string()]));
        }
        parts.join(" · ")
    }

    /// The title shown in the page header for the current sub-view.
    pub fn header_title(&self) -> String {
        match &self.step {
            Step::Settings => self.form.as_ref().map_or_else(
                || chilpa_i18n::t("Plugin Settings"),
                |f| format!("{} — {}", chilpa_i18n::t("Plugins"), f.name),
            ),
            Step::Repositories { .. } => chilpa_i18n::t("Plugin Repositories"),
            Step::ZipPrompt { .. } => chilpa_i18n::t("Install plugin from ZIP"),
            _ => chilpa_i18n::t("Plugins"),
        }
    }

    /// Context hints for the bottom keyline.
    pub fn keys_hint(&self) -> String {
        if self.allowing() {
            return chilpa_i18n::t("↓ scroll · y yes · n or Esc no");
        }
        if self.asking() {
            return chilpa_i18n::t("y yes · n or Esc no");
        }
        match &self.step {
            Step::ZipPrompt { .. } | Step::ExportPrompt { .. } => {
                chilpa_i18n::t("type path · Enter install · Esc cancel")
            }
            Step::Repositories { adding: true, .. } => chilpa_i18n::t("type URL · Enter add · Esc cancel"),
            Step::Repositories { .. } => chilpa_i18n::t("↑↓ move · a add · r refresh · u remove · Esc back"),
            Step::Settings => chilpa_i18n::t("↑↓ move · Tab section · Enter activate · c copy or refresh · Esc back"),
            Step::List if self.searching => chilpa_i18n::t("type to search · Enter keep · Esc clear"),
            Step::List => match self.tab {
                Tab::Installed => chilpa_i18n::t("↑↓ move · Tab Catalog/Updates · Enter turn on or off · s settings · u remove · z ZIP · R repos · Esc close"),
                Tab::Catalog => chilpa_i18n::t("↑↓ move · Tab Installed/Updates · i install · / search · z ZIP · R repos · Esc close"),
                Tab::Updates => chilpa_i18n::t("↑↓ move · Tab Installed/Catalog · U install updates · c check · Space automatic · Esc close"),
            },
            _ => chilpa_i18n::t("Esc cancel"),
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
            Step::List if self.tab == Tab::Catalog => {
                let entry = self.current_catalog()?;
                let mut parts = Vec::new();
                if !entry.author.is_empty() {
                    parts.push(chilpa_i18n::t_args("Author: {}", &[&entry.author]));
                }
                if !entry.description.is_empty() {
                    parts.push(entry.description.clone());
                }
                if !entry.unavailable.is_empty() {
                    parts.push(with_package_name(&entry.unavailable));
                } else if !entry.problem.is_empty() {
                    parts.push(with_package_name(&entry.problem));
                } else {
                    parts.push(chilpa_i18n::t("Runs on this system."));
                }
                if entry.third_party {
                    parts.push(chilpa_i18n::t("Third-party plugin, not part of Chilpa."));
                }
                Some(parts.join(" "))
            }
            Step::List if self.tab == Tab::Updates => {
                let row = self
                    .updates_cursor
                    .and_then(|at| self.update_rows().into_iter().nth(at))?;
                let mut parts = Vec::new();
                if !row.description.is_empty() {
                    parts.push(row.description);
                }
                if !row.message.is_empty() {
                    parts.push(row.message);
                }
                (!parts.is_empty()).then(|| parts.join(" "))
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
                    chilpa_i18n::t_args("Allow network access for \"{}\" ({})?", &[name, id])
                } else if *update {
                    chilpa_i18n::t_args("Update \"{}\" ({}) to {}? It asks to be allowed to:", &[name, id, version])
                } else {
                    chilpa_i18n::t_args("Turn on \"{}\" ({})? It asks to be allowed to:", &[name, id])
                };
                let body = if permissions.is_empty() { vec![chilpa_i18n::t("nothing")] } else { permissions.clone() };
                (head, body, true)
            }
            Step::ConfirmCompatible(proposal) => {
                let mut body = vec![chilpa_i18n::t(
                    "Chilpa can run some plugins made for other platforms. Compatibility is not guaranteed; Chilpa is not responsible for these plugins' behavior.",
                )];
                if !proposal.domains.is_empty() {
                    body.push(chilpa_i18n::t_args("Domains: {}", &[&proposal.domains.join(", ")]));
                }
                body.extend(proposal.permissions.clone());
                body.extend(proposal.limitations.clone());
                (
                    chilpa_i18n::t_args("Install compatible plugin \"{}\" ({})?", &[&proposal.name, &proposal.id]),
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
                    chilpa_i18n::t_args("Install third-party plugin \"{}\"{}? It is published by an independent author, not Chilpa.", &[&entry.name, &by]),
                    vec![],
                    false,
                )
            }
            Step::ConfirmRemove { id, name } => (
                chilpa_i18n::t_args("Remove \"{}\" ({})? Remove this plugin, its account, settings and cached library from Chilpa?", &[name, id]),
                vec![],
                false,
            ),
            Step::ConfirmDestructive { plugin_name, action_label, effect, again, .. } => (
                if *again {
                    chilpa_i18n::t_args("Confirm again: \"{}\" for {} cannot be undone.", &[action_label, plugin_name])
                } else {
                    chilpa_i18n::t_args("Confirm \"{}\" for {}?", &[action_label, plugin_name])
                },
                vec![destructive_message(*effect)],
                false,
            ),
            Step::Repositories { confirm_remove: Some((_, url)), confirm_again, .. } => (
                if *confirm_again {
                    chilpa_i18n::t_args("Confirm again: remove plugin repository {}? This cannot be undone.", &[url])
                } else {
                    chilpa_i18n::t_args("Remove plugin repository {}? Chilpa will stop checking it for plugins and updates.", &[url])
                },
                vec![],
                false,
            ),
            _ => return None,
        })
    }

    fn question_in(&mut self, width: usize, height: usize) -> Option<Question> {
        let (head, body, foot) = self.question_text()?;
        let width = width.max(8);
        let mut head = wrap(&head, width);
        if head.len() > 3 {
            head.truncate(3);
            let last = head.remove(2);
            head.push(format!(
                "{}…",
                last.chars()
                    .take(width.saturating_sub(1))
                    .collect::<String>()
            ));
        }
        let body: Vec<String> = body
            .iter()
            .flat_map(|p| wrap(&format!("- {p}"), width))
            .collect();
        if height < head.len() + 2 {
            // No room for the head, one line of what it asks and the keys: nothing can be read, so nothing can be allowed.
            self.seen_last = false;
            self.drawn_since = None;
            return Some(Question {
                head,
                body: vec![],
                foot: chilpa_i18n::t("The window is too small to ask. Make it larger."),
            });
        }
        let room = height - head.len() - 1;
        self.room = room;
        let start = self.offset.min(body.len().saturating_sub(room));
        self.offset = start;
        self.seen_last = start + room >= body.len();
        self.drawn_since.get_or_insert_with(Instant::now);
        let foot = if !self.seen_last {
            chilpa_i18n::t("More below: Down scrolls. y and n wait until you have read it all.")
        } else if foot {
            chilpa_i18n::t("Allow this and turn it on? y yes, n no")
        } else {
            chilpa_i18n::t("y yes, n no")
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
        let start = at.map_or(0, |a| {
            // The address under a link stays whole in the window where it has room.
            let url = all[a + 1..].iter().take_while(|l| matches!(l, Line::Form(FormLine::Url(_)))).count();
            a.saturating_sub(height.saturating_sub(1))
                .max(a.saturating_sub(height / 2))
                .max((a + 1 + url).saturating_sub(height).min(a))
                .min(all.len().saturating_sub(height))
        });
        let end = (start + height).min(all.len());
        (all[start..end].to_vec(), at.map(|a| a - start))
    }

    /// Every line of the page as it stands, before the window and the wrapping.
    pub(crate) fn all_lines(&self) -> (Vec<Line>, Option<usize>) {
        let mut all = Vec::new();
        let mut at = None;
        match &self.step {
            Step::ZipPrompt { input } => {
                all.push(Line::Note(chilpa_i18n::t(
                    "Warning: installing from a local ZIP file bypasses the official catalog. Only install packages you trust.",
                )));
                all.push(Line::Heading(chilpa_i18n::t("Path to plugin ZIP file:")));
                at = Some(all.len());
                all.push(Line::Form(FormLine::Text {
                    selected: true,
                    label: chilpa_i18n::t("ZIP file"),
                    value: input.clone(),
                    required: true,
                }));
            }
            Step::ExportPrompt { input, .. } => {
                all.push(Line::Heading(chilpa_i18n::t(
                    "Download folder for this plugin:",
                )));
                at = Some(all.len());
                all.push(Line::Form(FormLine::Text {
                    selected: true,
                    label: chilpa_i18n::t("Folder"),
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
                all.push(Line::Note(chilpa_i18n::t(
                    "Warning: compatibility is not guaranteed for plugins from external repositories; Chilpa is not responsible for their behavior.",
                )));
                if *adding {
                    all.push(Line::Heading(chilpa_i18n::t(
                        "Add plugin repository URL (http:// or https://):",
                    )));
                    at = Some(all.len());
                    all.push(Line::Form(FormLine::Text {
                        selected: true,
                        label: chilpa_i18n::t("Repository URL"),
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
                            chilpa_i18n::t("added")
                        } else {
                            chilpa_i18n::t("built-in")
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
                all.push(Line::Heading(self.tab_bar_line()));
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
        if self.width == 0 {
            return (all, at);
        }
        let note = self.width.saturating_sub(6).max(8);
        let status = self.width.saturating_sub(4).max(8);
        let mut out = Vec::with_capacity(all.len());
        let mut new_at = None;
        for (n, line) in all.into_iter().enumerate() {
            if at == Some(n) {
                new_at = Some(out.len());
            }
            match line {
                Line::Note(text) => out.extend(wrap(&text, note).into_iter().map(Line::Note)),
                Line::Form(FormLine::Note(text)) => out.extend(
                    wrap(&text, note)
                        .into_iter()
                        .map(|t| Line::Form(FormLine::Note(t))),
                ),
                Line::Form(FormLine::Url(url)) => out.extend(
                    wrap(&url, self.width).into_iter().map(|t| Line::Form(FormLine::Url(t))),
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

    fn tab_bar_line(&self) -> String {
        let mark = |active: bool, label: String| {
            if active {
                format!("[{label}]")
            } else {
                format!(" {label} ")
            }
        };
        let inst = mark(self.tab == Tab::Installed, chilpa_i18n::t("Installed"));
        let cat = mark(self.tab == Tab::Catalog, chilpa_i18n::t("Catalog"));
        let upd = mark(self.tab == Tab::Updates, chilpa_i18n::t("Updates"));
        if self.searching || (self.tab == Tab::Catalog && !self.query.is_empty()) {
            format!("{inst}  {cat}  {upd}   /{}", self.query)
        } else {
            format!("{inst}  {cat}  {upd}")
        }
    }

    fn push_installed_lines(&self, all: &mut Vec<Line>, at: &mut Option<usize>) {
        if self.snapshot.items.is_empty() {
            all.push(Line::Note(chilpa_i18n::t("No plugin is installed.")));
        }
        for (n, item) in self.snapshot.items.iter().enumerate() {
            let selected = self.cursor == Some(n);
            if selected {
                *at = Some(all.len());
            }
            let marks = if !item.unavailable.is_empty() {
                chilpa_i18n::t("unavailable")
            } else if item.enabled {
                chilpa_i18n::t("on")
            } else {
                chilpa_i18n::t("off")
            };
            let mut row = format!("{} {}", item.name, item.version);
            if item.third_party {
                let tag = if item.third_party_by.is_empty() {
                    chilpa_i18n::t("Third-party")
                } else {
                    chilpa_i18n::t_args("Third-party by {}", &[&item.third_party_by])
                };
                row = format!("{row} · {tag}");
            }
            if !item.problem.is_empty() {
                row = format!("{row} · {}", with_package_name(&item.problem));
            }
            all.push(Line::Row {
                selected,
                text: row,
                marks,
            });
            if selected {
                if !item.author.is_empty() {
                    all.push(Line::Note(chilpa_i18n::t_args(
                        "Author: {}",
                        &[&item.author],
                    )));
                }
                if !item.description.is_empty() {
                    all.push(Line::Note(item.description.clone()));
                }
                if !item.unavailable.is_empty() {
                    all.push(Line::Note(with_package_name(&item.unavailable)));
                }
                all.push(Line::Heading(chilpa_i18n::t("It asks to be allowed to:")));
                if item.permissions.is_empty() {
                    all.push(Line::Note(chilpa_i18n::t("nothing")));
                }
                all.extend(item.permissions.iter().map(|p| Line::Note(p.clone())));
            }
        }
    }

    fn push_catalog_lines(&self, all: &mut Vec<Line>, at: &mut Option<usize>) {
        for warn in self.system_warnings() {
            all.push(Line::Note(warn));
        }
        let entries = self.filtered_catalog();
        if entries.is_empty() {
            all.push(Line::Note(if self.query.is_empty() {
                chilpa_i18n::t("No plugins in catalog.")
            } else {
                chilpa_i18n::t("No matching plugins")
            }));
            return;
        }
        for (n, entry) in entries.iter().enumerate() {
            let selected = self.catalog_cursor == Some(n);
            if selected {
                *at = Some(all.len());
            }
            let marks = if !entry.unavailable.is_empty() || !entry.problem.is_empty() {
                chilpa_i18n::t("unavailable")
            } else if entry.update {
                chilpa_i18n::t("update")
            } else if entry.third_party {
                chilpa_i18n::t("third-party")
            } else if entry.compatible {
                chilpa_i18n::t("compatible")
            } else {
                chilpa_i18n::t("runs here")
            };
            let author = if entry.author.is_empty() {
                String::new()
            } else {
                format!(" · {}", entry.author)
            };
            let row = format!("{} {}{author}", entry.name, entry.version);
            all.push(Line::Row {
                selected,
                text: row,
                marks,
            });
            if selected {
                if !entry.description.is_empty() {
                    all.push(Line::Note(entry.description.clone()));
                }
                if !entry.unavailable.is_empty() {
                    all.push(Line::Note(with_package_name(&entry.unavailable)));
                } else if !entry.problem.is_empty() {
                    all.push(Line::Note(with_package_name(&entry.problem)));
                }
                if entry.third_party {
                    let by = if entry.third_party_by.is_empty() {
                        chilpa_i18n::t("Third-party plugin by an independent author.")
                    } else {
                        chilpa_i18n::t_args("Third-party plugin by {}.", &[&entry.third_party_by])
                    };
                    all.push(Line::Note(by));
                }
                if !entry.digest_val.is_empty() {
                    let short: String = entry.digest_val.chars().take(12).collect();
                    all.push(Line::Note(format!("{}: {short}…", entry.digest_alg)));
                }
            }
        }
    }

    fn push_updates_lines(&self, all: &mut Vec<Line>, at: &mut Option<usize>) {
        let rows = self.update_rows();
        if rows.is_empty() {
            all.push(Line::Note(chilpa_i18n::t("No plugin updates available.")));
            return;
        }
        for (n, row) in rows.iter().enumerate() {
            let selected = self.updates_cursor == Some(n);
            if selected {
                *at = Some(all.len());
            }
            let phase = match row.phase.as_str() {
                "updated" => chilpa_i18n::t("Updated"),
                "deferred" => chilpa_i18n::t("Waiting for playback to stop"),
                "review" => chilpa_i18n::t("Permission review required"),
                "failed" => chilpa_i18n::t("Update failed; the previous version is kept"),
                _ => chilpa_i18n::t("Update available"),
            };
            all.push(Line::Row {
                selected,
                text: format!("{} · {}", row.name, row.version),
                marks: phase,
            });
            if selected {
                if !row.description.is_empty() {
                    all.push(Line::Note(row.description.clone()));
                }
                if !row.message.is_empty() {
                    all.push(Line::Note(row.message.clone()));
                }
            }
        }
    }
}

/// `text` broken into lines of at most `width` columns, so nothing of it is cut.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > width {
            lines.push(String::new());
            used = 0;
        }
        if let Some(line) = lines.last_mut() {
            line.push(c);
        }
        used += w;
    }
    lines
}
