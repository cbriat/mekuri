//! The faces a book is set in: the standard Times family for text, Courier for code (both in
//! WinAnsiEncoding, so readers need no embedded font), the bundled Inter face for letters
//! WinAnsiEncoding lacks (Greek, Cyrillic, most of Latin Extended), the fonts the book itself
//! carries (its `@font-face` rules), and a Chinese or Japanese face for CJK text when the build
//! has one (the optional craft-fonts input).

use std::borrow::Cow;

use pdfcraft_fonts::Std14;

/// Synthetic styles drawn over an own face that lacks them.
pub(crate) const SYNTH_BOLD: u8 = 1;
pub(crate) const SYNTH_ITALIC: u8 = 2;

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
    /// A font program of [`Faces`] (the book's own, or a CJK face), with the styles drawn over it
    /// ([`SYNTH_BOLD`], [`SYNTH_ITALIC`]).
    Own(u8, u8),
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
            Face::Fallback | Face::Own(..) => return None,
        })
    }

    /// The resource name pages use for it.
    pub(crate) fn resource(self) -> String {
        match self {
            Face::Serif => "F1".into(),
            Face::SerifBold => "F2".into(),
            Face::SerifItalic => "F3".into(),
            Face::SerifBoldItalic => "F4".into(),
            Face::Mono => "F5".into(),
            Face::MonoBold => "F6".into(),
            Face::MonoItalic => "F7".into(),
            Face::Fallback => "F8".into(),
            Face::Own(i, _) => format!("B{i}"),
        }
    }

    /// The same face without synthetic styles: one font resource serves them all.
    pub(crate) fn program(self) -> Face {
        match self {
            Face::Own(i, _) => Face::Own(i, 0),
            f => f,
        }
    }

    /// The synthetic styles drawn over it.
    pub(crate) fn synth(self) -> u8 {
        if let Face::Own(_, s) = self { s } else { 0 }
    }
}

/// A font program a book is set in, besides the standard and bundled faces.
pub(crate) struct Program {
    /// The CSS family name it answers to (empty for a CJK face, which isn't asked for by name).
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    pub bytes: Cow<'static, [u8]>,
}

impl Program {
    /// Whether the program can be embedded as it is: a standalone TrueType or OpenType font that
    /// allows embedding.
    pub(crate) fn usable(bytes: &[u8]) -> bool {
        pdfcraft_fonts::embedding::validate(bytes).is_ok()
    }

    fn has(&self, c: char) -> bool {
        use skrifa::MetadataProvider as _;
        skrifa::FontRef::new(&self.bytes).is_ok_and(|f| f.charmap().map(c).is_some_and(|g| g.to_u32() != 0))
    }

    fn width(&self, s: &str, size: f64) -> f64 {
        program_width(&self.bytes, s, size)
    }
}

/// The advance of `s` in the font program `bytes`; a letter it lacks takes the room it would in
/// a CJK font (one em when wide), as the reader's substitute will.
fn program_width(bytes: &[u8], s: &str, size: f64) -> f64 {
    use skrifa::MetadataProvider as _;
    let Ok(font) = skrifa::FontRef::new(bytes) else { return pdfcraft_fonts::cjk_width(s, size) };
    let loc = skrifa::instance::LocationRef::default();
    let upem = f64::from(font.metrics(skrifa::instance::Size::unscaled(), loc).units_per_em.max(1));
    let charmap = font.charmap();
    let advances = font.glyph_metrics(skrifa::instance::Size::unscaled(), loc);
    let mut buf = [0u8; 4];
    s.chars()
        .map(|c| match charmap.map(c).filter(|g| g.to_u32() != 0).and_then(|g| advances.advance_width(g)) {
            Some(w) => f64::from(w) * size / upem,
            None => pdfcraft_fonts::cjk_width(c.encode_utf8(&mut buf), size),
        })
        .sum()
}

/// Every font program a book may be set in, by index ([`Face::Own`]).
#[derive(Default)]
pub(crate) struct Faces {
    pub programs: Vec<Program>,
    /// The CJK faces, the book's language's first: a letter its face lacks is looked for in the
    /// others (a traditional character in a Japanese face, say).
    cjk: Vec<u8>,
}

/// The most own programs a book uses (index space of [`Face::Own`], and memory).
const MAX_PROGRAMS: usize = 64;

impl Faces {
    /// The book's own fonts that can be embedded, and the CJK face for its language when the
    /// build has one.
    pub(crate) fn new(own: Vec<Program>, language: Option<&str>) -> Faces {
        let mut programs: Vec<Program> = own.into_iter().filter(|p| Program::usable(&p.bytes)).take(MAX_PROGRAMS - 1).collect();
        let mut cjk = Vec::new();
        for f in cjk_faces(language).into_iter().filter(|f| Program::usable(f.bytes)) {
            programs.push(Program { family: String::new(), bold: false, italic: false, bytes: Cow::Borrowed(f.bytes) });
            cjk.extend(u8::try_from(programs.len() - 1));
        }
        Faces { programs, cjk }
    }

    /// The advance of `s` in `face` at `size` points.
    pub(crate) fn width(&self, face: Face, s: &str, size: f64) -> f64 {
        match face {
            Face::Own(i, _) => self.programs.get(usize::from(i)).map_or_else(|| Std14::TimesRoman.text_width(s, size), |p| p.width(s, size)),
            Face::Fallback => program_width(pdfcraft_fonts::INTER_REGULAR, s, size),
            f => f.std14().map_or(0.0, |std| std.text_width(s, size)),
        }
    }

    /// The book's own face for CSS family `family`, styled as close to `bold` and `italic` as
    /// it has, the rest drawn over it.
    pub(crate) fn named(&self, family: &str, bold: bool, italic: bool) -> Option<Face> {
        let family = family.trim().trim_matches(['"', '\'']);
        let (i, p) = self
            .programs
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.family.is_empty() && p.family.eq_ignore_ascii_case(family))
            .max_by_key(|(_, p)| (u8::from(p.bold == bold) * 2) + u8::from(p.italic == italic))?;
        let synth = if bold && !p.bold { SYNTH_BOLD } else { 0 } | if italic && !p.italic { SYNTH_ITALIC } else { 0 };
        Some(Face::Own(u8::try_from(i).ok()?, synth))
    }

    /// Whether `face` draws `c`.
    pub(crate) fn has(&self, face: Face, c: char) -> bool {
        match face {
            Face::Own(i, _) => self.programs.get(usize::from(i)).is_some_and(|p| p.has(c)),
            Face::Fallback => true,
            _ => standard(c),
        }
    }

    /// A face for a letter neither the standard faces nor the chosen one draw: the first CJK face
    /// that has it for CJK text, else one of the book's own fonts that has it, else Inter.
    pub(crate) fn covering(&self, c: char, bold: bool, italic: bool) -> Face {
        let synth = if bold { SYNTH_BOLD } else { 0 } | if italic { SYNTH_ITALIC } else { 0 };
        if is_cjk(c)
            && let Some(&i) = self.cjk.iter().find(|&&i| self.programs.get(usize::from(i)).is_some_and(|p| p.has(c)))
        {
            return Face::Own(i, synth & SYNTH_BOLD);
        }
        if !is_cjk(c) && pdfcraft_fonts::face_has(pdfcraft_fonts::INTER_REGULAR, c) {
            return Face::Fallback;
        }
        for (i, p) in self.programs.iter().enumerate() {
            if !p.family.is_empty()
                && p.has(c)
                && let Ok(i) = u8::try_from(i)
            {
                return Face::Own(i, synth);
            }
        }
        Face::Fallback
    }
}

/// The craft-fonts faces for a book's Chinese, Japanese or Korean text, best first: a face for
/// the script its language is written in (Japanese when it names none), then the faces of the
/// other scripts, for the letters the first lacks. A face cut to the interface's letters (`… UI`)
/// comes last. Empty in a build without craft-fonts.
fn cjk_faces(language: Option<&str>) -> Vec<&'static pdfcraft_fonts::CraftFont> {
    use pdfcraft_fonts::CraftFont;
    let l = language.unwrap_or_default().to_ascii_lowercase();
    let first = if l.starts_with("ko") {
        "Kore"
    } else if l.starts_with("zh") && ["hant", "-tw", "-hk", "-mo"].iter().any(|s| l.contains(s)) {
        "Hant"
    } else if l.starts_with("zh") {
        "Hans"
    } else {
        "Jpan"
    };
    let script = |f: &CraftFont, s: &str| f.covers(s) || (s == "Kore" && f.covers("Hang"));
    let mut order = vec![first];
    // Traditional Chinese reads best in a Japanese face (its kanji keep the traditional forms),
    // then in a Simplified one; Simplified, Japanese and Korean fall back the other way round.
    order.extend(["Jpan", "Hant", "Hans", "Kore"].into_iter().filter(|s| *s != first));
    let mut out: Vec<&'static CraftFont> = Vec::new();
    // The Japanese document face first among the Japanese ones (Shippori Mincho).
    let japanese = pdfcraft_fonts::document_japanese_font();
    for cut in [false, true] {
        for s in &order {
            let mut faces: Vec<&'static CraftFont> =
                pdfcraft_fonts::CRAFT_FONTS.iter().filter(|f| script(f, s) && f.style == "Regular" && f.family.ends_with(" UI") == cut).collect();
            faces.sort_by_key(|f| !japanese.is_some_and(|j| std::ptr::eq(*f, j)));
            for f in faces {
                if !out.iter().any(|o| std::ptr::eq(*o, f)) {
                    out.push(f);
                }
            }
        }
    }
    out
}

/// Whether the standard faces draw `c` (WinAnsiEncoding holds it).
pub(crate) fn standard(c: char) -> bool {
    pdfcraft_fonts::win_ansi_byte(c).is_some()
}

/// What is drawn for `c`: typographic spaces and joiners as a space or nothing, a soft hyphen as
/// nothing (the layout hyphenates on its own), a non-breaking space as a space the line won't
/// break at.
pub(crate) fn drawn(c: char) -> Option<char> {
    match c {
        '\u{ad}' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' | '\u{feff}' => None,
        '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}' => Some(' '),
        c if c.is_control() => None,
        c => Some(c),
    }
}

/// Chinese, Japanese and Korean letters and their full-width punctuation: text written without
/// spaces, which a line may break between (almost) any two of.
pub(crate) fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{1100}'..='\u{115f}'
        | '\u{2e80}'..='\u{303e}'
        | '\u{3041}'..='\u{33ff}'
        | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}'
        | '\u{a000}'..='\u{a4cf}'
        | '\u{ac00}'..='\u{d7a3}'
        | '\u{f900}'..='\u{faff}'
        | '\u{fe30}'..='\u{fe4f}'
        | '\u{ff00}'..='\u{ff60}'
        | '\u{ffe0}'..='\u{ffe6}'
        | '\u{20000}'..='\u{3fffd}'
    )
}

/// CJK punctuation and small kana a line must not start with (the closing marks, the small
/// letters and the prolonged sound mark), and Latin closing marks.
pub(crate) fn no_break_before(c: char) -> bool {
    "、。，．：；？！）」』】〕〉》〙〗｝］…‥ーぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶ々〻・゠〜’”%),.:;!?]}".contains(c)
}

/// Opening marks a line must not end with.
pub(crate) fn no_break_after(c: char) -> bool {
    "（「『【〔〈《〘〖｛［‘“([{".contains(c)
}
