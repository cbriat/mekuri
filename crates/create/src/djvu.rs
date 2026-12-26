//! DjVu documents are told apart here so they open for reading (`pdfcraft-render` reads them); they
//! are never converted to PDF.

/// File extensions of DjVu documents.
pub const DJVU_EXTENSIONS: [&str; 2] = ["djvu", "djv"];

/// A DjVu file: `AT&T` and an IFF `FORM` of a single page (`DJVU`) or a document (`DJVM`).
pub(crate) fn is_djvu(bytes: &[u8]) -> bool {
    let form = bytes.strip_prefix(b"AT&T").unwrap_or(bytes);
    form.starts_with(b"FORM") && matches!(form.get(8..12), Some(b"DJVU" | b"DJVM"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn djvu_files_are_told_apart_by_their_header() {
        assert!(super::is_djvu(b"AT&TFORM\0\0\0\x10DJVMDIRM"));
        assert!(super::is_djvu(b"FORM\0\0\0\x10DJVUINFO"));
        assert!(!super::is_djvu(b"AT&TFORM\0\0\0\x10DJVI"));
        assert!(!super::is_djvu(b"%PDF-1.7"));
    }
}
