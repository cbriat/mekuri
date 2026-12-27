//! Edit ▸ Highlights…: the front document's highlights with their notes, newest last. A row's
//! note is edited in place (saved on closing); Go to shows it; × removes it. Export writes them as
//! Markdown beside the document.

use crate::theme::{self, Tokens};
use crate::{PdfCraftApp, widgets};

enum Act {
    Go(usize),
    Remove(usize),
}

/// The window's content and buttons. Returns whether it should close.
pub(crate) fn body(ui: &mut egui::Ui, app: &mut PdfCraftApp) -> bool {
    let t = Tokens::get(ui.ctx());
    ui.label(egui::RichText::new(tl!("Highlights")).font(theme::semibold(18.0)));
    ui.add_space(8.0);
    let Some((_, id)) = app.active_ids() else { return true };
    let Some(items) = app.highlights_of(id).map(|h| h.items.clone()) else {
        ui.label(tl!("Highlights are kept for EPUB, MOBI and DjVu documents that have a file."));
        return widgets::pill_button(ui, tl!("Close"), false).clicked();
    };
    if items.is_empty() {
        ui.label(egui::RichText::new(tl!("No highlights yet: select some words, then Edit ▸ Highlight selection.")).color(t.text_muted));
    }
    let pages: Vec<usize> = items.iter().map(|h| app.highlight_page(h)).collect();
    let mut notes: Vec<String> = items.iter().map(|h| h.note.clone()).collect();
    let mut act = None;
    egui::ScrollArea::vertical().max_height(460.0).show(ui, |ui| {
        for (k, h) in items.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(crate::i18n::fmt(tl!("Page {page}"), &[("page", &(pages[k] + 1).to_string())])).color(t.text_muted).small(),
                );
                if widgets::pill_button(ui, tl!("Go to"), false).clicked() {
                    act = Some(Act::Go(k));
                }
                if widgets::pill_button(ui, tl!("Remove"), false).clicked() {
                    act = Some(Act::Remove(k));
                }
            });
            let quote: String = h.quote.split_whitespace().collect::<Vec<_>>().join(" ");
            ui.label(egui::RichText::new(format!("“{quote}”")).italics());
            let edit = ui.add(egui::TextEdit::multiline(&mut notes[k]).hint_text(tl!("Note")).desired_rows(1).desired_width(f32::INFINITY));
            edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, tl!("Note")));
            ui.separator();
        }
    });
    let mut close = false;
    ui.horizontal(|ui| {
        if !items.is_empty() && widgets::pill_button(ui, tl!("Export as Markdown"), false).clicked() {
            app.export_highlights();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            close = widgets::pill_button(ui, tl!("Close"), true).clicked();
        });
    });
    // Notes as typed, then what a row asked for; the file is written when anything changed.
    let Some(list) = app.highlights_of(id) else { return close };
    let mut changed = false;
    for (h, note) in list.items.iter_mut().zip(notes) {
        if h.note != note {
            h.note = note;
            changed = true;
        }
    }
    match act {
        Some(Act::Remove(k)) if k < list.items.len() => {
            list.items.remove(k);
            changed = true;
        }
        _ => {}
    }
    if changed && let Err(e) = list.save() {
        app.notify_fmt("The highlights couldn't be saved: {e}", &[("e", &e.to_string())]);
    }
    if let Some(Act::Go(k)) = act
        && let Some(&page) = pages.get(k)
        && let Some(i) = app.active
        && let Some(view) = app.views.get_mut(i)
    {
        view.go_to_page(page);
        return true;
    }
    close
}
