//! File ▸ History (⌘Y): every document opened, newest first and grouped by day, with a search
//! field. A row opens its document at the page it was left on; its × removes it from the history
//! (the file itself is untouched). The footer shows `history.json` in Finder for editing by hand
//! and clears the history, after asking. See `crate::persist::history` for the file.

use egui::{Align, Layout, Sense, vec2};

use crate::persist::history::HistoryEntry;
use crate::theme::{self, Tokens};
use crate::{PdfCraftApp, icons, widgets};

/// Most rows drawn at once: a search narrows the rest down.
const SHOWN: usize = 300;
const ROW: f32 = 44.0;

/// The History window's own state.
#[derive(Default)]
pub struct HistoryDraft {
    pub query: String,
    /// Clear History was pressed once: the next press clears.
    confirm_clear: bool,
    /// Put the cursor in the search field (when the window opens).
    pub(crate) focus_search: bool,
}

/// What a row asked for.
enum Act {
    Open(HistoryEntry),
    Remove(HistoryEntry),
}

/// The window's content and buttons. Returns whether it should close.
pub(crate) fn body(ui: &mut egui::Ui, app: &mut PdfCraftApp) -> bool {
    let t = Tokens::get(ui.ctx());
    ui.label(egui::RichText::new(tl!("History")).font(theme::semibold(18.0)));
    ui.add_space(8.0);
    if let Some(e) = &app.history.error {
        let text = crate::i18n::fmt(tl!("The history file can't be read: {error}. Fix it, or clear the history to start it over."), &[("error", e)]);
        ui.label(egui::RichText::new(text).color(ui.visuals().error_fg_color));
        ui.add_space(6.0);
    }
    let search = ui.add(widgets::line(&mut app.history_ui.query).hint_text(tl!("Search history")).desired_width(f32::INFINITY));
    if std::mem::take(&mut app.history_ui.focus_search) {
        search.request_focus();
    }
    ui.add_space(8.0);
    let query = app.history_ui.query.trim().to_lowercase();
    let matching: Vec<&HistoryEntry> = app
        .history
        .entries
        .iter()
        .filter(|e| query.is_empty() || e.name.to_lowercase().contains(&query) || e.path.to_lowercase().contains(&query))
        .collect();
    let total = matching.len();
    let today = chrono::Local::now().date_naive();
    let mut act = None;
    egui::ScrollArea::vertical().max_height(420.0).auto_shrink([false, true]).show(ui, |ui| {
        if matching.is_empty() {
            let empty = if app.history.entries.is_empty() { tl!("Documents you open appear here.") } else { tl!("Nothing in the history matches.") };
            ui.label(egui::RichText::new(empty).color(t.text_muted));
        }
        let mut day = None;
        for entry in matching.into_iter().take(SHOWN) {
            let opened = entry.opened.with_timezone(&chrono::Local);
            if day != Some(opened.date_naive()) {
                day = Some(opened.date_naive());
                let heading = match (today - opened.date_naive()).num_days() {
                    0 => tl!("Today").to_string(),
                    1 => tl!("Yesterday").to_string(),
                    _ => opened.format("%Y-%m-%d").to_string(),
                };
                ui.add_space(6.0);
                widgets::section_title(ui, &heading);
            }
            if let Some(a) = row(ui, &t, entry, &opened.format("%H:%M").to_string()) {
                act = Some(a);
            }
        }
        if total > SHOWN {
            let more = crate::i18n::fmt(
                tl!("{shown} of {total} shown. Search to find the others."),
                &[("shown", &SHOWN.to_string()), ("total", &total.to_string())],
            );
            ui.label(egui::RichText::new(more).color(t.text_muted));
        }
    });
    let mut close = false;
    match act {
        Some(Act::Open(e)) => {
            app.open_path(&format!("{}#page={}", e.path, e.page));
            close = true;
        }
        Some(Act::Remove(e)) => app.history.remove(&e),
        None => {}
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(file) = app.history.file().map(std::path::Path::to_path_buf) {
            let label = if cfg!(target_os = "macos") { tl!("Show File in Finder") } else { tl!("Show File in File Explorer") };
            if widgets::pill_button(ui, label, false).on_hover_text(file.display().to_string()).clicked() {
                if file.exists() {
                    app.reveal_path(&file);
                } else {
                    app.notify_tr("The history file is written once a document has been opened.");
                }
            }
        }
        let clear = if app.history_ui.confirm_clear { tl!("Clear All History") } else { tl!("Clear History…") };
        if ui.add_enabled(!app.history.entries.is_empty() || app.history.error.is_some(), egui::Button::new(clear)).clicked() {
            if app.history_ui.confirm_clear {
                app.history.clear();
                app.history_ui.confirm_clear = false;
            } else {
                app.history_ui.confirm_clear = true;
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::pill_button(ui, tl!("Close"), true).clicked() {
                close = true;
            }
        });
    });
    if app.history_ui.confirm_clear {
        ui.label(egui::RichText::new(tl!("Press Clear All History again to forget every document in it.")).color(t.text_muted));
    }
    if close {
        app.history_ui.confirm_clear = false;
    }
    close
}

/// One document: its name, folder and time, the page it was left on, and its × button.
fn row(ui: &mut egui::Ui, t: &Tokens, e: &HistoryEntry, time: &str) -> Option<Act> {
    let mut act = None;
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 40.0).max(120.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
        let page = crate::i18n::fmt(tl!("page {n}"), &[("n", &e.page.to_string())]);
        let name = format!("{}, {time}, {page}", e.name);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        theme::Press::track(ui, &resp).wash(ui, rect, 8, resp.has_focus());
        let detail = ui.painter().text(
            rect.right_center() - vec2(10.0, 0.0),
            egui::Align2::RIGHT_CENTER,
            format!("{time}  ·  {page}"),
            theme::regular(12.0),
            t.text_muted,
        );
        let text_width = detail.left() - 16.0 - (rect.left() + 12.0);
        let folder = std::path::Path::new(&e.path).parent().map(|p| p.display().to_string()).unwrap_or_default();
        widgets::row_text(ui, rect.min + vec2(12.0, 13.0), e.name.as_str(), theme::medium(13.5), t.text, text_width);
        widgets::row_text(ui, rect.min + vec2(12.0, 30.0), folder, theme::regular(11.0), t.text_faint, text_width);
        if theme::hand(resp).on_hover_text(&e.path).clicked() {
            act = Some(Act::Open(e.clone()));
        }
        let remove = crate::i18n::fmt(tl!("Remove {name} from History"), &[("name", &e.name)]);
        if icons::labeled_button(ui, "x", 28.0, false, &remove, tl!("Remove from History")).clicked() {
            act = Some(Act::Remove(e.clone()));
        }
    });
    act
}
