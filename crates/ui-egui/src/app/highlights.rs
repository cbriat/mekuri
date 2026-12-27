//! Highlights and notes in documents Mekuri reads but doesn't edit (EPUB, MOBI, DjVu): Edit ▸
//! Highlight selection marks the selected words, kept beside the file
//! (`crate::persist::highlights`); Edit ▸ Highlights… lists them with their notes, goes to one,
//! and exports them as Markdown. On each frame the highlights on the pages shown are found by their
//! words and drawn.

use std::collections::HashMap;
use std::path::Path;

use pdfcraft_engine::DocId;

use crate::PdfCraftApp;
use crate::persist::highlights::{Highlight, Highlights, rects};

/// How many pages either side of where a highlight is expected it is looked for.
const NEAR: usize = 3;

impl PdfCraftApp {
    /// The highlights of document `id`, read from beside its file the first time.
    pub(crate) fn highlights_of(&mut self, id: DocId) -> Option<&mut Highlights> {
        let doc = self.session.get(id).filter(|d| d.reads_only())?;
        let path = doc.path.clone()?;
        Some(self.highlights.entry(id).or_insert_with(|| Highlights::open(Path::new(&path))))
    }

    /// Edit ▸ Highlight selection: keep the words selected on one page.
    pub(crate) fn highlight_selection(&mut self) {
        let Some((index, id)) = self.active_ids() else { return };
        let Some(view) = self.views.get(index) else { return };
        let Some((page, text, glyphs)) = view.selected_glyphs() else {
            self.notify_tr("Select some words on one page to highlight them.");
            return;
        };
        let pages = view.page_count();
        let (Some(&first), Some(&last)) = (glyphs.iter().min(), glyphs.iter().max()) else { return };
        let Some(made) = Highlight::of(&text, first..last + 1, page, pages) else { return };
        let Some(list) = self.highlights_of(id) else {
            self.notify_tr("Highlights are kept beside the file: this document has none.");
            return;
        };
        list.items.push(made);
        let saved = list.save();
        if let Some(view) = self.views.get_mut(index) {
            view.clear_selection();
        }
        if let Err(e) = saved {
            self.notify_fmt("The highlight couldn't be saved: {e}", &[("e", &e.to_string())]);
        }
    }

    /// The highlights on the pages the front tab shows, for the page view to draw (each frame).
    pub(crate) fn find_highlights(&mut self) {
        let Some((index, id)) = self.active_ids() else { return };
        if !self.session.get(id).is_some_and(|d| d.reads_only()) {
            return;
        }
        let Some(list) = self.highlights_of(id).map(|h| h.items.clone()) else { return };
        let Some(view) = self.views.get_mut(index) else { return };
        let mut marks: HashMap<usize, Vec<[f32; 4]>> = HashMap::new();
        if !list.is_empty() {
            let pages = view.page_count();
            let shown: Vec<usize> = view.visible_page_rects().into_iter().map(|(p, _)| p).collect();
            for &p in &shown {
                let Some(text) = view.texts.get(&p).cloned() else { continue };
                for h in &list {
                    let expected = h.expected_page(pages);
                    if p + NEAR < expected || p > expected + NEAR {
                        continue;
                    }
                    if let Some(range) = h.find_in(&text) {
                        marks.entry(p).or_default().extend(rects(&text, range));
                    }
                }
            }
        }
        view.reading_marks = marks;
    }

    /// Where highlight `h` is in the front tab now: the page it is found on, else where it is expected.
    pub(crate) fn highlight_page(&self, h: &Highlight) -> usize {
        let Some(view) = self.active.and_then(|i| self.views.get(i)) else { return h.page };
        let expected = h.expected_page(view.page_count());
        (expected.saturating_sub(NEAR)..=expected + NEAR)
            .find(|p| view.texts.get(p).is_some_and(|t| h.find_in(t).is_some()))
            .unwrap_or(expected)
            .min(view.page_count().saturating_sub(1))
    }

    /// Write the front document's highlights as Markdown beside it, and say where.
    pub(crate) fn export_highlights(&mut self) {
        let Some((_, id)) = self.active_ids() else { return };
        let (title, path) = match self.session.get(id) {
            Some(d) => (d.info.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| d.name.clone()), d.path.clone()),
            None => return,
        };
        let Some(path) = path else { return };
        let Some(list) = self.highlights_of(id).cloned() else { return };
        let md = list.markdown(&title, &|h| self.highlight_page(h));
        let mut name = Path::new(&path).file_name().unwrap_or_default().to_os_string();
        name.push(".highlights.md");
        let out = Path::new(&path).with_file_name(name);
        match std::fs::write(&out, md) {
            Ok(()) => self.notify_fmt("Highlights exported to {file}", &[("file", &out.display().to_string())]),
            Err(e) => self.notify_fmt("The highlights couldn't be exported: {e}", &[("e", &e.to_string())]),
        }
    }
}
