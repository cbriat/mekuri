//! The library: the PDFs, ebooks and DjVu documents in the folders a reader keeps them in
//! (Zotero's storage folder among them), each with its cover and its text kept on disk so the
//! whole library can be searched.
//!
//! The index is a folder: `index.tsv` lists the files indexed (path, size and time changed, so a
//! changed file is indexed again), `covers/<key>.png` holds each first page drawn small, and
//! `text/<key>.txt` each document's text, its pages separated by form feeds. Search reads the
//! text files; nothing is sent anywhere.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

/// The extensions the library lists.
pub const EXTENSIONS: &[&str] = &["pdf", "epub", "mobi", "azw3", "azw", "djvu", "djv"];

/// The most files one scan lists.
pub const MAX_FILES: usize = 50_000;
/// The largest file indexed, bytes; a larger one is listed without cover or text.
pub const MAX_INDEXED_BYTES: u64 = 512 << 20;
/// The most pages whose text is kept per document.
pub const MAX_TEXT_PAGES: usize = 3_000;
/// How deep a scan goes below each folder.
const MAX_DEPTH: usize = 12;
/// Width of a cover, pixels.
pub const COVER_WIDTH: f32 = 240.0;

/// One document of the library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub size: u64,
    /// Seconds since 1970 the file last changed.
    pub modified: u64,
    pub title: String,
    pub author: String,
    pub pages: usize,
    /// The index has its cover and text (false for a file too large or unreadable).
    pub indexed: bool,
}

impl Entry {
    /// The name shown for it: its title, else its file name.
    pub fn display_title(&self) -> String {
        if self.title.trim().is_empty() {
            self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            self.title.clone()
        }
    }
}

/// A search hit: the entry, the page (from 0) and the text around the match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub entry: usize,
    pub page: usize,
    pub snippet: String,
}

/// The library index kept in a folder.
#[derive(Clone, Debug, Default)]
pub struct Library {
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
}

/// The file's key in the index folder: a stable 64-bit FNV-1a hash of its path.
pub fn key(path: &Path) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.to_string_lossy().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Whether the library lists `path` (by its extension).
pub fn is_listed(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// The documents in `folders` and below (hidden folders skipped, links not followed), sorted,
/// at most [`MAX_FILES`].
pub fn scan(folders: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = folders.iter().map(|f| (f.clone(), 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        for entry in read.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else { continue };
            let path = entry.path();
            if kind.is_dir() && depth < MAX_DEPTH {
                stack.push((path, depth + 1));
            } else if kind.is_file() && is_listed(&path) {
                found.push(path);
                if found.len() >= MAX_FILES {
                    found.sort();
                    return found;
                }
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

/// Size and change time of `path`.
fn stamp(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    Some((meta.len(), modified))
}

fn clean(s: &str) -> String {
    s.chars().map(|c| if c == '\t' || c == '\n' || c == '\r' { ' ' } else { c }).collect()
}

impl Library {
    /// The index in `dir` (empty when there is none yet).
    pub fn open(dir: &Path) -> Library {
        let mut entries = Vec::new();
        if let Ok(text) = std::fs::read_to_string(dir.join("index.tsv")) {
            for line in text.lines() {
                let f: Vec<&str> = line.split('\t').collect();
                if let [size, modified, pages, indexed, title, author, path] = f[..] {
                    entries.push(Entry {
                        path: PathBuf::from(path),
                        size: size.parse().unwrap_or(0),
                        modified: modified.parse().unwrap_or(0),
                        title: title.to_string(),
                        author: author.to_string(),
                        pages: pages.parse().unwrap_or(0),
                        indexed: indexed == "1",
                    });
                }
            }
        }
        Library { dir: dir.to_path_buf(), entries }
    }

    /// Writes `index.tsv` (atomically).
    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let mut out = Vec::new();
        for e in &self.entries {
            let path = e.path.to_string_lossy();
            if path.contains(['\t', '\n', '\r']) {
                continue;
            }
            let _ = writeln!(
                out,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                e.size,
                e.modified,
                e.pages,
                u8::from(e.indexed),
                clean(&e.title),
                clean(&e.author),
                path
            );
        }
        let tmp = self.dir.join("index.tsv.part");
        std::fs::write(&tmp, out)?;
        std::fs::rename(tmp, self.dir.join("index.tsv"))
    }

    pub fn cover_path(&self, path: &Path) -> PathBuf {
        self.dir.join("covers").join(format!("{}.png", key(path)))
    }

    pub fn text_path(&self, path: &Path) -> PathBuf {
        self.dir.join("text").join(format!("{}.txt", key(path)))
    }

    /// The files of `found` the index lacks or has an older state of, and those it has that are
    /// gone from `found` (whose entries, covers and text are removed now).
    pub fn plan(&mut self, found: &[PathBuf]) -> Vec<PathBuf> {
        let wanted: std::collections::HashSet<&PathBuf> = found.iter().collect();
        let gone: Vec<PathBuf> = self.entries.iter().filter(|e| !wanted.contains(&e.path)).map(|e| e.path.clone()).collect();
        for path in &gone {
            let _ = std::fs::remove_file(self.cover_path(path));
            let _ = std::fs::remove_file(self.text_path(path));
        }
        self.entries.retain(|e| wanted.contains(&e.path));
        let known: HashMap<&PathBuf, (u64, u64)> = self.entries.iter().map(|e| (&e.path, (e.size, e.modified))).collect();
        found.iter().filter(|p| stamp(p).is_none_or(|s| known.get(p) != Some(&s))).cloned().collect()
    }

    /// Indexes `path`: its cover, its text and its entry (replacing an older one).
    pub fn index(&mut self, path: &Path, book_text_size: f64) {
        let entry = index_file(&self.dir, path, book_text_size);
        match self.entries.iter_mut().find(|e| e.path == path) {
            Some(e) => *e = entry,
            None => self.entries.push(entry),
        }
    }

    /// Entries in display order: by title, case ignored.
    pub fn sorted(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.entries.len()).collect();
        order.sort_by_cached_key(|&i| self.entries[i].display_title().to_lowercase());
        order
    }

    /// Every page of the library whose text holds `query` (case ignored; spaces and line ends
    /// count as one space), at most `limit` hits, documents in display order.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        let needle = fold(query);
        let needle = needle.trim();
        if needle.is_empty() {
            return Vec::new();
        }
        let mut hits = Vec::new();
        for i in self.sorted() {
            let e = &self.entries[i];
            let title_hit = fold(&e.display_title()).contains(needle) || fold(&e.author).contains(needle);
            let Ok(text) = std::fs::read_to_string(self.text_path(&e.path)) else {
                if title_hit {
                    hits.push(Hit { entry: i, page: 0, snippet: String::new() });
                }
                continue;
            };
            let before = hits.len();
            for (page, page_text) in text.split('\u{c}').enumerate() {
                let folded = fold(page_text);
                if let Some(at) = folded.find(needle) {
                    hits.push(Hit { entry: i, page, snippet: snippet(&folded, at, needle.len()) });
                    if hits.len() >= limit {
                        return hits;
                    }
                }
            }
            if hits.len() == before && title_hit {
                hits.push(Hit { entry: i, page: 0, snippet: String::new() });
            }
            if hits.len() >= limit {
                break;
            }
        }
        hits
    }
}

/// `s` lowercased with runs of white space as one space, for matching.
fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        if space && !out.is_empty() {
            out.push(' ');
        }
        space = false;
        out.extend(c.to_lowercase());
    }
    out
}

/// About 60 characters either side of the match at byte `at`, `len` bytes long.
fn snippet(text: &str, at: usize, len: usize) -> String {
    let start = text[..at].char_indices().rev().nth(60).map_or(0, |(i, _)| i);
    let end = text[at + len..].char_indices().nth(60).map_or(text.len(), |(i, _)| at + len + i);
    let mut s = String::new();
    if start > 0 {
        s.push('…');
    }
    s.push_str(&text[start..end]);
    if end < text.len() {
        s.push('…');
    }
    s
}

/// The pages `bytes` shows: an ebook laid out at `book_text_size`, anything else as it is.
fn readable(bytes: Vec<u8>, name: &str, book_text_size: f64) -> Option<Arc<Vec<u8>>> {
    let epub_named = bytes.starts_with(b"PK\x03\x04") && name.to_ascii_lowercase().ends_with(".epub");
    if pdfcraft_ebook::is_ebook(&bytes) || epub_named {
        pdfcraft_ebook::ebook_to_pdf(&bytes, &pdfcraft_ebook::Settings { text_size: book_text_size }).ok().map(Arc::new)
    } else {
        Some(Arc::new(bytes))
    }
}

/// Indexes one file into `dir`: an entry always (unindexed when it can't be read).
fn index_file(dir: &Path, path: &Path, book_text_size: f64) -> Entry {
    let (size, modified) = stamp(path).unwrap_or((0, 0));
    let mut entry = Entry { path: path.to_path_buf(), size, modified, title: String::new(), author: String::new(), pages: 0, indexed: false };
    if size == 0 || size > MAX_INDEXED_BYTES {
        return entry;
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Some(bytes) = std::fs::read(path).ok().and_then(|b| readable(b, &name, book_text_size)) else { return entry };
    let lib = Library { dir: dir.to_path_buf(), entries: Vec::new() };
    let read = crate::doc_state::guard(|| {
        let info = pdfcraft_render::inspect(bytes.clone(), None).ok()?;
        let mut renderer = pdfcraft_render::PageRenderer::new(bytes, Default::default());
        let pages = info.pages.len();
        // The cover: the first page, COVER_WIDTH pixels wide.
        let cover = info.pages.first().and_then(|p| {
            let scale = (COVER_WIDTH / p.width.max(1.0)).min(4.0);
            let shown = renderer.render(pdfcraft_render::RenderRequest { page: 0, scale, preview: true, ..Default::default() });
            shown.error.is_none().then_some(()).and_then(|()| crate::export::encode_png(shown.width, shown.height, &shown.rgba).ok())
        });
        let mut text = String::new();
        for page in 0..pages.min(MAX_TEXT_PAGES) {
            if page > 0 {
                text.push('\u{c}');
            }
            let shown = renderer.render(pdfcraft_render::RenderRequest { page, kind: pdfcraft_render::RequestKind::Text, ..Default::default() });
            if let Some(t) = shown.text {
                text.push_str(&t.plain_text().replace('\u{c}', " "));
            }
        }
        Some((info.title.unwrap_or_default(), info.author.unwrap_or_default(), pages, cover, text))
    })
    .ok()
    .flatten();
    let Some((title, author, pages, cover, text)) = read else { return entry };
    let write =
        |to: PathBuf, data: &[u8]| -> bool { to.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok()) && std::fs::write(to, data).is_ok() };
    if let Some(png) = cover {
        write(lib.cover_path(path), &png);
    }
    entry.indexed = write(lib.text_path(path), text.as_bytes());
    entry.title = title.trim().to_string();
    entry.author = author.trim().to_string();
    entry.pages = pages;
    entry
}

/// Zotero's storage folder, where it keeps attachments, when there is one in the usual place.
pub fn zotero_storage() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)?;
    let dir = home.join("Zotero").join("storage");
    dir.is_dir().then_some(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_folds_case_and_spaces_and_tells_the_page() {
        let dir = std::env::temp_dir().join(format!("mekuri-library-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let lib = Library {
            dir: dir.clone(),
            entries: vec![Entry {
                path: PathBuf::from("/x/a.pdf"),
                size: 1,
                modified: 1,
                title: "Rivers".into(),
                author: "An Author".into(),
                pages: 2,
                indexed: true,
            }],
        };
        let text = lib.text_path(Path::new("/x/a.pdf"));
        std::fs::create_dir_all(text.parent().unwrap()).unwrap();
        std::fs::write(&text, "first page\u{c}the Slow\n  turning of the seasons").unwrap();
        let hits = lib.search("slow turning", 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].page, 1, "on the second page");
        assert!(hits[0].snippet.contains("slow turning"));
        assert!(lib.search("absent words", 10).is_empty());
        assert_eq!(lib.search("an author", 10).len(), 1, "the author is found too");
        lib.save().unwrap();
        assert_eq!(Library::open(&dir).entries, lib.entries, "the index reads back");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
