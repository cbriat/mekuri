//! Ebooks: View ▸ Books ▸ text size lays the open books out again, each reader keeping their
//! place; two-page spreads show them as an open book, the cover on its own.

use crate::PdfCraftApp;

impl PdfCraftApp {
    /// Lay ebooks out at `size` points from now on, and the open ones again now. Each tab stays
    /// as far through its book as it was.
    pub(crate) fn set_book_text_size(&mut self, size: f64) {
        self.session.set_book_text_size(size);
        let size = self.session.book_text_size();
        for i in 0..self.views.len() {
            let Some(id) = self.views.get(i).map(|v| v.id) else { continue };
            let Some(before) = self.session.get(id).filter(|d| d.is_book()).map(|d| d.info.pages.len()) else { continue };
            let through = self.views.get(i).map_or(0.0, |v| v.current as f64 / before.max(1) as f64);
            match self.session.relayout_book(id) {
                Ok(true) => {
                    if let (Some(view), Some(doc)) = (self.views.get_mut(i), self.session.get(id)) {
                        view.document_replaced(&doc.info);
                        let pages = doc.info.pages.len();
                        view.go_to_page(((through * pages as f64).round() as usize).min(pages.saturating_sub(1)));
                    }
                }
                Ok(false) => {}
                Err(e) => {
                    let name = self.session.get(id).map(|d| d.name.clone()).unwrap_or_default();
                    self.notify_fmt("Couldn't lay {name} out again: {e}", &[("name", &name), ("e", &e.to_string())]);
                }
            }
        }
        self.notify_fmt("Book text: {size} pt", &[("size", &format!("{size:.0}"))]);
    }

    /// Show books as two-page spreads (the cover on its own) from now on, and the open ones now;
    /// off, they go back to one page at a time.
    pub(crate) fn set_book_spreads(&mut self, on: bool) {
        self.book_spreads = on;
        for i in 0..self.views.len() {
            let Some(id) = self.views.get(i).map(|v| v.id) else { continue };
            if self.session.get(id).is_some_and(|d| d.is_book()) {
                self.show_book_spreads(i);
            }
        }
        self.notify_tr(if on { "Books are shown as two-page spreads" } else { "Books are shown one page at a time" });
    }

    /// Lays view `i` (a book) out as the spreads setting asks.
    pub(crate) fn show_book_spreads(&mut self, i: usize) {
        use crate::canvas::PageLayout;
        let on = self.book_spreads;
        if let Some(view) = self.views.get_mut(i) {
            view.set_layout(if on { PageLayout::TwoUp } else { PageLayout::Single });
            view.set_cover(on);
        }
    }
}
