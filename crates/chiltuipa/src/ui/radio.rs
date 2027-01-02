//! Draws the `:radio` page through `chilpa-chiltuipa-tui-radio`.

use super::{fit, Look};
use crate::app::{radio::RadioMode, App};
use crate::radio;
use ratatui::{layout::Rect, Frame};

/// Draws the `:radio` page into `area`; returns the list area for mouse hit testing.
pub fn draw(frame: &mut Frame, app: &mut App, look: &Look, area: Rect) -> Rect {
    let icons_on = app.icons_on();
    let Some(page) = app.radio_page.as_ref() else { return Rect::default() };
    let raw_title = page.title();
    let title = crate::page_icons::prefix_if_fits(crate::page_icons::PageIcon::Radio, icons_on, &raw_title, usize::from(area.width).saturating_sub(2));
    // The search form draws that sentence itself; the notice stays for the screen reader.
    let drawn = matches!(page.mode, RadioMode::SearchForm { .. }) && page.notice == crate::app::radio::search_form_notice();
    let notice = if drawn { String::new() } else { page.notice.clone() };
    let question = page.question();
    let asking = page.asking();
    let cursor = page.cursor;
    let top = page.top;
    let host = radio::directory_host();
    let summary;
    let head;
    let mode = match &page.mode {
        RadioMode::List => chilpa_chiltuipa_tui_radio::Mode::List,
        RadioMode::ConfirmRemove => chilpa_chiltuipa_tui_radio::Mode::ConfirmRemove,
        RadioMode::Rename { text, at } => chilpa_chiltuipa_tui_radio::Mode::Rename { text, at: *at },
        RadioMode::AddUrl { text, at } => chilpa_chiltuipa_tui_radio::Mode::AddUrl { text, at: *at },
        RadioMode::SearchForm { name, country, genre, field, at } => chilpa_chiltuipa_tui_radio::Mode::SearchForm {
            name,
            country,
            genre,
            field: *field,
            at: at[*field.min(&2)],
        },
        RadioMode::SearchResults { query, rows, cursor, top, busy } => {
            summary = query.summary();
            head = if summary.is_empty() {
                crate::lang::t_args(" Radio Browser ({})", &[&host])
            } else {
                crate::lang::t_args(" Radio Browser ({}) · {}", &[&host, &summary])
            };
            chilpa_chiltuipa_tui_radio::Mode::SearchResults { head: &head, rows, cursor: *cursor, top: *top, busy: *busy }
        }
    };
    let active = app.radio_active_url();
    let view = chilpa_chiltuipa_tui_radio::View {
        title: &title,
        notice: &notice,
        question: &question,
        asking,
        mode,
        stations: &app.stations.items,
        cursor,
        top,
        active_url: active.as_deref(),
        reader: app.reader.on,
        directory_host: &host,
    };
    let looks = chilpa_chiltuipa_tui_radio::Looks { accent: look.accent, dim: look.dim, chosen: look.chosen };
    let list = chilpa_chiltuipa_tui_radio::draw(frame, area, &view, &looks, fit);
    let reader = app.reader.on;
    let stations_len = app.stations.items.len();
    if let Some(page) = &mut app.radio_page {
        match &mut page.mode {
            RadioMode::List | RadioMode::ConfirmRemove => {
                page.top = chilpa_chiltuipa_tui_radio::list_top(page.cursor, page.top, stations_len, usize::from(list.height), reader);
            }
            RadioMode::SearchResults { rows, cursor, top, busy, .. } if !*busy => {
                *top = chilpa_chiltuipa_tui_radio::list_top(*cursor, *top, rows.len(), usize::from(list.height), reader);
            }
            _ => {}
        }
    }
    list
}
