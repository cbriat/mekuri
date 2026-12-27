//! Ebooks read as they are. An EPUB has no pages: its text flows to fit the screen. Mekuri lays
//! the book out into book pages in memory when it opens, and shows those pages with the reading
//! tools a PDF has (search, selection, links, outline, print). The file stays an EPUB; nothing is
//! written to disk.
//!
//! - [`book`] reads the package (`craft-epub`), each page's XHTML with its stylesheets
//!   ([`prepare`]) into the flow model (`craft-html`), its pictures and its table of contents.
//! - [`layout`] sets the flow on paperback pages: the book's own fonts where its stylesheets name
//!   them, else Times for the text and Courier for code; Inter for letters WinAnsiEncoding lacks,
//!   a CJK face for Chinese and Japanese when the build has one; English words hyphenated at line
//!   ends; headings, lists, quotes, tables, pictures and notes.
//! - [`pdf`] writes the pages, their links and the outline as an in-memory PDF.

mod book;
mod font_faces;
mod fonts;
mod layout;
mod mobi;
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
    #[error("this is not a readable ebook ({0})")]
    NotEbook(String),
    #[error("this ebook is protected by DRM: only the shop's own reading app can open it")]
    Drm,
    #[error("this ebook has fixed-layout pages, which Mekuri doesn't read yet")]
    FixedLayout,
    #[error("this ebook has no pages to read")]
    Empty,
    #[error("this ebook can't be read yet: {0}")]
    Unsupported(String),
    #[error("the book could not be laid out ({0})")]
    Layout(String),
}

/// Does `bytes` look like an EPUB package (a ZIP whose first entry is the EPUB `mimetype`)?
pub fn is_epub(bytes: &[u8]) -> bool {
    craft_epub::is_epub(bytes)
}

/// Does `bytes` look like a Kindle book (MOBI, AZW3, AZW, PRC: a `BOOKMOBI` Palm database)?
pub fn is_kindle(bytes: &[u8]) -> bool {
    mobi::is_mobi(bytes)
}

/// Does `bytes` look like an ebook Mekuri reads ([`is_epub`] or [`is_kindle`])?
pub fn is_ebook(bytes: &[u8]) -> bool {
    is_epub(bytes) || is_kindle(bytes)
}

/// What kind of ebook `bytes` is, by its format's name: `EPUB`, or `MOBI and AZW3`.
pub fn format_name(bytes: &[u8]) -> &'static str {
    if is_kindle(bytes) { "MOBI and AZW3" } else { "EPUB" }
}

/// The ebook in `bytes` (EPUB or Kindle) laid out on [`PAGE`]s, as PDF bytes.
pub fn ebook_to_pdf(bytes: &[u8], settings: &Settings) -> Result<Vec<u8>, EbookError> {
    let mut book = if is_kindle(bytes) { mobi::read(bytes)? } else { book::read(bytes)? };
    let faces = fonts::Faces::new(std::mem::take(&mut book.fonts), book.language.as_deref());
    let mut doc = pdfcraft_cos::Document::new_empty();
    let laid = layout::lay_out(&book, faces, settings.size(), &mut doc)?;
    pdf::write(doc, &book, &laid)
}
