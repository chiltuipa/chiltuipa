//! What the page asks or waits for, in words, for the screen reader: the cursor of a text field or a question is not on a row, so the row
//! logic says nothing there. Never contains a secret's characters.

use crate::form::FormLine;
use crate::{Line, Model, Step, Tab};

impl Model {
    /// The question open, the prompt of a text step, the focused field of a form, or the note of an empty tab; empty when the page is a plain list.
    pub fn prompt(&self) -> String {
        if let Some(q) = &self.shown {
            let mut parts = q.head.clone();
            parts.extend(q.body.iter().cloned());
            parts.push(q.foot.clone());
            return parts.join(" ");
        }
        match &self.step {
            Step::ZipPrompt { .. }
            | Step::ExportPrompt { .. }
            | Step::Repositories { adding: true, .. } => {
                let (all, at) = self.all_lines();
                let upto = at.map_or(all.len(), |a| a + 1);
                all[..upto]
                    .iter()
                    .filter_map(|line| match line {
                        Line::Note(t) | Line::Heading(t) => Some(t.clone()),
                        Line::Form(FormLine::Text { label, .. }) => Some(label.clone()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            }
            Step::Settings => self
                .form
                .as_ref()
                .and_then(|f| {
                    let item = self.snapshot.items.iter().find(|i| i.id == f.id);
                    f.field_prompt(item, !self.snapshot.error.is_empty())
                })
                .unwrap_or_default(),
            Step::List => {
                let (tab, empty) = match self.tab {
                    Tab::Installed => (chilpa_i18n::t("Installed"), self.count() == 0),
                    Tab::Catalog => (
                        chilpa_i18n::t("Catalog"),
                        self.filtered_catalog().is_empty(),
                    ),
                    Tab::Updates => (chilpa_i18n::t("Updates"), self.update_rows().is_empty()),
                };
                if !empty {
                    return String::new();
                }
                let (all, _) = self.all_lines();
                let note = all.into_iter().find_map(|l| match l {
                    Line::Note(t) => Some(t),
                    _ => None,
                });
                note.map(|n| format!("{tab}: {n}")).unwrap_or_default()
            }
            _ => String::new(),
        }
    }
}
