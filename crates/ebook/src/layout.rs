//! The book's flow set on pages: paragraphs broken into lines (greedy, justified when the book's
//! CSS asks), lines placed down the page, a new page for each chapter and where the book breaks
//! one; headings kept with what follows; lists, quotes, code, rules, tables and pictures. Where
//! every link target lands is noted for the links and the outline.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use craft_flow::{FBlock, FTable, Fmt, Inline, Kind, Para};
use craft_wordmodel::Align;
use pdfcraft_cos::{Document, ObjRef};

use crate::book::Book;
use craft_text::hyphen::{Lang, Limits, hyphen_points_in};

use crate::fonts::{self, Face, Faces};
use crate::{EbookError, PAGE};

const MARGIN_X: f64 = 40.0;
const MARGIN_TOP: f64 = 46.0;
const MARGIN_BOTTOM: f64 = 54.0;
/// Where page numbers sit, from the page's bottom edge.
const FOLIO_Y: f64 = 28.0;
/// Line height, as a multiple of the text size.
const LEADING: f64 = 1.36;
/// The most pages a book is laid out on.
const MAX_PAGES: usize = 20_000;

pub(crate) struct Laid {
    pub pages: Vec<Page>,
    /// `(chapter path, id)` → `(page, y)`: where a link target is, `y` from the page's bottom.
    pub anchors: HashMap<(String, String), (usize, f64)>,
    /// A chapter's path → the page it starts on.
    pub chapter_starts: HashMap<String, usize>,
    /// The pictures' XObjects, which [`Draw::Image`] names by index.
    pub images: Vec<ObjRef>,
    /// The font programs text may be set in.
    pub faces: Faces,
    /// The faces pages use that need embedding (Inter, own programs).
    pub embedded: BTreeSet<Face>,
}

#[derive(Default)]
pub(crate) struct Page {
    pub draws: Vec<Draw>,
    pub links: Vec<Link>,
}

/// Something drawn on a page, in PDF coordinates (points, from the bottom left).
pub(crate) enum Draw {
    Text { x: f64, y: f64, face: Face, size: f64, text: String, color: Option<[f32; 3]> },
    Image { x: f64, y: f64, w: f64, h: f64, image: usize },
    Line { x1: f64, y1: f64, x2: f64, y2: f64, width: f64 },
}

pub(crate) struct Link {
    /// `[x1, y1, x2, y2]`.
    pub rect: [f64; 4],
    pub target: Target,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Target {
    Uri(String),
    Inside { path: String, fragment: Option<String> },
}

/// One drawn run of text inside a word.
#[derive(Clone)]
struct Piece {
    face: Face,
    size: f64,
    /// Raised (superscript) or lowered, points.
    rise: f64,
    text: String,
    width: f64,
    link: Option<Arc<str>>,
    color: Option<[f32; 3]>,
}

#[derive(Clone)]
enum Item {
    Word(Vec<Piece>),
    /// A place to break; `width` is drawn when the line goes on (0 after a dash).
    Space {
        width: f64,
    },
    /// A line break the text asks for.
    Break,
    Anchor(String),
    Picture {
        image: usize,
        w: f64,
        h: f64,
    },
    /// A list item's label, hanging before the first line.
    Label(Piece),
}

impl Item {
    fn width(&self) -> f64 {
        match self {
            Item::Word(p) => p.iter().map(|p| p.width).sum(),
            Item::Picture { w, .. } => *w,
            _ => 0.0,
        }
    }
}

struct Line {
    items: Vec<Item>,
    /// The natural width, without the space after the last word.
    width: f64,
    height: f64,
    /// From the line's top to its baseline.
    ascent: f64,
    /// Ends its paragraph or a forced break: not justified.
    last: bool,
}

/// How a paragraph is set.
#[derive(Clone, Copy)]
struct Style {
    size: f64,
    bold: bool,
    italic: bool,
    code: bool,
    align: Align,
}

struct Ctx<'d> {
    doc: &'d mut Document,
    body: f64,
    pages: Vec<Page>,
    /// Distance from the page's top to where the next line goes.
    cursor: f64,
    /// Something has been drawn on the current page.
    used: bool,
    chapter: String,
    anchors: HashMap<(String, String), (usize, f64)>,
    /// Anchors met before anything was drawn for them: placed with the next line.
    pending: Vec<String>,
    chapter_starts: HashMap<String, usize>,
    images: Vec<ObjRef>,
    /// A picture's bytes (by address) → its XObject and size, or `None` when it can't be drawn.
    image_cache: HashMap<usize, Option<(usize, f64, f64)>>,
    counters: HashMap<(u32, u8), u32>,
    faces: Faces,
    embedded: BTreeSet<Face>,
    /// How the book's words are hyphenated, when its language has patterns.
    hyphen: Option<Lang>,
}

pub(crate) fn lay_out(book: &Book, faces: Faces, body: f64, doc: &mut Document) -> Result<Laid, EbookError> {
    let mut ctx = Ctx {
        doc,
        body,
        pages: vec![Page::default()],
        cursor: MARGIN_TOP,
        used: false,
        chapter: String::new(),
        anchors: HashMap::new(),
        pending: Vec::new(),
        chapter_starts: HashMap::new(),
        images: Vec::new(),
        image_cache: HashMap::new(),
        counters: HashMap::new(),
        faces,
        embedded: BTreeSet::new(),
        hyphen: book.language.as_deref().and_then(Lang::for_language),
    };
    for chapter in &book.chapters {
        if chapter.flow.blocks.is_empty() {
            continue;
        }
        if ctx.used {
            ctx.new_page()?;
        }
        ctx.chapter.clone_from(&chapter.path);
        ctx.chapter_starts.insert(chapter.path.clone(), ctx.pages.len() - 1);
        ctx.counters.clear();
        let frame = Frame { x: MARGIN_X, width: PAGE.0 - 2.0 * MARGIN_X };
        for block in &chapter.flow.blocks {
            ctx.block(block, frame)?;
        }
        ctx.flush_pending();
    }
    // Page numbers, from the second page (the first is usually the cover).
    let folio = (body * 0.8).max(7.0);
    for (i, page) in ctx.pages.iter_mut().enumerate().skip(1) {
        let text = (i + 1).to_string();
        let w = ctx.faces.width(Face::Serif, &text, folio);
        page.draws.push(Draw::Text { x: (PAGE.0 - w) / 2.0, y: FOLIO_Y, face: Face::Serif, size: folio, text, color: Some([0.35, 0.35, 0.35]) });
    }
    Ok(Laid {
        pages: ctx.pages,
        anchors: ctx.anchors,
        chapter_starts: ctx.chapter_starts,
        images: ctx.images,
        faces: ctx.faces,
        embedded: ctx.embedded,
    })
}

/// The horizontal space a block is set in.
#[derive(Clone, Copy)]
struct Frame {
    x: f64,
    width: f64,
}

impl Ctx<'_> {
    fn bottom(&self) -> f64 {
        PAGE.1 - MARGIN_BOTTOM
    }

    fn new_page(&mut self) -> Result<(), EbookError> {
        if self.pages.len() >= MAX_PAGES {
            return Err(EbookError::Layout(format!("the book needs more than {MAX_PAGES} pages")));
        }
        self.pages.push(Page::default());
        self.cursor = MARGIN_TOP;
        self.used = false;
        Ok(())
    }

    fn page(&mut self) -> &mut Page {
        if self.pages.is_empty() {
            self.pages.push(Page::default());
        }
        let last = self.pages.len() - 1;
        &mut self.pages[last]
    }

    /// Anchors waiting for content, placed where the cursor is.
    fn flush_pending(&mut self) {
        let at = (self.pages.len().saturating_sub(1), PAGE.1 - self.cursor + 4.0);
        for id in std::mem::take(&mut self.pending) {
            self.anchors.entry((self.chapter.clone(), id)).or_insert(at);
        }
    }

    fn block(&mut self, block: &FBlock, frame: Frame) -> Result<(), EbookError> {
        match block {
            FBlock::Para(p) => self.para(p, frame),
            FBlock::Table(t) => self.table(t, frame),
        }
    }

    fn style(&self, p: &Para) -> Style {
        let heading = match p.kind {
            Kind::Title => Some(1.7),
            Kind::Heading(1) => Some(1.6),
            Kind::Heading(2) => Some(1.35),
            Kind::Heading(3) => Some(1.18),
            Kind::Heading(_) => Some(1.06),
            _ => None,
        };
        let code = p.kind == Kind::Code;
        let size = self.body * heading.unwrap_or(if code { 0.85 } else { 1.0 });
        let align = match p.align {
            Some(Align::Distribute) => Align::Justify,
            Some(a) => a,
            None => Align::Left,
        };
        Style { size, bold: heading.is_some(), italic: false, code, align }
    }

    fn para(&mut self, p: &Para, frame: Frame) -> Result<(), EbookError> {
        if p.kind == Kind::Rule {
            return self.rule(frame);
        }
        let style = self.style(p);
        let k = self.body / 12.0;
        let lead = style.size * LEADING;
        let heading = matches!(p.kind, Kind::Heading(_) | Kind::Title);
        if p.page_break && self.used {
            self.new_page()?;
        }
        let mut left = p.spacing.left.map_or(0.0, |v| f64::from(v) * k).clamp(0.0, frame.width / 2.0);
        let mut right = p.spacing.right.map_or(0.0, |v| f64::from(v) * k).clamp(0.0, frame.width / 2.0);
        if p.kind == Kind::Quote && p.spacing.left.is_none() {
            left += 1.5 * self.body;
            right += 1.5 * self.body;
        }
        let mut items = Vec::new();
        // A list starts its numbering again after text that isn't in a list, as `<ol>` does.
        if p.list.is_none() {
            self.counters.clear();
        }
        if let Some(list) = &p.list {
            left += f64::from(list.level.min(6) + 1) * 1.4 * self.body;
            items.push(Item::Label(self.label(list, style)));
        }
        let first = p.spacing.first.map_or(0.0, |v| f64::from(v) * k).clamp(-left, frame.width / 2.0);
        self.items(&p.inlines, style, p.kind == Kind::Code, &mut items);
        let visible = items.iter().any(|i| matches!(i, Item::Word(_) | Item::Picture { .. }));
        if !visible {
            self.pending.extend(items.into_iter().filter_map(|i| if let Item::Anchor(id) = i { Some(id) } else { None }));
            return Ok(());
        }
        let width = (frame.width - left - right).max(self.body * 4.0);
        // Words are divided at line ends in running text, not in headings, code or set-off lines.
        let hyphen = self.hyphen.filter(|_| !heading && !style.code && matches!(style.align, Align::Left | Align::Justify));
        let lines = break_lines(items, width - first.max(0.0), width, style.size, &self.faces, hyphen);
        let height: f64 = lines.iter().map(|l| l.height).sum();
        let indented_first = p.spacing.first.is_some();
        let before = p.spacing.before.map(|v| f64::from(v) * k).unwrap_or(if heading { lead } else { 0.0 });
        let after = p.spacing.after.map(|v| f64::from(v) * k).unwrap_or(if heading {
            lead * 0.5
        } else if indented_first || p.list.is_some() {
            0.0
        } else {
            self.body * 0.5
        });
        if self.used {
            self.cursor += before.clamp(0.0, lead * 3.0);
        }
        // A heading starts a page rather than end one: it keeps three lines of what follows.
        if heading && self.used && self.cursor + height + 3.0 * self.body * LEADING > self.bottom() {
            self.new_page()?;
        }
        let x = frame.x + left;
        for (i, line) in lines.iter().enumerate() {
            if self.cursor + line.height > self.bottom() && self.used {
                self.new_page()?;
            }
            let indent = if i == 0 { first } else { 0.0 };
            self.place_line(line, x + indent, width - indent, style.align);
        }
        self.cursor += after.clamp(0.0, lead * 3.0);
        Ok(())
    }

    fn label(&mut self, list: &craft_flow::ListInfo, style: Style) -> Piece {
        let key = (list.list, list.level);
        // A new item at this level ends the numbering of deeper ones.
        self.counters.retain(|(l, lv), _| *l != list.list || *lv <= list.level);
        let n = self.counters.entry(key).or_insert(list.start.saturating_sub(1));
        *n = n.saturating_add(1);
        let text = if list.ordered { format!("{n}.") } else { "\u{2022}".to_string() };
        let face = Face::pick(false, false, false);
        let width = self.faces.width(face, &text, style.size);
        Piece { face, size: style.size, rise: 0.0, text, width, link: None, color: None }
    }

    fn rule(&mut self, frame: Frame) -> Result<(), EbookError> {
        let lead = self.body * LEADING;
        if self.cursor + lead > self.bottom() {
            self.new_page()?;
        }
        let y = PAGE.1 - self.cursor - lead / 2.0;
        let mid = frame.x + frame.width / 2.0;
        let half = frame.width / 6.0;
        self.page().draws.push(Draw::Line { x1: mid - half, y1: y, x2: mid + half, y2: y, width: 0.6 });
        self.cursor += lead;
        self.used = true;
        Ok(())
    }

    /// The items of `inlines` set in `style`.
    fn items(&mut self, inlines: &[Inline], style: Style, preserve: bool, out: &mut Vec<Item>) {
        for inline in inlines {
            match inline {
                Inline::Text(text, fmt) => self.text_items(text, fmt, style, preserve, out),
                Inline::Control { text, fmt, .. } | Inline::Ruby { base: text, fmt, .. } | Inline::Field { result: text, fmt, .. } => {
                    self.text_items(text, fmt, style, preserve, out);
                }
                Inline::Equation { linear, .. } => self.text_items(linear, &Fmt { italic: true, ..Fmt::default() }, style, preserve, out),
                Inline::Figure(alt) => self.alt_text(alt, style, out),
                Inline::Anchor(id) => out.push(Item::Anchor(id.clone())),
                Inline::Image(img) => match self.picture(img) {
                    Some(item) => out.push(item),
                    None => self.alt_text(&img.alt, style, out),
                },
                _ => {}
            }
        }
    }

    fn alt_text(&mut self, alt: &str, style: Style, out: &mut Vec<Item>) {
        let alt = alt.trim();
        if !alt.is_empty() {
            self.text_items(&format!("[{alt}]"), &Fmt { italic: true, ..Fmt::default() }, style, false, out);
        }
    }

    /// A picture's item: embedded once, sized to what the book asks or its pixels at 96 dpi.
    fn picture(&mut self, img: &craft_flow::Img) -> Option<Item> {
        let key = Arc::as_ptr(&img.data) as usize;
        let known = match self.image_cache.get(&key) {
            Some(known) => *known,
            None => {
                let name = format!("picture.{}", if img.ext.is_empty() { "png" } else { &img.ext });
                let made = pdfcraft_create::image_xobject(self.doc, &name, &img.data).ok().map(|(r, (w, h))| {
                    self.images.push(r);
                    // Pixels at 96 dpi, as a browser shows them, unless the file states its own.
                    let px = craft_flow::image_px(&img.data).map(|(w, h)| (f64::from(w) * 0.75, f64::from(h) * 0.75));
                    let (w, h) = px.unwrap_or((w, h));
                    (self.images.len() - 1, w, h)
                });
                self.image_cache.insert(key, made);
                made
            }
        };
        let (image, natural_w, natural_h) = known?;
        let (mut w, mut h) = if img.w > 0.0 && img.h > 0.0 { (f64::from(img.w), f64::from(img.h)) } else { (natural_w, natural_h) };
        if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
            return None;
        }
        // Never wider than the text, nor taller than the page's text area.
        let max_w = PAGE.0 - 2.0 * MARGIN_X;
        let max_h = PAGE.1 - MARGIN_TOP - MARGIN_BOTTOM - self.body * 2.0;
        let scale = (max_w / w).min(max_h / h).min(1.0);
        w *= scale;
        h *= scale;
        Some(Item::Picture { image, w, h })
    }

    fn text_items(&mut self, text: &str, fmt: &Fmt, style: Style, preserve: bool, out: &mut Vec<Item>) {
        let scale = fmt.size.filter(|s| s.is_finite() && *s > 0.0).map(|s| f64::from(s) / 12.0);
        let mut size = scale.map_or(style.size, |s| (self.body * s).clamp(self.body * 0.5, self.body * 3.0));
        let mut rise = 0.0;
        if fmt.sup || fmt.sub {
            size *= 0.68;
            rise = if fmt.sup { style.size * 0.36 } else { -style.size * 0.14 };
        }
        let (bold, italic, code) = (fmt.bold || style.bold, fmt.italic || style.italic, fmt.code || style.code);
        let base = Face::pick(bold, italic, code);
        // The book's own face for the family its CSS names, where it has one.
        let own = fmt.font.as_deref().filter(|_| !code).and_then(|f| self.faces.named(f, bold, italic));
        let color = fmt.color.map(|c| [f32::from(c.0) / 255.0, f32::from(c.1) / 255.0, f32::from(c.2) / 255.0]).filter(|c| {
            // Light text was meant for a dark background, which isn't drawn.
            0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2] < 0.75
        });
        let piece = |face: Face| Piece { face, size, rise, text: String::new(), width: 0.0, link: fmt.link.clone(), color };
        let mut word: Vec<Piece> = Vec::new();
        let faces = &self.faces;
        let end_word = |word: &mut Vec<Piece>, out: &mut Vec<Item>| {
            if !word.is_empty() {
                for p in word.iter_mut() {
                    p.width = faces.width(p.face, &p.text, p.size);
                }
                out.push(Item::Word(std::mem::take(word)));
            }
        };
        let space = faces.width(own.unwrap_or(base), " ", size);
        for c in text.chars() {
            match c {
                '\n' => {
                    end_word(&mut word, out);
                    out.push(Item::Break);
                }
                ' ' | '\t' | '\r' | '\u{c}' => {
                    end_word(&mut word, out);
                    // A word split by the markup (`un<i>do</i>`) stays one word; spaces collapse.
                    let repeat = matches!(out.last(), Some(Item::Space { .. }));
                    if preserve || !repeat {
                        let n = if c == '\t' && preserve { 4.0 } else { 1.0 };
                        out.push(Item::Space { width: space * n });
                    }
                }
                '\u{200b}' => {
                    end_word(&mut word, out);
                    out.push(Item::Space { width: 0.0 });
                }
                c => {
                    let Some(d) = fonts::drawn(c) else { continue };
                    let face = match own {
                        Some(o) if faces.has(o, d) => o,
                        _ if fonts::standard(d) => base,
                        _ => faces.covering(d, bold, italic),
                    };
                    if face.std14().is_none() {
                        self.embedded.insert(face.program());
                    }
                    // A word continues across the markup unless a space came between.
                    let continues = word.is_empty()
                        && matches!(out.last(), Some(Item::Word(previous))
                            if !matches!(previous.last(), Some(p) if p.text.ends_with(['-', '\u{2013}', '\u{2014}'])));
                    if continues && let Some(Item::Word(previous)) = out.pop() {
                        word = previous;
                    }
                    // Chinese and Japanese are written without spaces: a line may break between
                    // two of their letters, except before closing marks and small kana, and
                    // after opening marks.
                    if let Some(prev) = word.last().and_then(|p| p.text.chars().last())
                        && (fonts::is_cjk(prev) || fonts::is_cjk(d))
                        && !fonts::no_break_after(prev)
                        && !fonts::no_break_before(d)
                    {
                        end_word(&mut word, out);
                        out.push(Item::Space { width: 0.0 });
                    }
                    match word.last_mut() {
                        Some(p) if p.face == face && p.size == size && p.rise == rise && p.link == fmt.link && p.color == color => p.text.push(d),
                        _ => {
                            let mut p = piece(face);
                            p.text.push(d);
                            word.push(p);
                        }
                    }
                    // A line may break after a dash.
                    if matches!(d, '-' | '\u{2013}' | '\u{2014}') && word.iter().map(|p| p.text.chars().count()).sum::<usize>() > 1 {
                        end_word(&mut word, out);
                        out.push(Item::Space { width: 0.0 });
                    }
                }
            }
        }
        end_word(&mut word, out);
    }

    /// Draws `line` with its top at the cursor, and moves the cursor below it.
    fn place_line(&mut self, line: &Line, x: f64, width: f64, align: Align) {
        let page = self.pages.len() - 1;
        let top = self.cursor;
        let baseline = PAGE.1 - (top + line.ascent);
        let slack = (width - line.width).max(0.0);
        let spaces =
            line.items.iter().enumerate().filter(|(i, it)| matches!(it, Item::Space { width } if *width > 0.0) && *i + 1 < line.items.len()).count();
        let lone_picture = line.items.iter().all(|i| matches!(i, Item::Picture { .. } | Item::Anchor(_) | Item::Space { .. }));
        let (mut pen, extra) = match align {
            _ if lone_picture => (x + slack / 2.0, 0.0),
            Align::Center => (x + slack / 2.0, 0.0),
            Align::Right => (x + slack, 0.0),
            Align::Justify if !line.last && spaces > 0 && slack / spaces as f64 <= line.height * 1.2 => (x, slack / spaces as f64),
            _ => (x, 0.0),
        };
        for id in std::mem::take(&mut self.pending) {
            self.anchors.entry((self.chapter.clone(), id)).or_insert((page, PAGE.1 - top + 4.0));
        }
        let mut draws = Vec::new();
        let mut links: Vec<Link> = Vec::new();
        let chapter = self.chapter.clone();
        let count = line.items.len();
        for (i, item) in line.items.iter().enumerate() {
            match item {
                Item::Word(pieces) => {
                    for p in pieces {
                        draws.push(Draw::Text { x: pen, y: baseline + p.rise, face: p.face, size: p.size, text: p.text.clone(), color: p.color });
                        if let Some(href) = &p.link {
                            let rect = [pen, PAGE.1 - top - line.height, pen + p.width, PAGE.1 - top];
                            push_link(&mut links, rect, target(&chapter, href));
                        }
                        pen += p.width;
                    }
                }
                Item::Space { width } => {
                    if i + 1 < count {
                        // The space is text too, for copying and search.
                        if *width > 0.0
                            && let Some(Draw::Text { text, .. }) = draws.last_mut()
                        {
                            text.push(' ');
                        }
                        pen += width + if *width > 0.0 { extra } else { 0.0 };
                    }
                }
                Item::Picture { image, w, h } => {
                    draws.push(Draw::Image { x: pen, y: baseline, w: *w, h: *h, image: *image });
                    pen += w;
                }
                Item::Label(p) => {
                    draws.push(Draw::Text {
                        x: x - p.width - self.body * 0.5,
                        y: baseline,
                        face: p.face,
                        size: p.size,
                        text: p.text.clone(),
                        color: None,
                    });
                }
                Item::Anchor(id) => {
                    self.anchors.entry((self.chapter.clone(), id.clone())).or_insert((page, PAGE.1 - top + 4.0));
                }
                Item::Break => {}
            }
        }
        let p = self.page();
        p.draws.extend(draws);
        p.links.extend(links);
        self.cursor += line.height;
        self.used = true;
    }

    fn table(&mut self, t: &FTable, frame: Frame) -> Result<(), EbookError> {
        let columns = t.rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return Ok(());
        }
        let given: f64 = t.widths.iter().take(columns).map(|w| f64::from(*w).max(0.0)).sum();
        let widths: Vec<f64> = if t.widths.len() >= columns && given > 0.0 {
            t.widths.iter().take(columns).map(|w| f64::from(*w).max(0.0) / given * frame.width).collect()
        } else {
            vec![frame.width / columns as f64; columns]
        };
        let pad = 3.0;
        let size = self.body * 0.9;
        self.cursor += self.body * 0.4;
        for row in &t.rows {
            // Each cell's lines, set narrower and a little smaller.
            let mut cells: Vec<Vec<(Line, Align)>> = Vec::new();
            for (c, cell) in row.iter().enumerate() {
                let w = widths.get(c).copied().unwrap_or(0.0) - 2.0 * pad;
                let mut lines = Vec::new();
                if !cell.covered && w > size {
                    for block in craft_flow::flatten_tables(&cell.blocks) {
                        if let FBlock::Para(p) = block {
                            let style = Style { size, bold: cell.header || self.style(&p).bold, ..self.style(&p) };
                            let mut items = Vec::new();
                            self.items(&p.inlines, style, p.kind == Kind::Code, &mut items);
                            lines.extend(break_lines(items, w, w, size, &self.faces, None).into_iter().map(|l| (l, style.align)));
                        }
                    }
                }
                cells.push(lines);
            }
            let height = cells.iter().map(|l| l.iter().map(|(l, _)| l.height).sum::<f64>()).fold(0.0, f64::max) + 2.0 * pad;
            if self.cursor + height > self.bottom() && self.used {
                self.new_page()?;
            }
            let top = self.cursor;
            let mut x = frame.x;
            for (c, lines) in cells.iter().enumerate() {
                let w = widths.get(c).copied().unwrap_or(0.0);
                self.cursor = top + pad;
                for (line, align) in lines {
                    self.place_line(line, x + pad, w - 2.0 * pad, *align);
                }
                if !t.borderless {
                    let (y1, y2) = (PAGE.1 - top, PAGE.1 - top - height);
                    let p = self.page();
                    for (xa, ya, xb, yb) in [(x, y1, x + w, y1), (x, y2, x + w, y2), (x, y1, x, y2), (x + w, y1, x + w, y2)] {
                        p.draws.push(Draw::Line { x1: xa, y1: ya, x2: xb, y2: yb, width: 0.4 });
                    }
                }
                x += w;
            }
            self.cursor = top + height;
            self.used = true;
        }
        self.cursor += self.body * 0.4;
        Ok(())
    }
}

/// Adds `rect` to the last link when it continues it on the same line, else a new link.
fn push_link(links: &mut Vec<Link>, rect: [f64; 4], target: Target) {
    if let Some(last) = links.last_mut()
        && last.target == target
        && (last.rect[2] - rect[0]).abs() < 8.0
        && (last.rect[1] - rect[1]).abs() < 0.5
    {
        last.rect[2] = rect[2];
        return;
    }
    links.push(Link { rect, target });
}

/// Where `href`, written in chapter `from`, leads.
fn target(from: &str, href: &str) -> Target {
    let href = href.trim();
    let lower = href.to_ascii_lowercase();
    if ["http://", "https://", "mailto:"].iter().any(|s| lower.starts_with(s)) {
        return Target::Uri(href.to_string());
    }
    let (path, fragment) = href.split_once('#').map_or((href, None), |(p, f)| (p, Some(f)));
    let fragment = fragment.filter(|f| !f.is_empty()).map(str::to_string);
    let path = if path.is_empty() { from.to_string() } else { craft_epub::resolve(craft_epub::dir_of(from), path) };
    Target::Inside { path, fragment }
}

/// `items` broken into lines: the first `first` wide, the others `width` (greedy: as many words
/// as fit). A word that doesn't fit the rest of a line is divided where `hyphen` allows, if its
/// first part fits; a word wider than a line is cut where it fills it.
fn break_lines(items: Vec<Item>, first: f64, width: f64, size: f64, faces: &Faces, hyphen: Option<Lang>) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut current: Vec<Item> = Vec::new();
    let mut used = 0.0;
    let mut pending_space = 0.0;
    let finish = |current: &mut Vec<Item>, used: &mut f64, last: bool, lines: &mut Vec<Line>| {
        while matches!(current.last(), Some(Item::Space { .. })) {
            current.pop();
        }
        if current.iter().any(|i| !matches!(i, Item::Space { .. })) {
            let (height, ascent) = metrics(current, size);
            lines.push(Line { items: std::mem::take(current), width: *used, height, ascent, last });
        }
        current.clear();
        *used = 0.0;
    };
    let mut queue: std::collections::VecDeque<Item> = items.into();
    while let Some(item) = queue.pop_front() {
        let avail = if lines.is_empty() { first } else { width };
        match item {
            Item::Space { width: w } => {
                if !current.is_empty() {
                    pending_space = w;
                    current.push(Item::Space { width: w });
                }
            }
            Item::Break => {
                finish(&mut current, &mut used, true, &mut lines);
                pending_space = 0.0;
            }
            Item::Anchor(_) | Item::Label(_) => current.push(item),
            Item::Picture { w, h, .. } if h > size * 1.6 => {
                // A tall picture is a line of its own.
                finish(&mut current, &mut used, true, &mut lines);
                used = w;
                current.push(item);
                finish(&mut current, &mut used, true, &mut lines);
                pending_space = 0.0;
            }
            item => {
                let w = item.width();
                let has_words = current.iter().any(|i| matches!(i, Item::Word(_) | Item::Picture { .. }));
                if has_words && used + pending_space + w > avail {
                    // The word's first part, with a hyphen, may still fit this line.
                    if let (Some(lang), Item::Word(pieces)) = (hyphen, &item)
                        && let Some((head, tail)) = hyphenate(pieces, avail - used - pending_space, lang, faces)
                    {
                        used += pending_space + head.iter().map(|p| p.width).sum::<f64>();
                        current.push(Item::Word(head));
                        finish(&mut current, &mut used, false, &mut lines);
                        pending_space = 0.0;
                        queue.push_front(Item::Word(tail));
                        continue;
                    }
                    finish(&mut current, &mut used, false, &mut lines);
                    pending_space = 0.0;
                }
                let avail = if lines.is_empty() { first } else { width };
                if w > avail
                    && let Item::Word(pieces) = item
                {
                    if let Some((head, tail)) = hyphen.and_then(|lang| hyphenate(&pieces, avail, lang, faces)) {
                        used = head.iter().map(|p| p.width).sum::<f64>();
                        current.push(Item::Word(head));
                        finish(&mut current, &mut used, false, &mut lines);
                        queue.push_front(Item::Word(tail));
                        pending_space = 0.0;
                        continue;
                    }
                    for part in cut(pieces, avail, faces) {
                        let pw = part.iter().map(|p| p.width).sum::<f64>();
                        if current.iter().any(|i| matches!(i, Item::Word(_))) {
                            finish(&mut current, &mut used, false, &mut lines);
                        }
                        current.push(Item::Word(part));
                        used = pw;
                    }
                } else {
                    used += if has_words { pending_space } else { 0.0 } + w;
                    current.push(item);
                }
                pending_space = 0.0;
            }
        }
    }
    finish(&mut current, &mut used, true, &mut lines);
    lines
}

/// A word divided at its last hyphenation point whose first part, with a hyphen, fits `room`:
/// the first part (hyphen included) and the rest. `None` when no point gives a part that fits.
fn hyphenate(pieces: &[Piece], room: f64, lang: Lang, faces: &Faces) -> Option<(Vec<Piece>, Vec<Piece>)> {
    let text: String = pieces.iter().map(|p| p.text.as_str()).collect();
    if room <= 0.0 || text.len() > 256 {
        return None;
    }
    let points = hyphen_points_in(&text, &Limits::default(), lang);
    for &at in points.iter().rev() {
        let (mut head, tail) = split_pieces(pieces, at, faces);
        let Some(last) = head.last_mut() else { continue };
        // The hyphen goes in the face of the letter before it.
        last.text.push('-');
        last.width = faces.width(last.face, &last.text, last.size);
        if head.iter().map(|p| p.width).sum::<f64>() <= room && !tail.is_empty() {
            return Some((head, tail));
        }
    }
    None
}

/// `pieces` split at byte offset `at` of their joined text, each side's widths measured again.
fn split_pieces(pieces: &[Piece], at: usize, faces: &Faces) -> (Vec<Piece>, Vec<Piece>) {
    let (mut head, mut tail) = (Vec::new(), Vec::new());
    let mut start = 0;
    for p in pieces {
        let end = start + p.text.len();
        if end <= at {
            head.push(p.clone());
        } else if start >= at {
            tail.push(p.clone());
        } else if let (Some(a), Some(b)) = (p.text.get(..at - start), p.text.get(at - start..)) {
            head.push(Piece { text: a.to_string(), width: faces.width(p.face, a, p.size), ..p.clone() });
            tail.push(Piece { text: b.to_string(), width: faces.width(p.face, b, p.size), ..p.clone() });
        } else {
            head.push(p.clone());
        }
        start = end;
    }
    (head, tail)
}

/// A word too wide for a line, cut into parts that each fit `width`.
fn cut(pieces: Vec<Piece>, width: f64, faces: &Faces) -> Vec<Vec<Piece>> {
    let mut parts = vec![Vec::new()];
    let mut used = 0.0;
    for p in pieces {
        let mut run = Piece { text: String::new(), width: 0.0, ..p.clone() };
        for c in p.text.chars() {
            let cw = faces.width(p.face, c.encode_utf8(&mut [0; 4]), p.size);
            if used + cw > width && (used > 0.0) {
                if !run.text.is_empty() {
                    run.width = faces.width(run.face, &run.text, run.size);
                    if let Some(last) = parts.last_mut() {
                        last.push(std::mem::replace(&mut run, Piece { text: String::new(), width: 0.0, ..p.clone() }));
                    }
                }
                parts.push(Vec::new());
                used = 0.0;
            }
            run.text.push(c);
            used += cw;
        }
        if !run.text.is_empty() {
            run.width = faces.width(run.face, &run.text, run.size);
            if let Some(last) = parts.last_mut() {
                last.push(run);
            }
        }
    }
    parts.retain(|p| !p.is_empty());
    parts
}

/// A line's height and the distance from its top to its baseline.
fn metrics(items: &[Item], size: f64) -> (f64, f64) {
    let mut above: f64 = size * 0.8 + size * (LEADING - 1.0) / 2.0;
    let mut below: f64 = size * 0.2 + size * (LEADING - 1.0) / 2.0;
    for item in items {
        match item {
            Item::Word(pieces) => {
                for p in pieces {
                    let gap = p.size * (LEADING - 1.0) / 2.0;
                    above = above.max(p.size * 0.8 + gap + p.rise.max(0.0));
                    below = below.max(p.size * 0.2 + gap - p.rise.min(0.0));
                }
            }
            Item::Picture { h, .. } => above = above.max(*h + size * 0.2),
            _ => {}
        }
    }
    (above + below, above)
}
