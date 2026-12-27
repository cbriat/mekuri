//! Ebooks: View ▸ Book text size lays the open books out again, each reader keeping their place.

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
}
