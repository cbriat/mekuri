//! Comments ▸ Export review notes: the comments on a document as a Markdown list a reviewer can
//! paste into a report, by page and in reading order, each marked passage quoted, with its note
//! and the replies under it.

use std::sync::Arc;

use pdfcraft_render::{Annotation, PageInfo, PageRenderer, PageText, RenderRequest, RequestKind};

use crate::{DocId, EditError, Session};

/// What a comment of `subtype` is called in the notes.
fn kind(a: &Annotation) -> Option<&'static str> {
    Some(match a.subtype.as_str() {
        "Highlight" => "Highlight",
        "Underline" => "Underline",
        "StrikeOut" => "Strikethrough",
        "Squiggly" => "Squiggly underline",
        "Text" => "Note",
        "FreeText" if a.intent.as_deref() == Some("FreeTextCallout") => "Callout",
        "FreeText" => "Text box",
        "Caret" => "Inserted text",
        "Square" => "Rectangle",
        "Circle" => "Oval",
        "Line" => "Line",
        "Polygon" | "PolyLine" => "Shape",
        "Ink" => "Drawing",
        "Stamp" => "Stamp",
        "FileAttachment" => "Attached file",
        "Sound" => "Sound",
        _ => return None,
    })
}

fn is_markup(a: &Annotation) -> bool {
    matches!(a.subtype.as_str(), "Highlight" | "Underline" | "StrikeOut" | "Squiggly")
}

/// The text a markup comment covers: the glyphs whose centre lies in one of its quadrilaterals,
/// in reading order, with spaces and line breaks as the page has them (a line break becomes a
/// space, and a word divided at a line end is joined again).
fn marked_text(a: &Annotation, info: &PageInfo, text: &PageText) -> String {
    let mut glyphs: Vec<usize> = Vec::new();
    for q in &a.quads {
        let corners: Vec<[f32; 2]> = q.chunks(2).map(|p| info.user_to_view(p[0], p[1])).collect();
        let (x0, x1) = corners.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[0]), hi.max(p[0])));
        let (y0, y1) = corners.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[1]), hi.max(p[1])));
        glyphs.extend(text.glyphs_in([x0, y0, x1, y1]));
    }
    glyphs.sort_unstable();
    glyphs.dedup();
    let mut out = String::new();
    let mut prev: Option<usize> = None;
    for i in glyphs {
        let Some(g) = text.glyphs.get(i) else { continue };
        if let Some(p) = prev {
            let new_line = text.line_of.get(p) != text.line_of.get(i);
            if new_line {
                if out.ends_with('-') {
                    out.pop();
                } else {
                    out.push(' ');
                }
            } else if text.space_before.get(i).copied().unwrap_or(false) || i > p + 1 {
                out.push(' ');
            }
        }
        out.push_str(&g.text);
        prev = Some(i);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Text on one line: every run of spaces and line breaks becomes one space.
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The notes as Markdown. `texts(page)` gives a page's text, for the passages markup comments cover.
pub fn review_notes(name: &str, pages: &[PageInfo], annotations: &[Annotation], texts: &mut dyn FnMut(usize) -> Option<Arc<PageText>>) -> String {
    let mut out = format!("# Review notes: {}\n", one_line(name));
    let shown: Vec<(usize, &Annotation)> =
        annotations.iter().enumerate().filter(|(_, a)| a.parent.is_none() && !a.grouped && !a.fill_sign && kind(a).is_some()).collect();
    if shown.is_empty() {
        out.push_str("\nThere are no comments.\n");
        return out;
    }
    // Replies, by the comment they answer: (page, position in /Annots).
    let replies = |a: &Annotation| -> Vec<&Annotation> {
        annotations.iter().filter(|r| r.parent == Some((a.page, a.index)) && !r.grouped && r.state.is_none()).collect()
    };
    let mut by_page: std::collections::BTreeMap<usize, Vec<&Annotation>> = std::collections::BTreeMap::new();
    for (_, a) in shown {
        by_page.entry(a.page).or_default().push(a);
    }
    for (page, mut list) in by_page {
        let info = pages.get(page);
        // Reading order: top to bottom as displayed, then left to right.
        let top_left = |a: &Annotation| {
            info.map_or((0.0, 0.0), |i| {
                let p = i.user_to_view(a.rect[0], a.rect[3]);
                let q = i.user_to_view(a.rect[2], a.rect[1]);
                (p[1].min(q[1]), p[0].min(q[0]))
            })
        };
        list.sort_by(|a, b| top_left(a).partial_cmp(&top_left(b)).unwrap_or(std::cmp::Ordering::Equal));
        let label = info.map(|i| i.label.as_str()).filter(|l| !l.is_empty() && *l != (page + 1).to_string());
        match label {
            Some(l) => out.push_str(&format!("\n## Page {} ({})\n\n", page + 1, one_line(l))),
            None => out.push_str(&format!("\n## Page {}\n\n", page + 1)),
        }
        let text = if list.iter().any(|a| is_markup(a)) { texts(page) } else { None };
        for a in list {
            let mut line = format!("- **{}**", kind(a).unwrap_or("Comment"));
            if let Some(author) = a.author.as_deref().map(one_line).filter(|s| !s.is_empty()) {
                line.push_str(&format!(" ({author})"));
            }
            if is_markup(a)
                && let (Some(info), Some(text)) = (info, text.as_deref())
            {
                let quoted = marked_text(a, info, text);
                if !quoted.is_empty() {
                    line.push_str(&format!(": “{quoted}”"));
                }
            }
            out.push_str(&line);
            out.push('\n');
            if let Some(note) = a.contents.as_deref().map(one_line).filter(|s| !s.is_empty()) {
                out.push_str(&format!("  {note}\n"));
            }
            for r in replies(a) {
                let who = r.author.as_deref().map(one_line).filter(|s| !s.is_empty()).unwrap_or_else(|| "Reply".into());
                if let Some(t) = r.contents.as_deref().map(one_line).filter(|s| !s.is_empty()) {
                    out.push_str(&format!("  - {who}: {t}\n"));
                }
            }
        }
    }
    out
}

impl Session {
    /// The review notes of document `id` as Markdown ([`review_notes`]). Refused when the
    /// document's security doesn't allow copying its text, which the notes quote.
    pub fn review_notes(&self, id: DocId) -> Result<String, EditError> {
        let doc = self.get(id).ok_or(EditError::NoDocument)?;
        doc.check_copying()?;
        let mut renderer: Option<PageRenderer> = None;
        let mut texts = |page: usize| {
            let r = renderer.get_or_insert_with(|| PageRenderer::new(doc.bytes.clone(), doc.config.clone()));
            r.render(RenderRequest { page, kind: RequestKind::Text, scale: 1.0, ..Default::default() }).text
        };
        Ok(review_notes(&doc.name, &doc.info.pages, &doc.info.annotations, &mut texts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_are_quoted_with_their_note_and_replies_by_page() {
        // "Page 1" is drawn at (20, 150) in 24 pt Helvetica on each 200 × 300 page.
        let mut s = Session::new().with_clock(|| 1_700_000_000);
        let id = s.open("paper.pdf", None, Arc::new(crate::tests::fixture(2)), None).expect("opens");
        let quad = [18.0, 172.0, 100.0, 172.0, 18.0, 146.0, 100.0, 146.0];
        let highlight = crate::NewAnnotation {
            page: 1,
            shape: crate::Shape::TextMarkup { kind: crate::Markup::Highlight, quads: vec![quad] },
            style: crate::Style::default(),
            contents: "The claim needs a reference.".into(),
            author: "Reviewer 2".into(),
        };
        s.apply(id, crate::Edit::AddAnnotation(highlight)).expect("highlighted");
        let notes = s.review_notes(id).expect("notes");
        let page2 = notes.find("## Page 2").expect("a section for page 2");
        assert!(notes.find("## Page 1").is_none(), "no section for a page without comments");
        let after = &notes[page2..];
        assert!(after.contains("**Highlight** (Reviewer 2)") && after.contains("“Page 2”"), "{notes}");
        assert!(after.contains("The claim needs a reference."), "{notes}");
    }
}
