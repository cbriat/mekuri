//! File ▸ Library…: a search box over the whole library's text, the folders it reads (Zotero's
//! storage offered when there is one), and the documents as a grid of covers. A cover opens its
//! document; a search hit opens it at the page.

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use crate::theme::{self, Tokens};
use crate::{PdfCraftApp, widgets};

enum Act {
    Open(PathBuf, Option<usize>),
    AddFolder,
    AddZotero(PathBuf),
    Remove(PathBuf),
    Update,
    Search(String),
}

const CARD_W: f32 = 132.0;
const CARD_H: f32 = 176.0;

/// The window's content and buttons. Returns whether it should close.
pub(crate) fn body(ui: &mut egui::Ui, app: &mut PdfCraftApp) -> bool {
    let t = Tokens::get(ui.ctx());
    let mut act = None;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(tl!("Library")).font(theme::semibold(18.0)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let p = &app.library.progress;
            if p.running.load(Ordering::SeqCst) {
                let (done, total) = (p.done.load(Ordering::SeqCst), p.total.load(Ordering::SeqCst));
                ui.spinner();
                let text = crate::i18n::fmt(tl!("Reading {done} of {total}…"), &[("done", &done.to_string()), ("total", &total.to_string())]);
                ui.label(egui::RichText::new(text).color(t.text_muted))
                    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, tl!("Library progress")));
            } else if widgets::pill_button(ui, tl!("Update"), false).clicked() {
                act = Some(Act::Update);
            }
        });
    });
    ui.add_space(6.0);

    // Search over every document's text.
    let search = ui.add(egui::TextEdit::singleline(&mut app.library.query).hint_text(tl!("Search the library's text")).desired_width(f32::INFINITY));
    search.widget_info(|| egui::WidgetInfo::labeled(egui::Role::SearchInput, true, tl!("Search the library")));
    if search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        act = Some(Act::Search(app.library.query.clone()));
    }
    if app.library.query.trim().is_empty() {
        app.library.hits = None;
    }

    // The folders read.
    egui::CollapsingHeader::new(tl!("Folders")).id_salt("library-folders").default_open(app.library.folders.is_empty()).show(ui, |ui| {
        if app.library.folders.is_empty() {
            ui.label(
                egui::RichText::new(tl!("Add the folders you keep documents in. Their PDFs, EPUBs, MOBI, AZW3 and DjVu files are listed here."))
                    .color(t.text_muted),
            );
        }
        for folder in app.library.folders.clone() {
            ui.horizontal(|ui| {
                ui.label(folder.display().to_string());
                if widgets::pill_button(ui, tl!("Remove"), false).clicked() {
                    act = Some(Act::Remove(folder.clone()));
                }
            });
        }
        ui.horizontal(|ui| {
            if widgets::pill_button(ui, tl!("Add folder…"), false).clicked() {
                act = Some(Act::AddFolder);
            }
            if let Some(zotero) = pdfcraft_engine::library::zotero_storage().filter(|z| !app.library.folders.contains(z))
                && widgets::pill_button(ui, tl!("Add Zotero storage"), false).clicked()
            {
                act = Some(Act::AddZotero(zotero));
            }
        });
    });
    ui.add_space(6.0);

    let lib = app.library.index.lock().map(|l| l.clone()).unwrap_or_default();
    egui::ScrollArea::vertical().max_height(520.0).auto_shrink([false, true]).show(ui, |ui| {
        if let Some((query, hits)) = app.library.hits.clone() {
            if hits.is_empty() {
                ui.label(egui::RichText::new(crate::i18n::fmt(tl!("Nothing in the library matches “{q}”."), &[("q", &query)])).color(t.text_muted));
            }
            for hit in &hits {
                let Some(e) = lib.entries.get(hit.entry) else { continue };
                let title = e.display_title();
                let page = crate::i18n::fmt(tl!("page {page}"), &[("page", &(hit.page + 1).to_string())]);
                let row = ui.add(egui::Button::new(egui::RichText::new(format!("{title} — {page}")).strong()).frame(false));
                row.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, format!("{title}, {page}")));
                if !hit.snippet.is_empty() {
                    ui.label(egui::RichText::new(&hit.snippet).color(t.text_muted).small());
                }
                ui.add_space(4.0);
                if row.clicked() {
                    act = Some(Act::Open(e.path.clone(), Some(hit.page)));
                }
            }
            return;
        }
        if lib.entries.is_empty() && !app.library.folders.is_empty() && !app.library.progress.running.load(Ordering::SeqCst) {
            ui.label(egui::RichText::new(tl!("No documents in these folders.")).color(t.text_muted));
        }
        let per_row = ((ui.available_width() + 12.0) / (CARD_W + 12.0)).floor().max(1.0) as usize;
        let order = lib.sorted();
        for row in order.chunks(per_row) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for &i in row {
                    let e = &lib.entries[i];
                    let title = e.display_title();
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(CARD_W, CARD_H), egui::Sense::click());
                    let resp = resp.on_hover_text(e.path.display().to_string());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &title));
                    let cover_rect = egui::Rect::from_min_size(rect.min, egui::vec2(CARD_W, CARD_H - 34.0));
                    let painter = ui.painter_at(rect);
                    match app.library_cover(ui.ctx(), &e.path) {
                        Some(tex) => {
                            let size = tex.size_vec2();
                            let scale = (cover_rect.width() / size.x).min(cover_rect.height() / size.y);
                            let shown = egui::Rect::from_center_size(cover_rect.center(), size * scale);
                            painter.rect_filled(shown, 2.0, egui::Color32::WHITE);
                            painter.image(
                                tex.id(),
                                shown,
                                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                egui::Color32::WHITE,
                            );
                            painter.rect_stroke(shown, 2.0, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
                        }
                        None => {
                            painter.rect_filled(cover_rect.shrink(8.0), 4.0, t.card);
                            let ext = e.path.extension().map(|x| x.to_string_lossy().to_uppercase()).unwrap_or_default();
                            painter.text(cover_rect.center(), egui::Align2::CENTER_CENTER, ext, theme::semibold(14.0), t.text_muted);
                        }
                    }
                    if resp.hovered() || resp.has_focus() {
                        painter.rect_stroke(rect, 4.0, egui::Stroke::new(2.0, t.accent), egui::StrokeKind::Inside);
                    }
                    let galley = ui.painter().layout(title.clone(), egui::FontId::proportional(12.0), t.text, CARD_W - 4.0);
                    let label_rect = egui::Rect::from_min_size(egui::pos2(rect.min.x + 2.0, cover_rect.max.y + 4.0), egui::vec2(CARD_W - 4.0, 30.0));
                    ui.painter_at(label_rect).galley(label_rect.min, galley, t.text);
                    if resp.clicked() {
                        act = Some(Act::Open(e.path.clone(), None));
                    }
                }
            });
            ui.add_space(10.0);
        }
    });

    let mut close = false;
    ui.horizontal(|ui| {
        let n = lib.entries.len();
        ui.label(egui::RichText::new(crate::i18n::fmt(tl!("{n} documents"), &[("n", &n.to_string())])).color(t.text_muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            close = widgets::pill_button(ui, tl!("Close"), true).clicked();
        });
    });

    match act {
        Some(Act::Open(path, page)) => {
            app.open_from_library(&path, page);
            return true;
        }
        Some(Act::AddFolder) => {
            let dialog = rfd::AsyncFileDialog::new().set_title(tl!("Choose a folder for the library"));
            app.ask_one(crate::pickers::Ask::Folder(dialog), None, |app, dir| app.add_library_folder(dir));
        }
        Some(Act::AddZotero(dir)) => app.add_library_folder(dir),
        Some(Act::Remove(dir)) => app.remove_library_folder(&dir),
        Some(Act::Update) => app.update_library(),
        Some(Act::Search(q)) => app.search_library(&q),
        None => {}
    }
    close
}
