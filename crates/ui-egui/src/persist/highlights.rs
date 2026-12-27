//! Highlights and notes in documents Mekuri reads but doesn't edit (EPUB, MOBI, DjVu), kept beside
//! the file in `<file>.highlights.json`. A highlight holds its text and a little of what comes
//! before and after, not a place on a page: an ebook's pages change with its text size, so it is
//! found again by its words, near the page it was made on.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use pdfcraft_render::PageText;

/// How many characters of context a highlight keeps on each side.
const CONTEXT: usize = 40;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Highlight {
    pub quote: String,
    #[serde(default)]
    pub before: String,
    #[serde(default)]
    pub after: String,
    /// The page it was made on (from 0), of `pages` pages then.
    pub page: usize,
    pub pages: usize,
    #[serde(default)]
    pub note: String,
    /// When it was made, `YYYY-MM-DD HH:MM`.
    #[serde(default)]
    pub made: String,
}

impl Highlight {
    /// A highlight of glyphs `range` of `text`, page `page` of `pages`.
    pub fn of(text: &PageText, range: std::ops::Range<usize>, page: usize, pages: usize) -> Option<Self> {
        let quote = text.text_of(range.clone()).trim().to_string();
        if quote.is_empty() {
            return None;
        }
        let before = text.text_of(range.start.saturating_sub(CONTEXT)..range.start);
        let after = text.text_of(range.end..range.end.saturating_add(CONTEXT).min(text.glyphs.len()));
        Some(Self {
            quote,
            before,
            after,
            page,
            pages: pages.max(1),
            note: String::new(),
            made: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
        })
    }

    /// The page it is likely on now the document has `pages` pages.
    pub fn expected_page(&self, pages: usize) -> usize {
        if self.pages == pages { self.page } else { (self.page as f64 * pages as f64 / self.pages.max(1) as f64).round() as usize }
    }

    /// The glyphs it covers in `text`, when it is there: of several matches, the one whose
    /// surrounding text is most like what it had.
    pub fn find_in(&self, text: &PageText) -> Option<std::ops::Range<usize>> {
        // Words divided at a line end may be laid out whole after the book is laid out again
        // (another text size), or divided elsewhere: the quote is also tried joined, and with
        // its hyphen but without the break (a compound).
        let mut matches = text.find(&self.quote);
        if self.quote.contains("-\n") {
            for variant in [self.quote.replace("-\n", ""), self.quote.replace("-\n", "-")] {
                matches.extend(text.find(&variant));
            }
        }
        let score = |r: &std::ops::Range<usize>| {
            let before = text.text_of(r.start.saturating_sub(CONTEXT)..r.start);
            let after = text.text_of(r.end..r.end.saturating_add(CONTEXT).min(text.glyphs.len()));
            common_suffix(&before, &self.before) + common_prefix(&after, &self.after)
        };
        matches.into_iter().max_by_key(score)
    }
}

fn squash(s: &str) -> Vec<char> {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect()
}

fn common_suffix(a: &str, b: &str) -> usize {
    let (a, b) = (squash(a), squash(b));
    a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count()
}

fn common_prefix(a: &str, b: &str) -> usize {
    let (a, b) = (squash(a), squash(b));
    a.iter().zip(b.iter()).take_while(|(x, y)| x == y).count()
}

/// A document's highlights, and the file they are kept in.
#[derive(Clone, Debug, Default)]
pub struct Highlights {
    pub path: PathBuf,
    pub items: Vec<Highlight>,
}

/// The file beside `document` that keeps its highlights.
pub fn file_for(document: &Path) -> PathBuf {
    let mut name = document.file_name().unwrap_or_default().to_os_string();
    name.push(".highlights.json");
    document.with_file_name(name)
}

impl Highlights {
    /// The highlights kept beside `document` (none when there is no file yet, or it can't be read).
    pub fn open(document: &Path) -> Self {
        let path = file_for(document);
        let items = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        Self { path, items }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(&self.items).map_err(std::io::Error::other)?;
        // Written beside and renamed over, so a reader never sees half of it.
        let part = self.path.with_extension("json.part");
        std::fs::write(&part, text)?;
        std::fs::rename(&part, &self.path)
    }

    /// The highlights as Markdown: a heading, then each quoted, with its note and page.
    pub fn markdown(&self, title: &str, page_now: &dyn Fn(&Highlight) -> usize) -> String {
        let mut out = format!("# Highlights: {title}\n");
        for h in &self.items {
            out.push_str("\n> ");
            out.push_str(&h.quote.split_whitespace().collect::<Vec<_>>().join(" "));
            out.push_str(&format!("\n\n(page {})", page_now(h) + 1));
            if !h.note.trim().is_empty() {
                out.push_str("\n\n");
                out.push_str(h.note.trim());
            }
            out.push('\n');
        }
        out
    }
}

/// The view-space rectangles covering glyphs `range` of `text`, one a line.
pub fn rects(text: &Arc<PageText>, range: std::ops::Range<usize>) -> Vec<[f32; 4]> {
    let mut out: Vec<(u32, [f32; 4])> = Vec::new();
    for i in range {
        let (Some(g), line) = (text.glyphs.get(i), text.line_of.get(i).copied().unwrap_or(0)) else { continue };
        match out.last_mut() {
            Some((l, r)) if *l == line => *r = [r[0].min(g.rect[0]), r[1].min(g.rect[1]), r[2].max(g.rect[2]), r[3].max(g.rect[3])],
            _ => out.push((line, g.rect)),
        }
    }
    out.into_iter().map(|(_, r)| r).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_sits_beside_the_document_and_reads_back() {
        let dir = std::env::temp_dir().join(format!("mekuri-highlights-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let book = dir.join("book.epub");
        assert_eq!(file_for(&book), dir.join("book.epub.highlights.json"));
        let mut h = Highlights::open(&book);
        assert!(h.items.is_empty());
        h.items.push(Highlight { quote: "a turning page".into(), page: 3, pages: 10, note: "lovely".into(), ..Default::default() });
        h.save().unwrap();
        let again = Highlights::open(&book);
        assert_eq!(again.items, h.items);
        let md = again.markdown("Book", &|h| h.expected_page(20));
        assert!(md.contains("> a turning page") && md.contains("lovely") && md.contains("(page 7)"), "{md}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
