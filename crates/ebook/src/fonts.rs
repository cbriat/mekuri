//! The faces a book is set in: the standard Times family for text, Courier for code (both in
//! WinAnsiEncoding, so readers need no embedded font), and the bundled Inter face for letters
//! WinAnsiEncoding lacks (Greek, Cyrillic, most of Latin Extended).

use pdfcraft_fonts::Std14;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Face {
    Serif,
    SerifBold,
    SerifItalic,
    SerifBoldItalic,
    Mono,
    MonoBold,
    MonoItalic,
    /// The embedded Inter face, Regular.
    Fallback,
}

impl Face {
    pub(crate) const ALL: [Face; 8] =
        [Face::Serif, Face::SerifBold, Face::SerifItalic, Face::SerifBoldItalic, Face::Mono, Face::MonoBold, Face::MonoItalic, Face::Fallback];

    pub(crate) fn pick(bold: bool, italic: bool, code: bool) -> Face {
        match (code, bold, italic) {
            (true, true, _) => Face::MonoBold,
            (true, false, true) => Face::MonoItalic,
            (true, false, false) => Face::Mono,
            (false, true, true) => Face::SerifBoldItalic,
            (false, true, false) => Face::SerifBold,
            (false, false, true) => Face::SerifItalic,
            (false, false, false) => Face::Serif,
        }
    }

    pub(crate) fn std14(self) -> Option<Std14> {
        Some(match self {
            Face::Serif => Std14::TimesRoman,
            Face::SerifBold => Std14::TimesBold,
            Face::SerifItalic => Std14::TimesItalic,
            Face::SerifBoldItalic => Std14::TimesBoldItalic,
            Face::Mono => Std14::Courier,
            Face::MonoBold => Std14::CourierBold,
            Face::MonoItalic => Std14::CourierOblique,
            Face::Fallback => return None,
        })
    }

    /// The resource name pages use for it.
    pub(crate) fn resource(self) -> &'static str {
        match self {
            Face::Serif => "F1",
            Face::SerifBold => "F2",
            Face::SerifItalic => "F3",
            Face::SerifBoldItalic => "F4",
            Face::Mono => "F5",
            Face::MonoBold => "F6",
            Face::MonoItalic => "F7",
            Face::Fallback => "F8",
        }
    }

    /// The advance of `s` at `size` points.
    pub(crate) fn width(self, s: &str, size: f64) -> f64 {
        match self.std14() {
            Some(f) => f.text_width(s, size),
            None => pdfcraft_fonts::inter_width(s, size),
        }
    }
}

/// Whether the standard faces draw `c` (WinAnsiEncoding holds it).
pub(crate) fn standard(c: char) -> bool {
    pdfcraft_fonts::win_ansi_byte(c).is_some()
}

/// What is drawn for `c`: typographic spaces and joiners as a space or nothing, a soft hyphen as
/// nothing (no hyphenation here), a non-breaking space as a space the line won't break at.
pub(crate) fn drawn(c: char) -> Option<char> {
    match c {
        '\u{ad}' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' | '\u{feff}' => None,
        '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}' => Some(' '),
        c if c.is_control() => None,
        c => Some(c),
    }
}
