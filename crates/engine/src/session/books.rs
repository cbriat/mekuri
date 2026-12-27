//! Ebooks: the text size they are laid out at, and laying an open one out again.

use super::{DocId, OpenError, Session};

impl Session {
    /// The body text size ebooks are laid out at, points.
    pub fn book_text_size(&self) -> f64 {
        self.book_text_size.unwrap_or(pdfcraft_ebook::DEFAULT_TEXT_SIZE)
    }

    /// Lay ebooks out at `size` points from now on, within [`pdfcraft_ebook::TEXT_SIZES`]. Books
    /// already open keep their pages until [`Session::relayout_book`].
    pub fn set_book_text_size(&mut self, size: f64) {
        if size.is_finite() {
            self.book_text_size = Some(size.clamp(*pdfcraft_ebook::TEXT_SIZES.start(), *pdfcraft_ebook::TEXT_SIZES.end()));
        }
    }

    /// Lay ebook `id` out again at the session's text size, in place: its tab keeps it. Nothing
    /// happens to a document that isn't a book, nor to one already at that size.
    pub fn relayout_book(&mut self, id: DocId) -> Result<bool, OpenError> {
        let Some(book) = self.get(id).and_then(|d| d.book.clone()) else { return Ok(false) };
        if book.text_size == self.book_text_size() {
            return Ok(false);
        }
        self.reload(id, book.original.clone())?;
        Ok(true)
    }
}
