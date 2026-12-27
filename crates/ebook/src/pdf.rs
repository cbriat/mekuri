//! The laid-out pages written as a PDF: content streams, the fonts and pictures they use, link
//! annotations (inside the book, or web and mail addresses), the outline from the book's table of
//! contents, and its title and authors.

use std::collections::{BTreeSet, HashMap};
use std::io::Write as _;

use pdfcraft_cos::{Dict, Document, ObjRef, Object, PdfString, SaveOptions, Stream, write_full};
use pdfcraft_fonts::pdf::Metrics;

use crate::book::Book;
use crate::fonts::{Face, Faces, SYNTH_BOLD, SYNTH_ITALIC};
use crate::layout::{Draw, Laid, Target};
use crate::{EbookError, PAGE};

pub(crate) fn write(mut doc: Document, book: &Book, laid: &Laid) -> Result<Vec<u8>, EbookError> {
    let err = |e: String| EbookError::Layout(e);
    let root = doc.root().ok_or_else(|| err("the new document has no catalog".into()))?;
    let tree = doc.get(root).as_dict().and_then(|d| d.reference(b"Pages")).ok_or_else(|| err("the new document has no page tree".into()))?;
    let (fonts, embedded) = fonts(&mut doc, &laid.faces, &laid.embedded)?;
    let fonts_ref = doc.add(fonts);
    // Every page's object first, so links can name any of them.
    let page_refs: Vec<ObjRef> = laid.pages.iter().map(|_| doc.add(Object::Null)).collect();
    for (i, page) in laid.pages.iter().enumerate() {
        let (content, used) = content(&page.draws, &embedded);
        let mut xobjects = Dict::new();
        for image in used {
            if let Some(r) = laid.images.get(image) {
                xobjects.set(format!("Im{image}").into_bytes(), Object::Ref(*r));
            }
        }
        let mut res = Dict::new();
        res.set(b"Font".to_vec(), Object::Ref(fonts_ref));
        if !xobjects.is_empty() {
            res.set(b"XObject".to_vec(), Object::Dict(xobjects));
        }
        let mut annots = Vec::new();
        for link in &page.links {
            if let Some(annot) = link_annot(&link.rect, &link.target, laid, &page_refs) {
                annots.push(Object::Ref(doc.add(annot)));
            }
        }
        let stream = doc.add(Object::Stream(Stream::flate(Dict::new(), &content)));
        let mut d = Dict::new();
        d.set(b"Type".to_vec(), Object::name("Page"));
        d.set(b"Parent".to_vec(), Object::Ref(tree));
        d.set(b"MediaBox".to_vec(), Object::Array(vec![0.into(), 0.into(), Object::Real(PAGE.0), Object::Real(PAGE.1)]));
        d.set(b"Resources".to_vec(), Object::Dict(res));
        d.set(b"Contents".to_vec(), Object::Ref(stream));
        if !annots.is_empty() {
            d.set(b"Annots".to_vec(), Object::Array(annots));
        }
        if let Some(r) = page_refs.get(i) {
            doc.set(*r, d);
        }
    }
    let count = i64::try_from(page_refs.len()).map_err(|_| err("too many pages".into()))?;
    doc.update_dict(tree, |d| {
        d.set(b"Count".to_vec(), Object::Int(count));
        d.set(b"Kids".to_vec(), Object::Array(page_refs.iter().map(|r| Object::Ref(*r)).collect()));
    })
    .map_err(|e| err(e.to_string()))?;
    if let Some(outlines) = outline(&mut doc, book, laid, &page_refs) {
        doc.update_dict(root, |d| {
            d.set(b"Outlines".to_vec(), Object::Ref(outlines));
            d.set(b"PageMode".to_vec(), Object::name("UseOutlines"));
        })
        .map_err(|e| err(e.to_string()))?;
    }
    let mut info = Dict::new();
    if !book.title.is_empty() {
        info.set(b"Title".to_vec(), PdfString::text(&book.title));
    }
    if !book.authors.is_empty() {
        info.set(b"Author".to_vec(), PdfString::text(&book.authors.join(", ")));
    }
    info.set(b"Producer".to_vec(), PdfString::text("Mekuri"));
    info.set(b"Creator".to_vec(), PdfString::text("EPUB laid out by Mekuri"));
    let info = doc.add(info);
    doc.trailer_mut().set(b"Info".to_vec(), Object::Ref(info));
    write_full(&doc, &SaveOptions::default()).map_err(|e| err(e.to_string()))
}

/// The font resources, and the metrics of each embedded face pages use (by its program face).
fn fonts(doc: &mut Document, faces: &Faces, used: &BTreeSet<Face>) -> Result<(Dict, HashMap<Face, Metrics>), EbookError> {
    let mut fonts = Dict::new();
    for face in Face::ALL {
        let Some(std) = face.std14() else { continue };
        let mut f = Dict::new();
        f.set(b"Type".to_vec(), Object::name("Font"));
        f.set(b"Subtype".to_vec(), Object::name("Type1"));
        f.set(b"BaseFont".to_vec(), Object::name(std.base_font()));
        f.set(b"Encoding".to_vec(), Object::name("WinAnsiEncoding"));
        fonts.set(face.resource().into_bytes(), Object::Ref(doc.add(f)));
    }
    let mut metrics = HashMap::new();
    for &face in used {
        let (bytes, family): (&[u8], String) = match face {
            Face::Fallback => match pdfcraft_fonts::document_latin_fonts(false).into_iter().next() {
                Some(f) => (f.bytes, f.family.to_string()),
                None => continue,
            },
            Face::Own(i, _) => match faces.programs.get(usize::from(i)) {
                Some(p) => {
                    let family: String = p.family.chars().filter(char::is_ascii_alphanumeric).collect();
                    (&p.bytes, if family.is_empty() { format!("BookFont{i}") } else { family })
                }
                None => continue,
            },
            _ => continue,
        };
        // A face that can't be embedded leaves its text to the standard faces (see `content`).
        let mut own = Dict::new();
        let Ok(name) = pdfcraft_fonts::embedding::embed(doc, &mut own, bytes, &family) else { continue };
        let Some(r) = own.reference(name.as_bytes()) else { continue };
        if let Some(d) = doc.dict(&Object::Ref(r)) {
            metrics.insert(face, Metrics::from_dict(doc, &d));
        }
        fonts.set(face.resource().into_bytes(), Object::Ref(r));
    }
    Ok((fonts, metrics))
}

/// A page's content stream and the pictures it shows.
fn content(draws: &[Draw], embedded: &HashMap<Face, Metrics>) -> (Vec<u8>, BTreeSet<usize>) {
    let mut out: Vec<u8> = Vec::new();
    let mut used = BTreeSet::new();
    let mut in_text = false;
    let mut font: Option<(Face, f64)> = None;
    let mut fill: Option<[f32; 3]> = None;
    let mut bold_drawn = false;
    for draw in draws {
        match draw {
            Draw::Text { x, y, face, size, text, color } => {
                let (program, shown) = match shown(face.program(), text, embedded) {
                    Some(s) => (face.program(), s),
                    // A face that can't draw it: the text in Times, `?` where WinAnsi has nothing.
                    None => (Face::Serif, pdfcraft_fonts::literal(&pdfcraft_fonts::win_ansi(text))),
                };
                let synth = if program == face.program() { face.synth() } else { 0 };
                if !in_text {
                    out.extend_from_slice(b"BT\n");
                    in_text = true;
                }
                if font != Some((program, *size)) {
                    let _ = writeln!(out, "/{} {:.2} Tf", program.resource(), size);
                    font = Some((program, *size));
                }
                let c = color.unwrap_or([0.0, 0.0, 0.0]);
                if fill != Some(c) {
                    let _ = writeln!(out, "{:.3} {:.3} {:.3} rg {:.3} {:.3} {:.3} RG", c[0], c[1], c[2], c[0], c[1], c[2]);
                    fill = Some(c);
                }
                // A style the book's font lacks is drawn over it: bold as an outline stroked
                // with the fill, italic as a slant.
                let bold = synth & SYNTH_BOLD != 0;
                if bold != bold_drawn {
                    if bold {
                        let _ = writeln!(out, "2 Tr {:.3} w", size * 0.03);
                    } else {
                        out.extend_from_slice(b"0 Tr\n");
                    }
                    bold_drawn = bold;
                }
                let slant = if synth & SYNTH_ITALIC != 0 { 0.2 } else { 0.0 };
                let _ = write!(out, "1 0 {slant} 1 {x:.2} {y:.2} Tm ");
                out.extend_from_slice(&shown);
                out.extend_from_slice(b" Tj\n");
            }
            Draw::Image { x, y, w, h, image } => {
                if in_text {
                    out.extend_from_slice(b"ET\n");
                    in_text = false;
                }
                used.insert(*image);
                let _ = writeln!(out, "q {w:.3} 0 0 {h:.3} {x:.3} {y:.3} cm /Im{image} Do Q");
            }
            Draw::Line { x1, y1, x2, y2, width } => {
                if in_text {
                    out.extend_from_slice(b"ET\n");
                    in_text = false;
                }
                let _ = writeln!(out, "q 0.4 G {width:.2} w {x1:.2} {y1:.2} m {x2:.2} {y2:.2} l S Q");
            }
        }
    }
    if in_text {
        out.extend_from_slice(b"ET\n");
    }
    (out, used)
}

/// The string operand showing `text` in `face`, or `None` when the face can't draw it.
fn shown(face: Face, text: &str, embedded: &HashMap<Face, Metrics>) -> Option<Vec<u8>> {
    if face.std14().is_some() {
        return Some(pdfcraft_fonts::literal(&pdfcraft_fonts::win_ansi(text)));
    }
    let codes = embedded.get(&face)?.encode(text)?;
    let mut out = Vec::with_capacity(codes.len() * 2 + 2);
    out.push(b'<');
    for b in codes {
        out.extend_from_slice(format!("{b:02X}").as_bytes());
    }
    out.push(b'>');
    Some(out)
}

/// Where a link inside the book lands: its target's page and height, else its chapter's first page.
fn destination(target: &Target, laid: &Laid, pages: &[ObjRef]) -> Option<Object> {
    let Target::Inside { path, fragment } = target else { return None };
    let at = fragment
        .as_ref()
        .and_then(|f| laid.anchors.get(&(path.clone(), f.clone())).copied())
        .or_else(|| laid.chapter_starts.get(path).map(|p| (*p, PAGE.1)));
    let (page, y) = at?;
    let page = *pages.get(page)?;
    Some(Object::Array(vec![Object::Ref(page), Object::name("XYZ"), Object::Null, Object::Real(y.min(PAGE.1)), Object::Null]))
}

fn link_annot(rect: &[f64; 4], target: &Target, laid: &Laid, pages: &[ObjRef]) -> Option<Dict> {
    let mut d = Dict::new();
    d.set(b"Type".to_vec(), Object::name("Annot"));
    d.set(b"Subtype".to_vec(), Object::name("Link"));
    d.set(b"Rect".to_vec(), Object::Array(rect.iter().map(|v| Object::Real(*v)).collect()));
    d.set(b"Border".to_vec(), Object::Array(vec![0.into(), 0.into(), 0.into()]));
    match target {
        Target::Uri(uri) => {
            let mut action = Dict::new();
            action.set(b"S".to_vec(), Object::name("URI"));
            action.set(b"URI".to_vec(), PdfString::literal(uri.as_bytes()));
            d.set(b"A".to_vec(), Object::Dict(action));
        }
        inside => d.set(b"Dest".to_vec(), destination(inside, laid, pages)?),
    }
    Some(d)
}

/// The outline: the book's table of contents, nested by level. `None` without one.
fn outline(doc: &mut Document, book: &Book, laid: &Laid, pages: &[ObjRef]) -> Option<ObjRef> {
    struct Entry {
        title: String,
        dest: Option<Object>,
        children: Vec<Entry>,
    }
    let mut roots: Vec<Entry> = Vec::new();
    for e in &book.toc {
        let dest = e.path.as_ref().and_then(|p| destination(&Target::Inside { path: p.clone(), fragment: e.fragment.clone() }, laid, pages));
        let entry = Entry { title: e.label.clone(), dest, children: Vec::new() };
        // Under the last entry of each level above it.
        let mut list = &mut roots;
        for _ in 1..e.level.max(1) {
            if list.is_empty() {
                break;
            }
            let last = list.len() - 1;
            list = &mut list[last].children;
        }
        list.push(entry);
    }
    if roots.is_empty() {
        return None;
    }
    fn add(doc: &mut Document, entries: &[Entry], parent: ObjRef) -> (Option<ObjRef>, Option<ObjRef>, i64) {
        let refs: Vec<ObjRef> = entries.iter().map(|_| doc.add(Object::Null)).collect();
        let mut count = 0;
        for (i, e) in entries.iter().enumerate() {
            let mut d = Dict::new();
            d.set(b"Title".to_vec(), PdfString::text(&e.title));
            d.set(b"Parent".to_vec(), Object::Ref(parent));
            if let Some(dest) = &e.dest {
                d.set(b"Dest".to_vec(), dest.clone());
            }
            if i > 0 {
                d.set(b"Prev".to_vec(), Object::Ref(refs[i - 1]));
            }
            if let Some(next) = refs.get(i + 1) {
                d.set(b"Next".to_vec(), Object::Ref(*next));
            }
            let (first, last, below) = add(doc, &e.children, refs[i]);
            if let (Some(first), Some(last)) = (first, last) {
                d.set(b"First".to_vec(), Object::Ref(first));
                d.set(b"Last".to_vec(), Object::Ref(last));
                // Closed: only the top level shows until opened.
                d.set(b"Count".to_vec(), Object::Int(-below));
            }
            doc.set(refs[i], d);
            count += 1;
        }
        (refs.first().copied(), refs.last().copied(), count)
    }
    let outlines = doc.add(Object::Null);
    let (first, last, count) = add(doc, &roots, outlines);
    let mut d = Dict::new();
    d.set(b"Type".to_vec(), Object::name("Outlines"));
    if let (Some(first), Some(last)) = (first, last) {
        d.set(b"First".to_vec(), Object::Ref(first));
        d.set(b"Last".to_vec(), Object::Ref(last));
    }
    d.set(b"Count".to_vec(), Object::Int(count));
    doc.set(outlines, d);
    Some(outlines)
}
