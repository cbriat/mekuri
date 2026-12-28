//! What pages show, judged from small rasters: where a page's content is (Remove White Margins),
//! whether it is blank (Delete Blank Pages, Split at blank pages) and which pages look the same
//! (Find Duplicate Pages).
//!
//! Each page is drawn once at [`SCAN_SCALE`] on white, as it is shown (comments included, reading
//! colours off), and everything the three tools need is taken from that one raster, so a scan of
//! a long document can run in the background and serve all three.

use std::sync::Arc;

use pdfcraft_render::{PageInfo, PageRenderer, ReadingColors, RenderRequest};

use crate::{Document, guard};

/// Device pixels per point for a scan: a margin is found to within two points, which the margin
/// a user keeps around the content covers.
pub const SCAN_SCALE: f32 = 0.5;

/// Luma below which a pixel is part of the content when looking for margins: light enough to
/// skip a scanner's grey paper, dark enough to keep pale drawings.
const CONTENT_LUMA: u8 = 235;
/// Luma below which a pixel counts as ink when deciding whether a page is blank.
const INK_LUMA: u8 = 200;
/// The size of a page's fingerprint: a grid of averaged greys.
const PRINT_W: usize = 48;
const PRINT_H: usize = 64;

/// What one page shows.
#[derive(Clone, Debug, PartialEq)]
pub struct PageLook {
    pub page: usize,
    /// Where the content is, in the page's default user space (`[x0, y0, x1, y1]`); `None` for a
    /// page that shows nothing.
    pub content: Option<[f64; 4]>,
    /// The share of the page drawn in ink (0 = nothing).
    pub ink: f64,
    /// Displayed width over height.
    pub aspect: f64,
    /// Average grey over a [`PRINT_W`] × [`PRINT_H`] grid of the page.
    pub fingerprint: Arc<Vec<u8>>,
}

/// Draws pages of one state of a document for [`PageLook`]s; it can be moved to another thread.
pub struct Scanner {
    renderer: PageRenderer,
    pages: Vec<PageInfo>,
}

impl Scanner {
    /// Scans the document as it is now (its unsaved edits included).
    pub fn new(doc: &Document) -> Self {
        let mut config = doc.config.clone();
        config.reading_colors = ReadingColors::default();
        config.transparent = false;
        Self { renderer: PageRenderer::new(doc.display.clone(), config), pages: doc.info.pages.clone() }
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// What `page` (0-based) shows.
    pub fn look(&mut self, page: usize) -> Result<PageLook, String> {
        let info = self.pages.get(page).cloned().ok_or_else(|| format!("page {} does not exist", page + 1))?;
        let renderer = &mut self.renderer;
        let out = guard(|| renderer.render(RenderRequest { page, scale: SCAN_SCALE, ..Default::default() }))?;
        if let Some(e) = out.error {
            return Err(e);
        }
        let (w, h) = (out.width as usize, out.height as usize);
        let rgba: &[u8] = &out.rgba;
        if w == 0 || h == 0 || rgba.len() < w * h * 4 {
            return Err(format!("page {} could not be drawn", page + 1));
        }
        let luma: Vec<u8> = rgba
            .chunks_exact(4)
            .take(w * h)
            .map(|p| ((u32::from(p[0]) * 299 + u32::from(p[1]) * 587 + u32::from(p[2]) * 114) / 1000) as u8)
            .collect();
        Ok(look_at(page, &info, &luma, w, h))
    }
}

fn look_at(page: usize, info: &PageInfo, luma: &[u8], w: usize, h: usize) -> PageLook {
    let ink = luma.iter().filter(|&&l| l < INK_LUMA).count() as f64 / (w * h) as f64;
    let content = content_pixels(luma, w, h).map(|[u0, v0, u1, v1]| {
        // Pixel edges to view space (points, y down, after /Rotate), then to user space.
        let (sx, sy) = (f64::from(info.width) / w as f64, f64::from(info.height) / h as f64);
        let a = info.view_to_user((u0 as f64 * sx) as f32, (v0 as f64 * sy) as f32);
        let b = info.view_to_user((u1 as f64 * sx) as f32, (v1 as f64 * sy) as f32);
        let (a, b) = ([f64::from(a[0]), f64::from(a[1])], [f64::from(b[0]), f64::from(b[1])]);
        [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]
    });
    PageLook { page, content, ink, aspect: w as f64 / h as f64, fingerprint: Arc::new(fingerprint(luma, w, h)) }
}

/// The smallest rectangle of pixel edges `[u0, v0, u1, v1)` holding every content pixel.
fn content_pixels(luma: &[u8], w: usize, h: usize) -> Option<[usize; 4]> {
    let (mut u0, mut v0, mut u1, mut v1) = (usize::MAX, usize::MAX, 0, 0);
    for (v, row) in luma.chunks_exact(w).enumerate().take(h) {
        let Some(first) = row.iter().position(|&l| l < CONTENT_LUMA) else { continue };
        let last = row.iter().rposition(|&l| l < CONTENT_LUMA).unwrap_or(first);
        u0 = u0.min(first);
        u1 = u1.max(last + 1);
        v0 = v0.min(v);
        v1 = v + 1;
    }
    (u0 != usize::MAX).then_some([u0, v0, u1, v1])
}

fn fingerprint(luma: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(PRINT_W * PRINT_H);
    for gy in 0..PRINT_H {
        let (y0, y1) = (gy * h / PRINT_H, ((gy + 1) * h / PRINT_H).max(gy * h / PRINT_H + 1).min(h));
        for gx in 0..PRINT_W {
            let (x0, x1) = (gx * w / PRINT_W, ((gx + 1) * w / PRINT_W).max(gx * w / PRINT_W + 1).min(w));
            let (mut sum, mut n) = (0u64, 0u64);
            for y in y0..y1 {
                for &l in &luma[y * w + x0..y * w + x1] {
                    sum += u64::from(l);
                    n += 1;
                }
            }
            out.push(sum.checked_div(n).map_or(255, |v| v as u8));
        }
    }
    out
}

/// Remove White Margins: the crop box for each scanned page that shows something, its content
/// with `margin` points kept around it. Pages that show nothing keep their size and are left out.
pub fn margin_crops(looks: &[PageLook], margin: f64) -> Vec<(usize, [f64; 4])> {
    let m = if margin.is_finite() { margin.max(0.0) } else { 0.0 };
    looks.iter().filter_map(|l| l.content.map(|c| (l.page, [c[0] - m, c[1] - m, c[2] + m, c[3] + m]))).collect()
}

/// Whether a page is blank: at most `tolerance` of it (a share, 0.001 = 0.1 %) is ink, so a
/// scanner's specks don't count as content.
pub fn is_blank(look: &PageLook, tolerance: f64) -> bool {
    look.ink <= tolerance.max(0.0)
}

/// The usual tolerance: specks on a scanned blank sheet stay under it, a page number doesn't.
pub const BLANK_TOLERANCE: f64 = 0.0002;

/// Pages that look the same: groups of two or more page numbers (0-based, in order), the first of
/// each the one to keep. Blank pages are left out, since every blank page looks like every other.
pub fn duplicate_groups(looks: &[PageLook], tolerance: f64) -> Vec<Vec<usize>> {
    let shown: Vec<&PageLook> = looks.iter().filter(|l| !is_blank(l, tolerance)).collect();
    let mut taken = vec![false; shown.len()];
    let mut groups = Vec::new();
    for i in 0..shown.len() {
        if taken[i] {
            continue;
        }
        let mut group = vec![shown[i].page];
        for j in i + 1..shown.len() {
            if !taken[j] && looks_alike(shown[i], shown[j]) {
                taken[j] = true;
                group.push(shown[j].page);
            }
        }
        if group.len() > 1 {
            groups.push(group);
        }
    }
    groups
}

/// Same shape, and the grids differ by almost nothing anywhere: a line of text more or less on
/// one page moves some cell by far more than [`MAX_CELL_DIFFERENCE`].
fn looks_alike(a: &PageLook, b: &PageLook) -> bool {
    const MAX_CELL_DIFFERENCE: u8 = 12;
    if (a.aspect - b.aspect).abs() > 0.01 * a.aspect.max(b.aspect) || a.fingerprint.len() != b.fingerprint.len() {
        return false;
    }
    a.fingerprint.iter().zip(b.fingerprint.iter()).all(|(x, y)| x.abs_diff(*y) <= MAX_CELL_DIFFERENCE)
}

/// Split at blank pages: the pages that start each part and the blank pages to leave out of the
/// parts. Runs of blank pages count as one separator; blank pages at the start or end start no part.
pub fn blank_page_splits(looks: &[PageLook], tolerance: f64) -> (Vec<usize>, Vec<usize>) {
    let blank: Vec<usize> = looks.iter().filter(|l| is_blank(l, tolerance)).map(|l| l.page).collect();
    let mut starts = Vec::new();
    let mut after_blank = false;
    let mut any_content = false;
    for l in looks {
        if is_blank(l, tolerance) {
            after_blank = any_content;
        } else {
            if after_blank {
                starts.push(l.page);
            }
            after_blank = false;
            any_content = true;
        }
    }
    (starts, blank)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(width: f32, height: f32, rotation: u16) -> PageInfo {
        let crop = if rotation % 180 == 90 { [0.0, 0.0, height, width] } else { [0.0, 0.0, width, height] };
        PageInfo { width, height, label: String::new(), crop, rotation }
    }

    /// A white raster of `w` × `h` with a black rectangle at pixels `[u0, v0, u1, v1)`.
    fn raster(w: usize, h: usize, r: [usize; 4]) -> Vec<u8> {
        let mut px = vec![255u8; w * h];
        for v in r[1]..r[3] {
            for u in r[0]..r[2] {
                px[v * w + u] = 0;
            }
        }
        px
    }

    #[test]
    fn the_content_box_is_found_in_user_space_on_turned_pages_too() {
        // A 200 × 100 point page drawn at one pixel per point, ink in its top-left quarter.
        let px = raster(200, 100, [10, 10, 50, 30]);
        let upright = look_at(0, &info(200.0, 100.0, 0), &px, 200, 100);
        let c = upright.content.expect("content");
        // y grows upwards in user space: the top-left of the view is the top of the page.
        assert!(c[0] < c[2] && c[1] < c[3]);
        assert!(c[0] >= 9.0 && c[2] <= 51.0 && c[3] >= 89.0 && c[1] >= 69.0, "{c:?}");
        // The same view of a page turned a quarter: the box lies along the other sides.
        let turned = look_at(0, &info(200.0, 100.0, 90), &px, 200, 100).content.expect("content");
        assert!((turned[2] - turned[0] - (c[3] - c[1])).abs() < 1.0 && (turned[3] - turned[1] - (c[2] - c[0])).abs() < 1.0, "{turned:?}");
    }

    #[test]
    fn a_page_with_a_few_specks_is_blank_and_one_with_a_page_number_is_not() {
        let i = info(306.0, 396.0, 0);
        let (w, h) = (306, 396);
        let specks = look_at(0, &i, &raster(w, h, [100, 100, 103, 103]), w, h);
        let number = look_at(1, &i, &raster(w, h, [150, 380, 160, 390]), w, h);
        let empty = look_at(2, &i, &vec![255u8; w * h], w, h);
        assert!(is_blank(&specks, BLANK_TOLERANCE) && is_blank(&empty, BLANK_TOLERANCE));
        assert!(!is_blank(&number, BLANK_TOLERANCE));
        assert!(empty.content.is_none() && margin_crops(&[empty], 6.0).is_empty());
    }

    #[test]
    fn equal_pages_are_grouped_and_pages_differing_by_a_line_are_not() {
        let i = info(306.0, 396.0, 0);
        let (w, h) = (306, 396);
        let page = raster(w, h, [30, 30, 270, 40]);
        let mut extra = page.clone();
        for v in 60..70 {
            for u in 30..270 {
                extra[v * w + u] = 0;
            }
        }
        let looks = vec![
            look_at(0, &i, &page, w, h),
            look_at(1, &i, &extra, w, h),
            look_at(2, &i, &page, w, h),
            look_at(3, &i, &vec![255u8; w * h], w, h),
            look_at(4, &i, &vec![255u8; w * h], w, h),
        ];
        assert_eq!(duplicate_groups(&looks, BLANK_TOLERANCE), vec![vec![0, 2]]);
    }

    #[test]
    fn blank_pages_between_documents_split_them_and_are_left_out() {
        let i = info(306.0, 396.0, 0);
        let (w, h) = (306, 396);
        let text = raster(w, h, [30, 30, 270, 40]);
        let white = vec![255u8; w * h];
        let pages = [&white, &text, &text, &white, &white, &text, &white, &text, &white];
        let looks: Vec<PageLook> = pages.iter().enumerate().map(|(n, p)| look_at(n, &i, p, w, h)).collect();
        let (starts, blank) = blank_page_splits(&looks, BLANK_TOLERANCE);
        assert_eq!(starts, vec![5, 7]);
        assert_eq!(blank, vec![0, 3, 4, 6, 8]);
    }

    fn session(n: usize) -> (crate::Session, crate::DocId) {
        let mut s = crate::Session::new().with_clock(|| 1_700_000_000);
        let id = s.open("fixture.pdf", None, Arc::new(crate::tests::fixture(n)), None).expect("opens");
        (s, id)
    }

    fn scan(s: &crate::Session, id: crate::DocId, page: usize) -> PageLook {
        Scanner::new(s.get(id).expect("open")).look(page).expect("drawn")
    }

    #[test]
    fn removing_white_margins_crops_each_page_to_what_it_shows() {
        let (mut s, id) = session(2);
        let before = scan(&s, id, 0);
        let content = before.content.expect("the page shows its name");
        let crops = margin_crops(&[before.clone(), scan(&s, id, 1)], 4.0);
        assert_eq!(crops.len(), 2);
        s.apply(id, crate::Edit::CropPagesTo { crops }).expect("crops");
        let page = &s.get(id).expect("open").info.pages[0];
        let crop = page.crop.map(f64::from);
        // Smaller than the 200 × 300 page, and still around everything it showed.
        assert!(crop[2] - crop[0] < 200.0 && crop[3] - crop[1] < 300.0, "{crop:?}");
        assert!(crop[0] <= content[0] && crop[1] <= content[1] && crop[2] >= content[2] && crop[3] >= content[3], "{crop:?} vs {content:?}");
        let after = scan(&s, id, 0).content.expect("still shown");
        assert!((after[2] - after[0] - (content[2] - content[0])).abs() < 3.0, "the same content: {after:?} vs {content:?}");
    }

    #[test]
    fn a_resized_page_shows_its_content_in_the_same_place_at_the_new_scale() {
        let (mut s, id) = session(1);
        let c = scan(&s, id, 0).content.expect("content");
        s.apply(id, crate::Edit::ResizePages { pages: vec![0], width: 400.0, height: 600.0, fit: crate::ResizeFit::Scale, match_orientation: true })
            .expect("resizes");
        let page = &s.get(id).expect("open").info.pages[0];
        assert!((page.width - 400.0).abs() < 0.5 && (page.height - 600.0).abs() < 0.5);
        let r = scan(&s, id, 0).content.expect("content");
        // Twice the size, at the same fractions of the page.
        assert!(((r[2] - r[0]) / (c[2] - c[0]) - 2.0).abs() < 0.1, "{r:?} vs {c:?}");
        assert!((r[0] / 400.0 - c[0] / 200.0).abs() < 0.02 && (r[1] / 600.0 - c[1] / 300.0).abs() < 0.02, "{r:?} vs {c:?}");
    }

    #[test]
    fn backs_from_another_file_land_behind_their_fronts() {
        let (mut s, id) = session(3);
        let backs = Arc::new(crate::tests::fixture(3));
        s.apply(id, crate::Edit::InterleavePages { backs: Some(("backs.pdf".into(), backs)), backs_at: 0, reverse_backs: true }).expect("merges");
        let texts = crate::tests::page_texts(&s, id);
        let names: Vec<&str> = texts.iter().map(|t| t.trim()).collect();
        assert_eq!(names, ["Page 1", "Page 3", "Page 2", "Page 2", "Page 3", "Page 1"]);
    }
}
