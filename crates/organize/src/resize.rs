//! Resize Pages and Merge Front and Back Scans.
//!
//! Resizing gives each chosen page a new size. What the page shows (its crop box) is scaled to fit
//! the new size, keeping its proportions and centred, or kept at its size and centred. The page's
//! content is wrapped in one transformation; its annotations, and every destination that points
//! into it, move with the content so links, comments and bookmarks still land on what they marked.

use std::collections::HashSet;

use pdfcraft_cos::{Dict, Document, ObjRef, Object, Stream};

use crate::{OrganizeError, check, page_boxes, rebuild, walk};

/// How a page's content meets its new size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeFit {
    /// Scaled up or down to fit the new size, keeping its proportions, and centred.
    Scale,
    /// Kept at its size and centred: a larger page gains a white border, a smaller one cuts the
    /// edges off.
    Center,
}

/// The largest page side the spec lets a reader expect (ISO 32000-2 Annex C: 14 400 units).
const MAX_SIDE: f64 = 14_400.0;
/// The smallest (Annex C: 3 units).
const MIN_SIDE: f64 = 3.0;

/// Give `pages` (0-based) the size `width × height` points as they are displayed, after their
/// `/Rotate`. With `match_orientation`, a landscape page gets the size turned on its side, so A4
/// stays A4 for both kinds of page. A failure on any page changes nothing.
pub fn resize_pages(
    doc: &mut Document,
    pages: &[usize],
    width: f64,
    height: f64,
    fit: ResizeFit,
    match_orientation: bool,
) -> Result<(), OrganizeError> {
    let side = |v: f64| v.is_finite() && (MIN_SIDE..=MAX_SIDE).contains(&v);
    if !(side(width) && side(height)) {
        return Err(OrganizeError::Invalid(format!("a page side must be between {MIN_SIDE} and {MAX_SIDE} points")));
    }
    let all = walk(doc)?;
    check(pages, all.len())?;
    let boxes = page_boxes(doc)?;
    let mut chosen: Vec<usize> = pages.to_vec();
    chosen.sort_unstable();
    chosen.dedup();
    // Every page's transformation first, so nothing is changed when one can't be worked out.
    let mut plan = Vec::with_capacity(chosen.len());
    for &i in &chosen {
        let (page, inherited) = &all[i];
        let obj = doc.get(*page);
        let dict = obj.as_dict().cloned().unwrap_or_default();
        let rotate = dict.get(b"Rotate").or_else(|| inherited.get(b"Rotate")).map(|r| doc.resolve(r)).and_then(|r| r.as_int()).unwrap_or(0);
        let turned = rotate.rem_euclid(360) % 180 == 90;
        let unit = dict.get(b"UserUnit").map(|u| doc.resolve(u)).and_then(|u| u.as_f64()).filter(|u| u.is_finite() && *u > 0.0).unwrap_or(1.0);
        let crop = boxes[i][1];
        let (cw, ch) = (crop[2] - crop[0], crop[3] - crop[1]);
        // The size as displayed, then in the page's own (unrotated) user space.
        let (mut w, mut h) = (width, height);
        let (shown_w, shown_h) = if turned { (ch, cw) } else { (cw, ch) };
        if match_orientation && (shown_w > shown_h) != (w > h) && (shown_w - shown_h).abs() > f64::EPSILON {
            std::mem::swap(&mut w, &mut h);
        }
        let (w, h) = if turned { (h / unit, w / unit) } else { (w / unit, h / unit) };
        let s = match fit {
            ResizeFit::Scale => (w / cw).min(h / ch),
            ResizeFit::Center => 1.0,
        };
        if !s.is_finite() || s <= 0.0 {
            return Err(OrganizeError::Invalid(format!("page {} has no area to resize", i + 1)));
        }
        let m = [s, 0.0, 0.0, s, (w - s * cw) / 2.0 - s * crop[0], (h - s * ch) / 2.0 - s * crop[1]];
        plan.push((*page, dict, m, [0.0, 0.0, w, h]));
    }
    let moved: Vec<(ObjRef, [f64; 6])> = plan.iter().map(|(p, _, m, _)| (*p, *m)).collect();
    let mut seen_annots = HashSet::new();
    for (page, dict, m, media) in plan {
        wrap_contents(doc, page, &dict, m)?;
        for a in annotations(doc, &dict) {
            if seen_annots.insert(a) {
                move_annotation(doc, a, m)?;
            }
        }
        let rect = |r: [f64; 4]| Object::Array(r.iter().map(|v| Object::Real(*v)).collect());
        doc.update_dict(page, |d| {
            d.set(b"MediaBox".to_vec(), rect(media));
            // The crop box is set, not removed, so a parent's can't be inherited instead.
            d.set(b"CropBox".to_vec(), rect(media));
            for k in [&b"BleedBox"[..], b"TrimBox", b"ArtBox"] {
                d.remove(k);
            }
        })?;
    }
    move_destinations(doc, &moved)?;
    Ok(())
}

fn cm(m: [f64; 6]) -> String {
    let n = |v: f64| {
        let s = format!("{v:.6}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s == "-0" { "0".to_string() } else { s.to_string() }
    };
    format!("q {} {} {} {} {} {} cm\n", n(m[0]), n(m[1]), n(m[2]), n(m[3]), n(m[4]), n(m[5]))
}

/// Put the page's content between `q <m> cm` and `Q`. A page without content has nothing to move.
fn wrap_contents(doc: &mut Document, page: ObjRef, dict: &Dict, m: [f64; 6]) -> Result<(), OrganizeError> {
    let list: Vec<Object> = match dict.get(b"Contents").cloned() {
        None => return Ok(()),
        Some(Object::Ref(r)) => match doc.get(r).as_array() {
            Some(a) => a.clone(),
            None => vec![Object::Ref(r)],
        },
        Some(Object::Array(a)) => a,
        Some(other) => vec![Object::Ref(doc.add(other))],
    };
    if list.is_empty() {
        return Ok(());
    }
    let before = doc.add(Object::Stream(Stream::from_raw(Dict::new(), cm(m).into_bytes())));
    // The streams of a page are read as one, split only between tokens: the newline keeps the
    // last token of the page's own content apart from `Q`.
    let after = doc.add(Object::Stream(Stream::from_raw(Dict::new(), b"\nQ\n".to_vec())));
    let mut wrapped = Vec::with_capacity(list.len() + 2);
    wrapped.push(Object::Ref(before));
    wrapped.extend(list);
    wrapped.push(Object::Ref(after));
    doc.update_dict(page, |d| d.set(b"Contents".to_vec(), Object::Array(wrapped)))?;
    Ok(())
}

fn annotations(doc: &Document, dict: &Dict) -> Vec<ObjRef> {
    let Some(list) = dict.get(b"Annots").map(|a| doc.resolve(a)) else { return Vec::new() };
    list.as_array().map(|a| a.iter().filter_map(|o| o.as_ref()).collect()).unwrap_or_default()
}

fn apply(m: [f64; 6], x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

fn numbers(doc: &Document, o: &Object) -> Option<Vec<f64>> {
    doc.resolve(o).as_array()?.iter().map(|v| doc.resolve(v).as_f64()).collect()
}

fn reals(v: &[f64]) -> Object {
    Object::Array(v.iter().map(|x| Object::Real(*x)).collect())
}

/// Points `[x1 y1 x2 y2 …]` moved by `m`.
fn moved_points(m: [f64; 6], v: &[f64]) -> Vec<f64> {
    v.chunks(2)
        .flat_map(|p| match p {
            [x, y] => {
                let (x, y) = apply(m, *x, *y);
                vec![x, y]
            }
            other => other.to_vec(),
        })
        .collect()
}

/// An annotation's rectangle and the points it is drawn through, moved by `m`. Its appearance is
/// drawn into its rectangle, so it follows.
fn move_annotation(doc: &mut Document, annot: ObjRef, m: [f64; 6]) -> Result<(), OrganizeError> {
    let obj = doc.get(annot);
    let Some(d) = obj.as_dict() else { return Ok(()) };
    let mut changes: Vec<(&[u8], Object)> = Vec::new();
    if let Some(r) = d.get(b"Rect").and_then(|r| numbers(doc, r)).filter(|r| r.len() == 4) {
        let (x0, y0) = apply(m, r[0].min(r[2]), r[1].min(r[3]));
        let (x1, y1) = apply(m, r[0].max(r[2]), r[1].max(r[3]));
        changes.push((b"Rect", reals(&[x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)])));
    }
    for key in [&b"QuadPoints"[..], b"Vertices", b"L", b"CL"] {
        if let Some(v) = d.get(key).and_then(|v| numbers(doc, v)) {
            changes.push((key, reals(&moved_points(m, &v))));
        }
    }
    if let Some(ink) = d.get(b"InkList").map(|i| doc.resolve(i)).and_then(|i| i.as_array().cloned()) {
        let paths: Option<Vec<Object>> = ink.iter().map(|p| numbers(doc, p).map(|v| reals(&moved_points(m, &v)))).collect();
        if let Some(paths) = paths {
            changes.push((b"InkList", Object::Array(paths)));
        }
    }
    // Distances inside the rectangle (`/RD`) scale with it.
    if let Some(rd) = d.get(b"RD").and_then(|v| numbers(doc, v)) {
        changes.push((b"RD", reals(&rd.iter().map(|v| v * m[0].abs()).collect::<Vec<_>>())));
    }
    if changes.is_empty() {
        return Ok(());
    }
    doc.update_dict(annot, |d| {
        for (k, v) in changes {
            d.set(k.to_vec(), v);
        }
    })?;
    Ok(())
}

/// Every explicit destination `[page /XYZ left top zoom]` (and the other kinds) that points into
/// a moved page, in bookmarks, links, named destinations and actions, moved with the page.
fn move_destinations(doc: &mut Document, moved: &[(ObjRef, [f64; 6])]) -> Result<(), OrganizeError> {
    let changed: Vec<(ObjRef, Object)> = doc
        .scan_objects()
        .filter_map(|(r, obj)| {
            if matches!(*obj, Object::Stream(_)) {
                return None;
            }
            let mut copy = (*obj).clone();
            move_in(&mut copy, moved, 0).then_some((r, copy))
        })
        .collect();
    for (r, obj) in changed {
        doc.set(r, obj);
    }
    Ok(())
}

/// Moves the destinations inside `o` (not through references); whether any was.
fn move_in(o: &mut Object, moved: &[(ObjRef, [f64; 6])], depth: usize) -> bool {
    if depth > 32 {
        return false;
    }
    match o {
        Object::Array(a) => {
            if let Some(m) = a.first().and_then(|p| p.as_ref()).and_then(|p| moved.iter().find(|(r, _)| *r == p)).map(|(_, m)| *m)
                && let Some(kind) = a.get(1).and_then(|k| k.as_name()).map(<[u8]>::to_vec)
            {
                return move_destination(a, &kind, m);
            }
            let mut any = false;
            for v in a.iter_mut() {
                any |= move_in(v, moved, depth + 1);
            }
            any
        }
        Object::Dict(d) => {
            let keys: Vec<Vec<u8>> = d.iter().map(|(k, _)| k.clone()).collect();
            let mut any = false;
            for k in keys {
                // A page dictionary's own entries hold no destinations; skip what can be large.
                if k == b"Contents" || k == b"Parent" || k == b"Kids" {
                    continue;
                }
                if let Some(v) = d.get_mut(&k) {
                    any |= move_in(v, moved, depth + 1);
                }
            }
            any
        }
        _ => false,
    }
}

/// One explicit destination (ISO 32000-2 §12.3.2.2, table 149); `null` coordinates stay.
fn move_destination(a: &mut [Object], kind: &[u8], m: [f64; 6]) -> bool {
    let num = |a: &[Object], i: usize| a.get(i).and_then(|v| v.as_f64());
    let set = |a: &mut [Object], i: usize, v: f64| {
        if let Some(slot) = a.get_mut(i) {
            *slot = Object::Real(v);
        }
    };
    let (sx, tx, sy, ty) = (m[0], m[4], m[3], m[5]);
    let before: Vec<Object> = a.to_vec();
    match kind {
        b"XYZ" => {
            if let Some(x) = num(a, 2) {
                set(a, 2, sx * x + tx);
            }
            if let Some(y) = num(a, 3) {
                set(a, 3, sy * y + ty);
            }
        }
        b"FitH" | b"FitBH" => {
            if let Some(y) = num(a, 2) {
                set(a, 2, sy * y + ty);
            }
        }
        b"FitV" | b"FitBV" => {
            if let Some(x) = num(a, 2) {
                set(a, 2, sx * x + tx);
            }
        }
        b"FitR" => {
            for (i, x) in [(2, true), (3, false), (4, true), (5, false)] {
                if let Some(v) = num(a, i) {
                    set(a, i, if x { sx * v + tx } else { sy * v + ty });
                }
            }
        }
        _ => {}
    }
    a != before.as_slice()
}

/// Merge Front and Back Scans: the pages from `backs_at` on are the backs of the ones before it,
/// scanned as a second pass; they are put after their fronts (front 1, back 1, front 2, …). With
/// `reverse_backs` the backs were scanned last page first, as a turned-over stack comes out. When
/// one pass has more pages, its extra pages go at the end.
pub fn interleave_pages(doc: &mut Document, backs_at: usize, reverse_backs: bool) -> Result<(), OrganizeError> {
    let all = walk(doc)?;
    if backs_at == 0 || backs_at >= all.len() {
        return Err(OrganizeError::Invalid("merging needs pages for both the fronts and the backs".into()));
    }
    let (fronts, backs) = all.split_at(backs_at);
    let mut backs: Vec<(ObjRef, Dict)> = backs.to_vec();
    if reverse_backs {
        backs.reverse();
    }
    let mut order = Vec::with_capacity(all.len());
    let mut f = fronts.iter();
    let mut b = backs.into_iter();
    loop {
        match (f.next(), b.next()) {
            (None, None) => break,
            (front, back) => {
                order.extend(front.cloned());
                order.extend(back);
            }
        }
    }
    rebuild(doc, &order)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// A PDF from numbered object bodies (object 1 is the catalog).
    fn pdf(objs: &[Vec<u8>]) -> Document {
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(o);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for o in offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
        Document::open(Arc::new(out)).expect("opens")
    }

    fn stream(body: &str) -> Vec<u8> {
        format!("<< /Length {} >>\nstream\n{body}\nendstream", body.len()).into_bytes()
    }

    /// One 400 × 600 page with a link comment near its top-left, and a bookmark to a point on it.
    fn one_page(media: &str) -> Document {
        pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R /Outlines 6 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox {media} /Contents 4 0 R /Annots [5 0 R] >>").into_bytes(),
            stream("0 0 1 rg 40 500 100 50 re f"),
            b"<< /Type /Annot /Subtype /Square /Rect [40 500 140 550] >>".to_vec(),
            b"<< /Type /Outlines /First 7 0 R /Last 7 0 R /Count 1 >>".to_vec(),
            b"<< /Title (Here) /Parent 6 0 R /Dest [3 0 R /XYZ 40 550 0] >>".to_vec(),
        ])
    }

    fn rect(doc: &Document, r: ObjRef, key: &[u8]) -> Vec<f64> {
        let o = doc.get(r);
        numbers(doc, o.as_dict().and_then(|d| d.get(key)).expect("has it")).expect("numbers")
    }

    fn page(doc: &Document) -> ObjRef {
        walk(doc).expect("pages")[0].0
    }

    #[test]
    fn a_scaled_page_takes_the_new_size_and_its_comment_and_bookmark_stay_on_what_they_marked() {
        let mut doc = one_page("[0 0 400 600]");
        resize_pages(&mut doc, &[0], 800.0, 1200.0, ResizeFit::Scale, false).expect("resizes");
        let p = page(&doc);
        let media = rect(&doc, p, b"MediaBox");
        assert!((media[2] - 800.0).abs() < 1e-6 && (media[3] - 1200.0).abs() < 1e-6, "{media:?}");
        // The comment covers the same part of the page: the same fractions of its sides.
        let annot = ObjRef::new(5, 0);
        let r = rect(&doc, annot, b"Rect");
        let fractions = |r: &[f64], w: f64, h: f64| [r[0] / w, r[1] / h, r[2] / w, r[3] / h];
        let before = fractions(&[40.0, 500.0, 140.0, 550.0], 400.0, 600.0);
        let after = fractions(&r, 800.0, 1200.0);
        assert!(before.iter().zip(after).all(|(a, b)| (a - b).abs() < 1e-6), "{before:?} vs {after:?}");
        // The bookmark still opens at the comment's top-left corner.
        let item = doc.get(ObjRef::new(7, 0));
        let d = item.as_dict().and_then(|d| d.get(b"Dest")).and_then(|d| d.as_array()).cloned().expect("dest");
        let (x, y) = (d[2].as_f64().expect("left"), d[3].as_f64().expect("top"));
        assert!((x - r[0]).abs() < 1e-6 && (y - r[3]).abs() < 1e-6, "dest ({x}, {y}) vs comment {r:?}");
    }

    #[test]
    fn a_page_kept_at_its_size_is_centred_on_a_larger_one() {
        let mut doc = one_page("[0 0 400 600]");
        resize_pages(&mut doc, &[0], 600.0, 800.0, ResizeFit::Center, false).expect("resizes");
        let r = rect(&doc, ObjRef::new(5, 0), b"Rect");
        // Same size as before, moved by the border the larger page added.
        assert!(((r[2] - r[0]) - 100.0).abs() < 1e-6 && ((r[3] - r[1]) - 50.0).abs() < 1e-6, "{r:?}");
        assert!((r[0] - 140.0).abs() < 1e-6 && (r[1] - 600.0).abs() < 1e-6, "{r:?}");
    }

    #[test]
    fn a_landscape_page_gets_the_size_turned_when_asked_to_keep_its_orientation() {
        let mut doc = one_page("[0 0 600 400]");
        resize_pages(&mut doc, &[0], 595.0, 842.0, ResizeFit::Scale, true).expect("resizes");
        let media = rect(&doc, page(&doc), b"MediaBox");
        assert!(media[2] > media[3], "still landscape: {media:?}");
        let mut doc = one_page("[0 0 600 400]");
        resize_pages(&mut doc, &[0], 595.0, 842.0, ResizeFit::Scale, false).expect("resizes");
        let media = rect(&doc, page(&doc), b"MediaBox");
        assert!(media[2] < media[3], "made portrait: {media:?}");
    }

    #[test]
    fn sizes_no_reader_takes_are_refused_and_change_nothing() {
        let mut doc = one_page("[0 0 400 600]");
        let before = rect(&doc, page(&doc), b"MediaBox");
        assert!(resize_pages(&mut doc, &[0], 0.5, 600.0, ResizeFit::Scale, false).is_err());
        assert!(resize_pages(&mut doc, &[0], f64::NAN, 600.0, ResizeFit::Scale, false).is_err());
        assert!(resize_pages(&mut doc, &[3], 400.0, 600.0, ResizeFit::Scale, false).is_err());
        assert_eq!(rect(&doc, page(&doc), b"MediaBox"), before);
    }

    /// Pages whose content names them, in order.
    fn names(doc: &Document) -> Vec<String> {
        walk(doc)
            .expect("pages")
            .iter()
            .map(|(p, _)| {
                let obj = doc.get(*p);
                let c = obj.as_dict().and_then(|d| d.get(b"Contents")).map(|c| doc.resolve(c)).expect("content");
                let Object::Stream(s) = &*c else { return String::new() };
                let data = s.decoded().expect("decodes");
                String::from_utf8_lossy(&data).trim().to_string()
            })
            .collect()
    }

    fn scans(pages: &[&str]) -> Document {
        let n = pages.len();
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + 2 * i)).collect();
        let mut objs = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            format!("<< /Type /Pages /Kids [{}] /Count {n} /MediaBox [0 0 100 100] >>", kids.join(" ")).into_bytes(),
        ];
        for (i, p) in pages.iter().enumerate() {
            objs.push(format!("<< /Type /Page /Parent 2 0 R /Contents {} 0 R >>", 4 + 2 * i).into_bytes());
            objs.push(stream(p));
        }
        pdf(&objs)
    }

    #[test]
    fn backs_scanned_from_a_turned_over_stack_land_behind_their_fronts() {
        let mut doc = scans(&["F1", "F2", "F3", "B3", "B2", "B1"]);
        interleave_pages(&mut doc, 3, true).expect("merges");
        assert_eq!(names(&doc), ["F1", "B1", "F2", "B2", "F3", "B3"]);
        let mut doc = scans(&["F1", "F2", "B1", "B2"]);
        interleave_pages(&mut doc, 2, false).expect("merges");
        assert_eq!(names(&doc), ["F1", "B1", "F2", "B2"]);
    }

    #[test]
    fn a_front_without_a_back_keeps_its_place_at_the_end() {
        let mut doc = scans(&["F1", "F2", "F3", "B2", "B1"]);
        interleave_pages(&mut doc, 3, true).expect("merges");
        assert_eq!(names(&doc), ["F1", "B1", "F2", "B2", "F3"]);
        assert!(interleave_pages(&mut doc, 0, true).is_err());
        assert!(interleave_pages(&mut doc, 5, true).is_err());
    }
}
