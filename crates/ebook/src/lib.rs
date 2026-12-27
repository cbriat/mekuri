//! Ebooks read as they are. An EPUB has no pages: its text flows to fit the screen. Mekuri lays
//! the book out into book pages in memory when it opens, and shows those pages with the reading
//! tools a PDF has (search, selection, links, outline, print). The file stays an EPUB; nothing is
//! written to disk.
//!
//! - [`book`] reads the package (`craft-epub`), each page's XHTML with its stylesheets
//!   ([`prepare`]) into the flow model (`craft-html`), its pictures and its table of contents.
//! - [`layout`] sets the flow on paperback pages: Times for the text, Courier for code, Inter for
//!   letters WinAnsiEncoding lacks; headings, lists, quotes, tables, pictures and notes.
//! - [`pdf`] writes the pages, their links and the outline as an in-memory PDF.

mod book;
mod fonts;
mod layout;
mod pdf;
mod prepare;

#[cfg(test)]
mod tests;

/// The page every EPUB is laid out on: 5.5 × 8.5 in, a paperback.
pub const PAGE: (f64, f64) = (396.0, 612.0);

/// The body text size a book is laid out at unless asked otherwise, points.
pub const DEFAULT_TEXT_SIZE: f64 = 11.0;

/// The text sizes a book can be laid out at, points.
pub const TEXT_SIZES: std::ops::RangeInclusive<f64> = 7.0..=24.0;

/// How a book is laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// The body text size, points (clamped to [`TEXT_SIZES`]).
    pub text_size: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self { text_size: DEFAULT_TEXT_SIZE }
    }
}

impl Settings {
    fn size(self) -> f64 {
        if self.text_size.is_finite() { self.text_size.clamp(*TEXT_SIZES.start(), *TEXT_SIZES.end()) } else { DEFAULT_TEXT_SIZE }
    }
}

/// Why a book could not be laid out.
#[derive(Debug, thiserror::Error)]
pub enum EbookError {
    #[error("this is not a readable EPUB book ({0})")]
    NotEpub(String),
    #[error("this EPUB book is protected by DRM: only the shop's own reading app can open it")]
    Drm,
    #[error("this EPUB book has fixed-layout pages, which Mekuri doesn't read yet")]
    FixedLayout,
    #[error("this EPUB book has no pages to read")]
    Empty,
    #[error("the book could not be laid out ({0})")]
    Layout(String),
}

/// Does `bytes` look like an EPUB package (a ZIP whose first entry is the EPUB `mimetype`)?
pub fn is_epub(bytes: &[u8]) -> bool {
    craft_epub::is_epub(bytes)
}

/// The book in `bytes` laid out on [`PAGE`]s, as PDF bytes.
pub fn epub_to_pdf(bytes: &[u8], settings: &Settings) -> Result<Vec<u8>, EbookError> {
    let book = book::read(bytes)?;
    let mut doc = pdfcraft_cos::Document::new_empty();
    let laid = layout::lay_out(&book, settings.size(), &mut doc)?;
    pdf::write(doc, &book, &laid)
}
