//! Spelling as you type: in the boxes where people write into a document (comments and replies,
//! form fields, edited and added text) a word the dictionary doesn't know gets a red wavy
//! underline, and the box's right-click menu offers corrections and Add to dictionary.

use std::sync::atomic::{AtomicBool, Ordering};

use egui::text::CCursor;
use egui::{Color32, Pos2, Stroke, pos2};
use pdfcraft_engine::spelling::{self, Misspelling};

/// Edit ▸ Check spelling as you type (on by default).
static ENABLED: AtomicBool = AtomicBool::new(true);

pub(crate) fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub(crate) fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// The user dictionary: words added with Add to dictionary, beside the app's other data
/// (desktop only), read the first time a box is checked.
static USER_WORDS: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();

fn user_words() -> Option<&'static std::path::PathBuf> {
    USER_WORDS
        .get_or_init(|| {
            let path = crate::persist::recovery::RecoveryStore::default_dir()?.parent()?.join("dictionary.txt");
            spelling::load_user_words(&path);
            Some(path)
        })
        .as_ref()
}

fn hash(text: &str, lang: Option<&str>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    lang.hash(&mut h);
    h.finish()
}

/// The misspellings of `text`, checked again only when it changes.
fn misspellings(ctx: &egui::Context, id: egui::Id, text: &str, lang: Option<&str>) -> Vec<Misspelling> {
    let key = id.with("spelling");
    let h = hash(text, lang);
    if let Some((seen, found)) = ctx.data(|d| d.get_temp::<(u64, std::sync::Arc<Vec<Misspelling>>)>(key))
        && seen == h
    {
        return found.to_vec();
    }
    let found = std::sync::Arc::new(spelling::misspellings(text, lang));
    ctx.data_mut(|d| d.insert_temp(key, (h, found.clone())));
    found.to_vec()
}

fn wave(painter: &egui::Painter, from: Pos2, to_x: f32, color: Color32) {
    let mut points = Vec::new();
    let (mut x, mut up) = (from.x, true);
    while x <= to_x {
        points.push(pos2(x, if up { from.y - 1.0 } else { from.y + 1.0 }));
        x += 2.0;
        up = !up;
    }
    if points.len() > 1 {
        painter.add(egui::Shape::line(points, Stroke::new(1.0, color)));
    }
}

/// Underline the misspelled words of the box `output` shows, and offer corrections in its
/// right-click menu. Returns whether a correction changed `text`.
pub(crate) fn check(ui: &egui::Ui, output: &egui::text_edit::TextEditOutput, text: &mut String, lang: Option<&str>) -> bool {
    check_laid_out(ui, &output.response.response, &output.galley, output.galley_pos, text, lang)
}

/// [`check`] for a box shown as its response and laid-out text (`galley` drawn at `galley_pos`).
pub(crate) fn check_laid_out(
    ui: &egui::Ui,
    response: &egui::Response,
    galley: &egui::Galley,
    galley_pos: Pos2,
    text: &mut String,
    lang: Option<&str>,
) -> bool {
    if !enabled() {
        return false;
    }
    let _ = user_words();
    let id = response.id;
    let found = misspellings(ui.ctx(), id, text, lang);
    if found.is_empty() {
        return false;
    }
    let painter = ui.painter().with_clip_rect(response.rect.expand(2.0));
    let red = crate::theme::Tokens::get(ui.ctx()).misspelled;
    let char_at = |byte: usize| text.get(..byte).map_or(0, |s| s.chars().count());
    let mut hit: Option<Misspelling> = None;
    let pointer = ui.ctx().pointer_interact_pos();
    for m in &found {
        let a = galley.pos_from_cursor(CCursor::new(char_at(m.range.start)));
        let b = galley.pos_from_cursor(CCursor::new(char_at(m.range.end)));
        // A word divided between rows is underlined on its first row.
        let end_x = if (a.center().y - b.center().y).abs() < 1.0 { b.left() } else { a.right() + 4.0 };
        let base = galley_pos + egui::vec2(0.0, a.bottom() - 1.0);
        wave(&painter, pos2(galley_pos.x + a.left(), base.y), galley_pos.x + end_x, red);
        let word = egui::Rect::from_min_max(galley_pos + a.min.to_vec2(), galley_pos + egui::vec2(end_x, a.bottom()));
        if pointer.is_some_and(|p| word.contains(p)) {
            hit = Some(m.clone());
        }
    }
    // The word under a right-click, kept while its menu is open.
    let menu_key = id.with("spelling-menu");
    if response.secondary_clicked() {
        ui.ctx().data_mut(|d| match &hit {
            Some(m) => {
                d.insert_temp(menu_key, m.clone());
            }
            None => d.remove::<Misspelling>(menu_key),
        });
    }
    let Some(target) = ui.ctx().data(|d| d.get_temp::<Misspelling>(menu_key)) else { return false };
    let mut replaced = false;
    response.context_menu(|ui| {
        let fixes = spelling::suggestions(&target.word, lang, 6);
        if fixes.is_empty() {
            ui.label(egui::RichText::new(tl!("No suggestions")).weak());
        }
        for fix in fixes {
            if ui.button(&fix).clicked() && text.get(target.range.clone()) == Some(target.word.as_str()) {
                text.replace_range(target.range.clone(), &fix);
                replaced = true;
                ui.close();
            }
        }
        ui.separator();
        if ui.button(crate::i18n::fmt(tl!("Add “{word}” to the dictionary"), &[("word", &target.word)])).clicked() {
            spelling::add_word(&target.word);
            if let Some(path) = user_words() {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = spelling::save_user_words(path);
            }
            // Checked again with the word known.
            ui.ctx().data_mut(|d| d.remove::<(u64, std::sync::Arc<Vec<Misspelling>>)>(id.with("spelling")));
            ui.close();
        }
    });
    if replaced {
        ui.ctx().data_mut(|d| d.remove::<Misspelling>(menu_key));
    }
    replaced
}
