//! DjVu documents, read as they are: their pages drawn and their text layer read straight from the
//! file, at whatever scale the view asks for, as [`crate::PageRenderer`] draws a PDF's. The decoder
//! is djvu-rs, written in safe Rust from the public DjVu v3 specification.
//!
//! A page's size in points is its size in pixels at its resolution (a 300 dpi letter scan,
//! 2550 × 3300 pixels, is 612 × 792 points), so zoom, fit and print behave as for a PDF of that
//! paper size. A DjVu file is untrusted input: [`LIMITS`] bound it before anything is decoded.

use std::sync::Arc;

use djvu_rs::Rotation;
use djvu_rs::djvu_document::{DjVuBookmark, DjVuDocument, DjVuPage};
use djvu_rs::djvu_render::{RenderOptions, RenderRect, RenderRequest as DjvuRequest};
use djvu_rs::resource_limits::{ParseOptions, ResourceLimits};
use djvu_rs::text::{TextZone, TextZoneKind};

use crate::text::{PageText, TextGlyph};
use crate::{DestView, DocInfo, Link, LinkTarget, OpenError, OutlineItem, PageInfo, Pixels, RenderRequest, RequestKind, Tile};

/// What a DjVu file may hold before it is refused: as many pages as a long book, each at most a
/// large plate scanned at 600 dpi.
const LIMITS: ResourceLimits = ResourceLimits {
    max_file_bytes: Some(2 << 30),
    max_pages: Some(20_000),
    max_components: Some(20_000),
    max_page_pixels: Some(320 << 20),
    max_total_pixels: None,
    max_decoded_bytes: Some(4 << 30),
    max_render_pixels: Some(crate::raster::MAX_PIXELS as u64),
};

/// Decoded pages a renderer keeps for the next request (each worker its own), in bytes.
const CACHE_BYTES: usize = 192 << 20;

/// The deepest bookmark nesting read.
const MAX_OUTLINE_DEPTH: usize = 32;

/// Whether `bytes` are a DjVu document: `AT&T` and an IFF `FORM` of a single page (`DJVU`) or a
/// document (`DJVM`).
pub fn is_djvu(bytes: &[u8]) -> bool {
    let form = bytes.strip_prefix(b"AT&T").unwrap_or(bytes);
    form.starts_with(b"FORM") && matches!(form.get(8..12), Some(b"DJVU" | b"DJVM"))
}

/// The document in `bytes`, within [`LIMITS`]. An indirect document (an index whose pages are
/// files of their own) needs its pages bundled in first ([`bundle_indirect`]).
pub(crate) fn parse(bytes: &[u8]) -> Result<DjVuDocument, String> {
    DjVuDocument::parse_with_options(bytes, &ParseOptions { limits: Some(LIMITS) }).map_err(|e| e.to_string())
}

/// An indirect DjVu document (`index` and a file per page, read by `read`) as one bundled file,
/// which is what the reader opens. `None` when `index` is not an indirect document.
pub fn bundle_indirect(index: &[u8], read: impl Fn(&str) -> std::io::Result<Vec<u8>>) -> Option<Result<Vec<u8>, String>> {
    if !is_djvu(index) {
        return None;
    }
    match djvu_rs::djvu_mut::DjVuDocumentMut::from_indirect_resolved(index, read) {
        Ok(doc) => Some(Ok(doc.into_bytes())),
        Err(djvu_rs::djvu_mut::MutError::NotIndirectDjvm) => None,
        Err(e) => Some(Err(e.to_string())),
    }
}

/// Points per pixel of `page`: 72 over its resolution (300 dpi when it gives none).
fn points_per_pixel(page: &DjVuPage) -> f32 {
    72.0 / f32::from(if page.dpi() == 0 { 300 } else { page.dpi() })
}

/// Clockwise degrees `page` is shown turned by.
fn rotation(page: &DjVuPage) -> u16 {
    match page.rotation() {
        Rotation::None => 0,
        Rotation::Cw90 => 90,
        Rotation::Rot180 => 180,
        Rotation::Ccw90 => 270,
    }
}

/// `page` as the viewer sees it: its displayed size in points, its label and turn.
fn page_info(page: &DjVuPage, label: String) -> PageInfo {
    let k = points_per_pixel(page);
    let (w, h) = (f32::from(page.width()) * k, f32::from(page.height()) * k);
    let turn = rotation(page);
    let (width, height) = if turn.is_multiple_of(180) { (w, h) } else { (h, w) };
    PageInfo { width, height, label, crop: [0.0, 0.0, w, h], rotation: turn }
}

/// The page a DjVu link or bookmark (`#12`, `#page_12`, `#+1`, or a page file's name such as
/// `#p0012.djvu`) goes to, from `from` for a relative one. `ids` are the pages' file names.
fn page_of_url(url: &str, ids: &[String], from: usize) -> Option<usize> {
    let frag = url.strip_prefix('#')?.trim();
    if let Some(n) = frag.strip_prefix('+').and_then(|n| n.parse::<usize>().ok()) {
        return Some(from.saturating_add(n));
    }
    if let Some(n) = frag.strip_prefix('-').and_then(|n| n.parse::<usize>().ok()) {
        return Some(from.saturating_sub(n));
    }
    let number = frag.strip_prefix("page").map(|r| r.trim_start_matches(['_', '=']).trim()).unwrap_or(frag);
    if let Ok(n) = number.parse::<usize>() {
        return Some(n.saturating_sub(1));
    }
    ids.iter().position(|id| id == frag)
}

fn outline(marks: &[DjVuBookmark], ids: &[String], pages: usize, depth: usize) -> Vec<OutlineItem> {
    if depth >= MAX_OUTLINE_DEPTH {
        return Vec::new();
    }
    marks
        .iter()
        .map(|m| {
            let page = page_of_url(&m.url, ids, 0).filter(|&p| p < pages);
            let action = match page {
                None if !m.url.is_empty() && !m.url.starts_with('#') => Some(crate::LinkTarget::Uri(m.url.clone())),
                _ => None,
            };
            OutlineItem {
                title: m.title.clone(),
                page,
                view: DestView::Top,
                action,
                children: outline(&m.children, ids, pages, depth + 1),
                open: false,
                color: None,
                italic: false,
                bold: false,
            }
        })
        .collect()
}

/// The links on page `index` (its map areas with an address), as the viewer follows a PDF's: each
/// over its shape's box in PDF user space (points, y up, as DjVu's own coordinates run), going to
/// a page of this document (`#12`, `#+1`, a page file's name) or to a web address. Lines, which
/// have no area to click, are left out.
fn page_links(page: &DjVuPage, index: usize, ids: &[String], pages: usize) -> Vec<Link> {
    use djvu_rs::annotation::Shape;
    let k = points_per_pixel(page);
    let Ok(areas) = page.hyperlinks() else { return Vec::new() };
    areas
        .into_iter()
        .enumerate()
        .filter_map(|(n, area)| {
            let (x0, y0, x1, y1) = match &area.shape {
                Shape::Rect(r) | Shape::Oval(r) | Shape::Text(r) => (r.x, r.y, r.x.saturating_add(r.width), r.y.saturating_add(r.height)),
                Shape::Poly(points) if points.len() >= 3 => {
                    points.iter().fold((u32::MAX, u32::MAX, 0, 0), |(a, b, c, d), &(x, y)| (a.min(x), b.min(y), c.max(x), d.max(y)))
                }
                _ => return None,
            };
            if x1 <= x0 || y1 <= y0 {
                return None;
            }
            let url = area.url.trim();
            let target = if url.starts_with('#') {
                LinkTarget::Page(page_of_url(url, ids, index).filter(|&p| p < pages)?, DestView::Top)
            } else {
                LinkTarget::Uri(url.to_string())
            };
            let rect = [x0 as f32 * k, y0 as f32 * k, x1 as f32 * k, y1 as f32 * k];
            Some(Link { page: index, index: n, rect, quads: Vec::new(), target })
        })
        .collect()
}

/// What the viewer needs to know of the DjVu document `bytes`: its pages, bookmarks and title.
pub(crate) fn inspect(bytes: &Arc<Vec<u8>>) -> Result<DocInfo, OpenError> {
    let doc = parse(bytes).map_err(|e| OpenError::Unsupported(format!("this DjVu file can't be read ({e})")))?;
    if doc.page_count() == 0 {
        return Err(OpenError::Unsupported("this DjVu file has no pages".into()));
    }
    // Pages are named by their files in a bundle; those names are what links go to.
    let ids: Vec<String> = doc.component_directory().unwrap_or_default().into_iter().filter(|c| c.kind == 'P').map(|c| c.id).collect();
    let mut pages = Vec::with_capacity(doc.page_count());
    let mut links = Vec::new();
    for i in 0..doc.page_count() {
        let page = doc.page(i).map_err(|e| OpenError::Unsupported(format!("page {} of this DjVu file can't be read ({e})", i + 1)))?;
        pages.push(page_info(page, (i + 1).to_string()));
        // A page whose annotations can't be read keeps its pages and text; it has no links.
        links.extend(page_links(page, i, &ids, doc.page_count()));
    }
    let meta = doc.metadata().ok().flatten();
    let mut info = DocInfo {
        pdf_version: "DjVu".into(),
        file_size: bytes.len(),
        outline: outline(doc.bookmarks(), &ids, pages.len(), 0),
        pages,
        links,
        ..DocInfo::default()
    };
    if let Some(meta) = meta {
        info.title = meta.title;
        info.author = meta.author;
        info.subject = meta.subject;
        info.keywords = meta.keywords;
        info.creator = meta.publisher;
    }
    Ok(info)
}

/// Draws the pages and reads the text of one DjVu document for a render worker.
pub(crate) struct DjvuRenderer {
    doc: DjVuDocument,
}

type Rendered = Result<(u32, u32, Pixels, Option<Arc<PageText>>), (String, bool)>;

impl DjvuRenderer {
    pub(crate) fn new(bytes: &[u8]) -> Result<Self, String> {
        parse(bytes).map(|doc| Self { doc })
    }

    pub(crate) fn page_count(&self) -> usize {
        self.doc.page_count()
    }

    pub(crate) fn render(&self, req: RenderRequest) -> Rendered {
        let page = self.doc.page(req.page).map_err(|e| (e.to_string(), false))?;
        let out = match req.kind {
            RequestKind::Pixels => self.pixels(page, req),
            RequestKind::Text => Ok((0, 0, Pixels::default(), Some(Arc::new(text(page))))),
        };
        // Keep the decoded layers of this page and its neighbours for the next requests, within
        // the cache's bytes.
        let near: Vec<usize> = (req.page.saturating_sub(1)..=req.page.saturating_add(1)).collect();
        self.doc.enforce_cache_budget(CACHE_BYTES, &near);
        out
    }

    /// The page, or the `tile` of it, at `scale` device pixels per point.
    fn pixels(&self, page: &DjVuPage, req: RenderRequest) -> Rendered {
        let k = points_per_pixel(page);
        let (w_pt, h_pt) = (f32::from(page.width()) * k, f32::from(page.height()) * k);
        let scale = crate::raster::effective_scale(w_pt, h_pt, req.scale);
        // The compositor's size is the page's in its own orientation; the result is turned.
        let (width, height) = (crate::raster::device_pixels(w_pt, scale), crate::raster::device_pixels(h_pt, scale));
        let options = RenderOptions { width, height, permissive: true, mask_aa: true, ..RenderOptions::default() };
        let mut request = DjvuRequest::new(options);
        if let Some(Tile { x, y, w, h }) = req.tile {
            request = request.region(RenderRect { x, y, width: w, height: h });
        }
        let pixmap = request.pixmap(page).map_err(|e| (e.to_string(), false))?;
        let words: Vec<u32> = pixmap.data.chunks_exact(4).map(|p| u32::from_ne_bytes([p[0], p[1], p[2], p[3]])).collect();
        Ok((pixmap.width, pixmap.height, Pixels::from(words), None))
    }
}

/// The page's text layer as the viewer reads text: a glyph per character in reading order, with
/// its box in points from the page's top-left, its line, and the word breaks. Empty without a
/// text layer.
///
/// Text layers differ in how far down they go. A word or character with a box of its own keeps
/// it; words that only repeat their line's box share it, character by character. A line stored as
/// pieces side by side (OCR tools often cut one at a capital) is read as one, with a space only
/// where the pieces don't make one word.
fn text(page: &DjVuPage) -> PageText {
    let mut out = PageText::default();
    let Ok(Some(layer)) = page.text_layer() else { return out };
    let k = points_per_pixel(page);
    let (w_pt, h_pt) = (f32::from(page.width()) * k, f32::from(page.height()) * k);
    let turn = rotation(page);
    // A point on the page as stored (points from its top-left) → as shown, turned `turn`.
    let show = move |x: f32, y: f32| -> [f32; 2] {
        match turn {
            90 => [h_pt - y, x],
            180 => [w_pt - x, h_pt - y],
            270 => [y, w_pt - x],
            _ => [x, y],
        }
    };
    let mut lines = Vec::new();
    for zone in &layer.zones {
        collect_lines(zone, &mut lines);
    }
    let mut row = 0u32;
    let mut previous: Option<&TextZone> = None;
    for line in lines {
        let (top, bottom) = (line.rect.y, line.rect.y.saturating_add(line.rect.height));
        // A piece of the line before: level with it and starting where it ends, or after.
        let continues = previous.is_some_and(|p| {
            let overlap = bottom.min(p.rect.y + p.rect.height).saturating_sub(top.max(p.rect.y));
            overlap * 2 >= line.rect.height.min(p.rect.height) && line.rect.x + line.rect.height / 2 >= p.rect.x + p.rect.width
        });
        // Pieces that touch are one word cut in two ("R" + "elease", "downl" + "oaded") when the
        // first ends in a letter and the next goes on in lower case, or at a hyphen ("on" + "-" +
        // "demand"); otherwise a word break.
        let touching = previous.is_some_and(|p| line.rect.x <= p.rect.x + p.rect.width + line.rect.height / 5);
        let (end, start) = (previous.and_then(|p| p.text.trim_end().chars().last()), line.text.trim_start().chars().next());
        let hyphen = |c: Option<char>| c.is_some_and(|c| matches!(c, '-' | '\u{2010}' | '\u{2011}' | '\u{2013}'));
        let cut_word = (end.is_some_and(char::is_alphabetic) && start.is_some_and(char::is_lowercase)) || hyphen(end) || hyphen(start);
        if !continues && !out.glyphs.is_empty() {
            row += 1;
        }
        let first = out.glyphs.len();
        place_line(line, &mut out, row, k, &show);
        if continues && let Some(s) = out.space_before.get_mut(first) {
            *s = !(touching && cut_word);
        }
        previous = Some(line);
    }
    out
}

/// The zones under `zone` that hold a line each: its Line zones, or a word or a piece of text
/// that no line holds.
fn collect_lines<'a>(zone: &'a TextZone, lines: &mut Vec<&'a TextZone>) {
    match zone.kind {
        TextZoneKind::Line | TextZoneKind::Word | TextZoneKind::Character => lines.push(zone),
        _ if zone.children.is_empty() => {
            if !zone.text.trim().is_empty() {
                lines.push(zone);
            }
        }
        _ => zone.children.iter().for_each(|c| collect_lines(c, lines)),
    }
}

/// The characters of `line` on row `row`, each with a box: its own, its word's shared by the
/// word's characters, or the line's shared by all of them when its words have none of their own.
fn place_line(line: &TextZone, out: &mut PageText, row: u32, k: f32, show: &dyn Fn(f32, f32) -> [f32; 2]) {
    let words: Vec<&TextZone> = if line.kind == TextZoneKind::Line { line.children.iter().collect() } else { vec![line] };
    let own_boxes = words.iter().all(|w| w.rect != line.rect) || words.len() == 1;
    if words.is_empty() || !own_boxes {
        // One box for the line: its words, a space apart, across it.
        let text: String = if words.is_empty() {
            line.text.split_whitespace().collect::<Vec<_>>().join(" ")
        } else {
            words.iter().map(|w| w.text.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ")
        };
        spread(&text, &line.rect, out, row, k, show);
        return;
    }
    for (i, word) in words.iter().enumerate() {
        let first = out.glyphs.len();
        let letters: Vec<&TextZone> = word.children.iter().filter(|c| c.kind == TextZoneKind::Character).collect();
        if letters.is_empty() {
            spread(word.text.trim(), &word.rect, out, row, k, show);
        } else {
            for c in letters {
                spread(c.text.trim(), &c.rect, out, row, k, show);
                if let Some(s) = out.space_before.last_mut() {
                    *s = false;
                }
            }
        }
        if let Some(s) = out.space_before.get_mut(first) {
            *s = i > 0;
        }
    }
}

/// `text` across the box `r` (pixels), a character each in equal parts; a space makes no glyph
/// and sets the word break before the next one.
fn spread(text: &str, r: &djvu_rs::text::Rect, out: &mut PageText, row: u32, k: f32, show: &dyn Fn(f32, f32) -> [f32; 2]) {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return;
    }
    let (x0, y0) = (r.x as f32 * k, r.y as f32 * k);
    let (w, h) = (r.width as f32 * k, r.height as f32 * k);
    let step = w / chars.len() as f32;
    let mut space = false;
    for (i, c) in chars.into_iter().enumerate() {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        let (a, b) = (x0 + step * i as f32, x0 + step * (i + 1) as f32);
        // Bottom edge (towards the next line) left to right, then the top edge back.
        let quad = [show(a, y0 + h), show(b, y0 + h), show(b, y0), show(a, y0)];
        let (xs, ys) = (quad.map(|p| p[0]), quad.map(|p| p[1]));
        let rect = [
            xs.into_iter().fold(f32::MAX, f32::min),
            ys.into_iter().fold(f32::MAX, f32::min),
            xs.into_iter().fold(f32::MIN, f32::max),
            ys.into_iter().fold(f32::MIN, f32::max),
        ];
        let along = [quad[1][0] - quad[0][0], quad[1][1] - quad[0][1]];
        let len = (along[0] * along[0] + along[1] * along[1]).sqrt().max(1e-6);
        out.glyphs.push(TextGlyph { text: c.to_string(), rect, quad, direction: [along[0] / len, along[1] / len] });
        out.line_of.push(row);
        out.space_before.push(space);
        space = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_and_bookmarks_find_their_pages() {
        let ids = ["cover.djvu".to_string(), "p0002.djvu".to_string(), "p0003.djvu".to_string()];
        assert_eq!(page_of_url("#3", &ids, 0), Some(2));
        assert_eq!(page_of_url("#page_2", &ids, 0), Some(1));
        assert_eq!(page_of_url("#p0003.djvu", &ids, 0), Some(2));
        assert_eq!(page_of_url("#+1", &ids, 1), Some(2));
        assert_eq!(page_of_url("#-1", &ids, 1), Some(0));
        assert_eq!(page_of_url("https://example.org", &ids, 0), None);
        assert_eq!(page_of_url("#nowhere", &ids, 0), None);
    }

    /// A 600 × 800 pixel page at 300 dpi (144 × 192 points), a black bar across rows 400–439,
    /// and the words "hello world" on one line over the bar.
    pub(crate) fn sample_page() -> Vec<u8> {
        use djvu_rs::text::{Rect, TextLayer};
        let mut bitmap = djvu_rs::Bitmap::new(600, 800);
        for y in 400..440 {
            for x in 60..540 {
                bitmap.set(x, y, true);
            }
        }
        let zone = |kind, x, w, text: &str, children| TextZone { kind, rect: Rect { x, y: 400, width: w, height: 40 }, text: text.into(), children };
        let words = vec![zone(TextZoneKind::Word, 60, 200, "hello", vec![]), zone(TextZoneKind::Word, 300, 240, "world", vec![])];
        let line = zone(TextZoneKind::Line, 60, 480, "hello world", words);
        let layer = TextLayer { text: "hello world".into(), zones: vec![zone(TextZoneKind::Page, 0, 600, "hello world", vec![line])] };
        djvu_rs::djvu_encode::PageEncoder::from_bitmap(&bitmap).with_dpi(300).with_text_layer(layer).encode().expect("encodes")
    }

    fn renderer(bytes: Vec<u8>) -> crate::PageRenderer {
        crate::PageRenderer::new(Arc::new(bytes), crate::RenderConfig::default())
    }

    /// The red, green and blue of the pixel at (`x`, `y`).
    fn pixel(page: &crate::RenderedPage, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * page.width + x) * 4) as usize;
        [page.rgba[i], page.rgba[i + 1], page.rgba[i + 2]]
    }

    #[test]
    fn a_djvu_page_is_its_scan_at_its_resolution_drawn_at_any_scale_and_in_tiles() {
        let bytes = Arc::new(sample_page());
        let info = crate::inspect(bytes.clone(), None).expect("reads");
        assert_eq!(info.pages.len(), 1);
        assert!((info.pages[0].width - 144.0).abs() < 0.5 && (info.pages[0].height - 192.0).abs() < 0.5, "{:?}", info.pages[0]);
        let mut r = renderer(bytes.to_vec());
        // Two pixels per point: 288 × 384, the bar from row 200 to 219.
        let page = r.render(RenderRequest { scale: 2.0, ..Default::default() });
        assert!(page.error.is_none(), "{:?}", page.error);
        assert_eq!((page.width, page.height), (288, 384));
        assert!(pixel(&page, 144, 210).iter().all(|&c| c < 64), "the bar is dark");
        assert!(pixel(&page, 144, 100).iter().all(|&c| c > 200), "the paper is light");
        let zoomed = r.render(RenderRequest { scale: 4.0, tile: Some(Tile { x: 200, y: 380, w: 64, h: 80 }), ..Default::default() });
        assert_eq!((zoomed.width, zoomed.height), (64, 80), "a tile is its own size");
        assert!(pixel(&zoomed, 32, 50).iter().all(|&c| c < 64) && pixel(&zoomed, 32, 5).iter().all(|&c| c > 200), "and where it is on the page");
    }

    #[test]
    fn the_text_layer_reads_as_words_on_a_line_where_they_are_printed() {
        let mut r = renderer(sample_page());
        let text = r.render(RenderRequest { kind: RequestKind::Text, ..Default::default() }).text.expect("a text layer");
        assert_eq!(text.plain_text().trim(), "hello world");
        assert_eq!(text.find("world").len(), 1);
        let (h, w) = (&text.glyphs[0], &text.glyphs[5]);
        assert!(text.line_of.iter().all(|&l| l == 0) && text.space_before[5] && !text.space_before[1], "one line, a break before \"world\"");
        assert!(h.rect[2] <= w.rect[0] && (h.rect[1] - 96.0).abs() < 1.0, "boxes in points from the top-left: {:?} {:?}", h.rect, w.rect);
    }

    /// As OCR tools write them: "Release Copy" stored as the pieces "R" and "elease Copy" side by
    /// side, and words that only repeat their line's box.
    #[test]
    fn a_line_cut_in_pieces_and_words_without_boxes_read_as_the_text_printed() {
        use djvu_rs::text::{Rect, TextLayer};
        let rect = |x, w| Rect { x, y: 100, width: w, height: 40 };
        let zone = |kind, r: Rect, text: &str, children| TextZone { kind, rect: r, text: text.into(), children };
        let piece = |x, w, words: &[&str]| {
            let text = words.join(" ");
            zone(TextZoneKind::Line, rect(x, w), &text, words.iter().map(|t| zone(TextZoneKind::Word, rect(x, w), t, vec![])).collect())
        };
        let lines = vec![
            piece(60, 30, &["R"]),
            piece(90, 250, &["elease", "Copy"]),
            piece(360, 60, &["Page"]),
            piece(430, 20, &["2"]),
            piece(450, 30, &["of"]),
            piece(490, 30, &["on"]),
            piece(520, 10, &["-"]),
            piece(530, 60, &["demand"]),
        ];
        let layer = TextLayer { text: "R elease Copy Page 2 of on - demand".into(), zones: vec![zone(TextZoneKind::Para, rect(60, 530), "", lines)] };
        let page = djvu_rs::djvu_encode::PageEncoder::from_bitmap(&djvu_rs::Bitmap::new(600, 300))
            .with_dpi(300)
            .with_text_layer(layer)
            .encode()
            .expect("encodes");
        let text = renderer(page).render(RenderRequest { kind: RequestKind::Text, ..Default::default() }).text.expect("a text layer");
        assert_eq!(text.plain_text().trim(), "Release Copy Page 2 of on-demand", "one line: a word cut in two joins, other pieces are words");
        let g = &text.glyphs;
        assert!(g.windows(2).all(|w| w[1].rect[0] >= w[0].rect[2] - 0.01), "left to right, no two characters in one place");
    }

    /// Two sample pages; the first links to the second from a box 100 pixels in and 600 up from
    /// its bottom (24 × 144 points), to a web address, and along a line, which has no area.
    pub(crate) fn linked_book() -> Vec<u8> {
        use djvu_rs::annotation::{Annotation, MapArea, Rect, Shape};
        let page = sample_page();
        let mut doc = djvu_rs::djvu_mut::DjVuDocumentMut::from_bytes(&djvu_rs::djvm::merge(&[&page, &page]).expect("bundles")).expect("opens");
        let area = |url: &str, shape| MapArea {
            url: url.into(),
            target: None,
            description: String::new(),
            shape,
            border: None,
            highlight: None,
            extra: Vec::new(),
        };
        let areas = [
            area("#2", Shape::Rect(Rect { x: 100, y: 600, width: 200, height: 100 })),
            area("https://example.org/", Shape::Rect(Rect { x: 100, y: 100, width: 200, height: 50 })),
            area("#2", Shape::Line(0, 0, 100, 100)),
        ];
        doc.page_mut(0).expect("page 1").set_annotations(&Annotation::default(), &areas);
        doc.into_bytes()
    }

    #[test]
    fn links_on_a_page_go_where_they_point_from_where_they_are_drawn() {
        let info = crate::inspect(Arc::new(linked_book()), None).expect("reads");
        let links: Vec<&Link> = info.links.iter().filter(|l| l.page == 0).collect();
        assert_eq!(links.len(), 2, "a line has no area to click: {links:?}");
        let inner = links.iter().find(|l| matches!(l.target, LinkTarget::Page(1, _))).expect("a link to page 2");
        let [x0, y0, x1, y1] = inner.rect;
        assert!((x0 - 24.0).abs() < 0.5 && (y0 - 144.0).abs() < 0.5 && (x1 - 72.0).abs() < 0.5 && (y1 - 168.0).abs() < 0.5, "{:?}", inner.rect);
        // Near the top of the page as shown (y down) is high up in user space (y up).
        let [ux, uy] = info.pages[0].view_to_user(40.0, 30.0);
        assert!(inner.contains(ux, uy) && !inner.contains(ux, 192.0 - uy));
        assert!(links.iter().any(|l| l.target == LinkTarget::Uri("https://example.org/".into())));
    }

    #[test]
    fn broken_djvu_files_are_errors_not_crashes() {
        let page = sample_page();
        for cut in [16, page.len() / 3, page.len() - 5] {
            let bytes = Arc::new(page[..cut].to_vec());
            if let Ok(info) = crate::inspect(bytes.clone(), None) {
                let mut r = renderer(bytes.to_vec());
                for p in 0..info.pages.len() {
                    let _ = r.render(RenderRequest { page: p, scale: 1.0, ..Default::default() });
                    let _ = r.render(RenderRequest { page: p, kind: RequestKind::Text, ..Default::default() });
                }
            }
        }
        assert!(crate::inspect(Arc::new(b"AT&TFORM\0\0\0\x04DJVU".to_vec()), None).is_err());
        let out = renderer(page).render(RenderRequest { page: 7, scale: 1.0, ..Default::default() });
        assert!(out.error.is_some(), "a page that isn't there");
    }
}
