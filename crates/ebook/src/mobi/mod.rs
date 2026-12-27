//! Kindle books: Mobipocket (MOBI 6, `.mobi`, `.prc`, `.azw`) and KF8 (`.azw3`, and the KF8 part of
//! a combined file), read into the same chapters of HTML an EPUB gives, which the layout sets.
//!
//! - MOBI 6 is one text: `filepos` links name byte offsets in it, pictures are `recindex` image
//!   records, `<mbp:pagebreak>` starts a page. The targets become `<a id>` anchors there.
//! - KF8 stores each XHTML file as a skeleton with fragments inserted at given places (the SKEL
//!   and FRAG indexes), its CSS as further flows (FDST), and `kindle:pos:fid:…:off:…` links to a
//!   fragment and an offset in it, `kindle:embed:…` pictures, `kindle:flow:…` stylesheets.
//!
//! Books with DRM are refused, as are texts in the HUFF/CDIC compression, which isn't read yet.

mod index;
mod pdb;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::sync::Arc;

use craft_epub::TocEntry;

use crate::EbookError;
use crate::book::{Book, Chapter, chapter};
pub(crate) use pdb::is_mobi;
use pdb::{Pdb, be16, be32};

/// The most text a book is read with.
const MAX_TEXT: usize = 256 << 20;

struct Header<'a> {
    /// The record this header is (0, or the KF8 part's first record); its record numbers count from it.
    base: usize,
    record: &'a [u8],
    compression: u16,
    text_len: usize,
    text_records: usize,
    encryption: u16,
    encoding: u32,
    version: u32,
    extra_flags: u16,
    exth: Vec<(u32, &'a [u8])>,
}

fn header<'a>(pdb: &Pdb<'a>, base: usize) -> Result<Header<'a>, EbookError> {
    let bad = |why: &str| EbookError::NotEbook(why.to_string());
    let r = pdb.record(base).ok_or_else(|| bad("its first record is missing"))?;
    if r.get(16..20) != Some(b"MOBI") {
        return Err(bad("it has no MOBI header"));
    }
    let header_len = be32(r, 20).ok_or_else(|| bad("its MOBI header is cut short"))? as usize;
    let mut exth = Vec::new();
    if be32(r, 128).is_some_and(|f| f & 0x40 != 0) {
        let at = 16 + header_len;
        if r.get(at..at + 4) == Some(b"EXTH") {
            let count = be32(r, at + 8).unwrap_or(0).min(4096);
            let mut p = at + 12;
            for _ in 0..count {
                let (Some(kind), Some(len)) = (be32(r, p), be32(r, p + 4)) else { break };
                let len = len as usize;
                let Some(data) = r.get(p + 8..p.saturating_add(len)) else { break };
                exth.push((kind, data));
                p += len.max(8);
            }
        }
    }
    Ok(Header {
        base,
        record: r,
        compression: be16(r, 0).unwrap_or(0),
        text_len: be32(r, 4).unwrap_or(0) as usize,
        text_records: usize::from(be16(r, 8).unwrap_or(0)),
        encryption: be16(r, 12).unwrap_or(0),
        encoding: be32(r, 28).unwrap_or(1252),
        version: be32(r, 36).unwrap_or(0),
        // Valid from the header length that has them.
        extra_flags: if header_len >= 0xE4 { be16(r, 0xF2).unwrap_or(0) } else { 0 },
        exth,
    })
}

impl Header<'_> {
    /// A record-number field of this header, counted from the database's first record.
    fn record_field(&self, at: usize) -> Option<usize> {
        be32(self.record, at).filter(|v| *v != u32::MAX).map(|v| self.base + v as usize)
    }

    fn exth(&self, kind: u32) -> Option<&[u8]> {
        self.exth.iter().find(|(k, _)| *k == kind).map(|(_, d)| *d)
    }

    fn title(&self) -> String {
        let updated = self.exth(503).map(|t| String::from_utf8_lossy(t).trim().to_string()).filter(|t| !t.is_empty());
        updated.unwrap_or_else(|| {
            let (at, len) = (be32(self.record, 84).unwrap_or(0) as usize, be32(self.record, 88).unwrap_or(0) as usize);
            self.record.get(at..at.saturating_add(len)).map(|n| self.decode(n).trim().to_string()).unwrap_or_default()
        })
    }

    fn authors(&self) -> Vec<String> {
        self.exth.iter().filter(|(k, _)| *k == 100).map(|(_, a)| String::from_utf8_lossy(a).trim().to_string()).filter(|a| !a.is_empty()).collect()
    }

    /// The book's language (EXTH 524, `en`, `ja`…).
    fn language(&self) -> Option<String> {
        self.exth(524).map(|l| String::from_utf8_lossy(l).trim().to_string()).filter(|l| !l.is_empty())
    }

    fn decode(&self, bytes: &[u8]) -> String {
        if self.encoding == 1252 { encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned() } else { String::from_utf8_lossy(bytes).into_owned() }
    }

    /// The book's text, decompressed.
    fn text(&self, pdb: &Pdb<'_>) -> Result<Vec<u8>, EbookError> {
        if self.encryption != 0 {
            return Err(EbookError::Drm);
        }
        let want = self.text_len.min(MAX_TEXT);
        let mut text = Vec::with_capacity(want);
        for i in 1..=self.text_records {
            let Some(record) = pdb.record(self.base + i) else { break };
            let body = pdb::strip_trailing(record, self.extra_flags);
            match self.compression {
                1 => text.extend_from_slice(body),
                2 => pdb::palmdoc(body, &mut text, 64 << 10),
                17480 => return Err(EbookError::Unsupported("its text is compressed with HUFF/CDIC, which Mekuri doesn't read yet".into())),
                other => return Err(EbookError::NotEbook(format!("its text is compressed in an unknown way ({other})"))),
            }
            if text.len() >= want {
                break;
            }
        }
        text.truncate(want);
        if text.is_empty() {
            return Err(EbookError::Empty);
        }
        Ok(text)
    }

    /// Picture `n` of the book (1 is the first image record).
    fn resource<'a>(&self, pdb: &Pdb<'a>, n: usize) -> Option<&'a [u8]> {
        let first = self.record_field(108)?;
        pdb.record(first.checked_add(n.checked_sub(1)?)?)
    }
}

pub(crate) fn read(bytes: &[u8]) -> Result<Book, EbookError> {
    let pdb = Pdb::parse(bytes)?;
    let first = header(&pdb, 0)?;
    // A combined file holds the newer KF8 version after a boundary: read that one.
    if let Some(boundary) = first.exth(121).and_then(|v| be32(v, 0))
        && let Ok(kf8) = header(&pdb, boundary as usize)
        && kf8.version >= 8
    {
        return read_kf8(&pdb, &kf8);
    }
    if first.version >= 8 { read_kf8(&pdb, &first) } else { read_mobi6(&pdb, &first) }
}

/// The insertions that make `text` ready: `<a id="{prefix}{offset}">` at each of `targets`, moved
/// out of a tag it would fall inside.
fn anchors(text: &mut Vec<u8>, targets: &BTreeSet<usize>, prefix: &str) {
    for &t in targets.iter().rev() {
        let mut at = t.min(text.len());
        let before = &text[..at];
        if let Some(lt) = before.iter().rposition(|&b| b == b'<')
            && before.iter().rposition(|&b| b == b'>').is_none_or(|gt| gt < lt)
        {
            at = lt;
        }
        let tag = format!("<a id=\"{prefix}{t}\"></a>");
        text.splice(at..at, tag.into_bytes());
    }
}

/// `text` with every attribute `name=value` (quoted or not) replaced by what `with` makes of
/// its value.
fn rewrite_attr(text: &[u8], name: &[u8], with: &dyn Fn(&str) -> String) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with(name) && text.get(i + name.len()) == Some(&b'=') && (i == 0 || text[i - 1].is_ascii_whitespace()) {
            let mut j = i + name.len() + 1;
            let quote = text.get(j).copied().filter(|q| matches!(q, b'"' | b'\''));
            if quote.is_some() {
                j += 1;
            }
            let start = j;
            while j < text.len() && Some(text[j]) != quote && !(quote.is_none() && (text[j].is_ascii_whitespace() || matches!(text[j], b'>' | b'/')))
            {
                j += 1;
            }
            let value = String::from_utf8_lossy(&text[start..j]);
            out.extend_from_slice(with(&value).as_bytes());
            i = if quote.is_some() { (j + 1).min(text.len()) } else { j };
            continue;
        }
        out.push(text[i]);
        i += 1;
    }
    out
}

fn replace_all(text: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}

/// The table of contents an NCX index gives: each entry's label, depth, and where it leads.
fn toc(index: Option<index::Index<'_>>, mut target: impl FnMut(&index::Entry) -> Option<(String, String)>) -> Vec<TocEntry> {
    let Some(index) = index else { return Vec::new() };
    let mut out = Vec::new();
    for e in &index.entries {
        let Some(label) = e.value(3, 0).and_then(|o| index.string(o)).map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")) else { continue };
        let level = u8::try_from(e.value(4, 0).unwrap_or(0).min(8)).unwrap_or(0) + 1;
        let (path, fragment) = target(e).map_or((None, None), |(p, f)| (Some(p), Some(f)));
        out.push(TocEntry { label, path, fragment, level });
    }
    out
}

const MOBI6_PAGE: &str = "book.html";

fn read_mobi6(pdb: &Pdb<'_>, h: &Header<'_>) -> Result<Book, EbookError> {
    let mut text = h.text(pdb)?;
    let ncx = h.record_field(0xF4).and_then(|r| index::read(pdb, r));
    // Every place a link or the table of contents leads to.
    let mut targets = BTreeSet::new();
    let mut i = 0;
    while let Some(p) = text[i..].windows(8).position(|w| w == b"filepos=").map(|p| p + i) {
        let digits: String =
            text[p + 8..].iter().skip_while(|c| matches!(c, b'"' | b'\'')).take_while(|c| c.is_ascii_digit()).map(|&c| char::from(c)).collect();
        if let Ok(n) = digits.parse::<usize>() {
            targets.insert(n);
        }
        i = p + 8;
    }
    if let Some(ncx) = &ncx {
        targets.extend(ncx.entries.iter().filter_map(|e| e.value(1, 0)).filter_map(|o| usize::try_from(o).ok()));
    }
    anchors(&mut text, &targets, "fp");
    let text = rewrite_attr(&text, b"filepos", &|v| format!("href=\"#fp{}\"", v.trim().parse::<usize>().unwrap_or(0)));
    let text = rewrite_attr(&text, b"recindex", &|v| format!("src=\"recindex:{}\"", v.trim().parse::<usize>().unwrap_or(0)));
    let text = replace_all(&text, b"<mbp:pagebreak/>", b"<div style=\"page-break-before: always\"></div>");
    let text = replace_all(&text, b"<mbp:pagebreak>", b"<div style=\"page-break-before: always\"></div>");
    let text = replace_all(&text, b"</mbp:pagebreak>", b"");
    let html = h.decode(&text);
    let pictures = |src: &str| -> Option<Arc<Vec<u8>>> {
        let n = src.strip_prefix("recindex:")?.parse::<usize>().ok()?;
        h.resource(pdb, n).map(|r| Arc::new(r.to_vec()))
    };
    let mut chapters: Vec<Chapter> = Vec::new();
    // The cover the metadata names, when the text doesn't start with a picture of its own.
    if let Some(cover) = h.exth(201).and_then(|v| be32(v, 0))
        && !html.get(..html.len().min(4096)).unwrap_or_default().contains("recindex:")
    {
        let n = cover as usize + 1;
        let load = |_: &str| h.resource(pdb, n).map(|r| Arc::new(r.to_vec()));
        chapters.push(chapter("cover.html".into(), "<html><body><img src=\"cover\"/></body></html>", &|_| None, &load));
    }
    chapters.push(chapter(MOBI6_PAGE.into(), &html, &|_| None, &pictures));
    let toc = toc(ncx, |e| Some((MOBI6_PAGE.to_string(), format!("fp{}", e.value(1, 0)?))));
    Ok(Book { title: h.title(), authors: h.authors(), chapters, toc, language: h.language(), fonts: Vec::new() })
}

/// A number in Kindle's base 32 (`0`–`9`, `A`–`V`).
fn base32(s: &str) -> Option<usize> {
    let mut v: usize = 0;
    for c in s.chars() {
        v = v.checked_mul(32)?.checked_add(c.to_digit(32)? as usize)?;
    }
    Some(v)
}

/// The place a `kindle:pos:fid:XXXX:off:YYYY` reference at `at` names, and its length.
fn kindle_pos(text: &[u8], at: usize) -> Option<((usize, usize), usize)> {
    let rest = text.get(at..)?.strip_prefix(b"kindle:pos:fid:")?;
    let fid_len = rest.iter().take_while(|c| c.is_ascii_alphanumeric()).count();
    let fid = base32(std::str::from_utf8(&rest[..fid_len]).ok()?)?;
    let rest = rest[fid_len..].strip_prefix(b":off:")?;
    let off_len = rest.iter().take_while(|c| c.is_ascii_alphanumeric()).count();
    let off = base32(std::str::from_utf8(&rest[..off_len]).ok()?)?;
    Some(((fid, off), 15 + fid_len + 5 + off_len))
}

fn read_kf8(pdb: &Pdb<'_>, h: &Header<'_>) -> Result<Book, EbookError> {
    let text = h.text(pdb)?;
    // The text's flows: the XHTML first, then stylesheets and pictures.
    let mut flows: Vec<(usize, usize)> = Vec::new();
    if let Some(fdst) = h.record_field(0xC0).and_then(|r| pdb.record(r)).filter(|r| r.get(..4) == Some(b"FDST")) {
        let count = be32(fdst, 8).unwrap_or(0).min(10_000) as usize;
        for k in 0..count {
            let (Some(a), Some(b)) = (be32(fdst, 12 + 8 * k), be32(fdst, 16 + 8 * k)) else { break };
            let (a, b) = (a as usize, b as usize);
            if a <= b && b <= text.len() {
                flows.push((a, b));
            }
        }
    }
    let flow = |n: usize| -> &[u8] { flows.get(n).map_or(if n == 0 { &text[..] } else { &[] }, |&(a, b)| &text[a..b]) };
    let raw = flow(0);
    // The XHTML files: each skeleton with its fragments put in, in order.
    let skel = h.record_field(0xFC).and_then(|r| index::read(pdb, r));
    let frag = h.record_field(0xF8).and_then(|r| index::read(pdb, r));
    let mut files: Vec<Vec<u8>> = Vec::new();
    // Each fragment's file and where it starts in it.
    let mut placed: Vec<(usize, usize)> = Vec::new();
    match (&skel, &frag) {
        (Some(skel), Some(frag)) => {
            let mut next = 0;
            for (k, s) in skel.entries.iter().enumerate() {
                let (count, start, len) =
                    (s.value(1, 0).unwrap_or(0) as usize, s.value(6, 0).unwrap_or(0) as usize, s.value(6, 1).unwrap_or(0) as usize);
                let Some(body) = raw.get(start..start.saturating_add(len)) else { continue };
                let mut file = body.to_vec();
                let pieces = start + len;
                for f in frag.entries.iter().skip(next).take(count) {
                    let insert: usize = std::str::from_utf8(&f.label).ok().and_then(|l| l.parse().ok()).unwrap_or(start);
                    let at = insert.saturating_sub(start).min(file.len());
                    let (off, flen) = (f.value(6, 0).unwrap_or(0) as usize, f.value(6, 1).unwrap_or(0) as usize);
                    if let Some(piece) = raw.get(pieces + off..(pieces + off).saturating_add(flen)) {
                        file.splice(at..at, piece.iter().copied());
                    }
                    placed.push((k, at));
                }
                next += count;
                files.push(file);
            }
        }
        _ => files.push(raw.to_vec()),
    }
    // Where each `kindle:pos` leads: a file and a byte in it.
    let resolve = |fid: usize, off: usize| placed.get(fid).map(|&(file, at)| (file, at + off));
    let mut targets: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); files.len()];
    for file in &files {
        let mut i = 0;
        while let Some(p) = file[i..].windows(15).position(|w| w == b"kindle:pos:fid:").map(|p| p + i) {
            if let Some(((fid, off), _)) = kindle_pos(file, p)
                && let Some((f, at)) = resolve(fid, off)
                && let Some(t) = targets.get_mut(f)
            {
                t.insert(at);
            }
            i = p + 15;
        }
    }
    let ncx = h.record_field(0xF4).and_then(|r| index::read(pdb, r));
    if let Some(ncx) = &ncx {
        for e in &ncx.entries {
            if let (Some(fid), Some(off)) = (e.value(6, 0), e.value(6, 1))
                && let Some((f, at)) = resolve(fid as usize, off as usize)
                && let Some(t) = targets.get_mut(f)
            {
                t.insert(at);
            }
        }
    }
    let css = |href: &str| -> Option<String> {
        let n = base32(href.strip_prefix("kindle:flow:")?.split(['?', '#']).next()?)?;
        Some(String::from_utf8_lossy(flow(n)).into_owned())
    };
    let pictures = |src: &str| -> Option<Arc<Vec<u8>>> {
        let n = base32(src.strip_prefix("kindle:embed:")?.split(['?', '#']).next()?)?;
        h.resource(pdb, n).map(|r| Arc::new(r.to_vec()))
    };
    let mut chapters = Vec::new();
    for (k, mut file) in files.into_iter().enumerate() {
        if let Some(t) = targets.get(k) {
            anchors(&mut file, t, "kp");
        }
        // Links to `file{n}.html#kp{byte}`; an SVG flow (a cover) to the picture it shows.
        let mut out = Vec::with_capacity(file.len());
        let mut i = 0;
        while i < file.len() {
            if let Some(((fid, off), len)) = kindle_pos(&file, i) {
                match resolve(fid, off) {
                    Some((f, at)) => out.extend_from_slice(format!("file{f}.html#kp{at}").as_bytes()),
                    None => out.extend_from_slice(b"#"),
                }
                i += len;
                continue;
            }
            if file[i..].starts_with(b"kindle:flow:") {
                let len = file[i..].iter().take_while(|c| !matches!(c, b'"' | b'\'' | b')' | b' ' | b'>')).count();
                let reference = String::from_utf8_lossy(&file[i..i + len]).into_owned();
                if reference.contains("image/svg") {
                    let svg = css(&reference).unwrap_or_default();
                    if let Some(p) = svg.find("kindle:embed:") {
                        let embed: String = svg[p..].chars().take_while(|c| !matches!(c, '"' | '\'' | ')' | ' ' | '>')).collect();
                        out.extend_from_slice(embed.as_bytes());
                        i += len;
                        continue;
                    }
                }
            }
            out.push(file[i]);
            i += 1;
        }
        chapters.push(chapter(format!("file{k}.html"), &String::from_utf8_lossy(&out), &css, &pictures));
    }
    let toc = toc(ncx, |e| {
        let (f, at) = resolve(e.value(6, 0)? as usize, e.value(6, 1)? as usize)?;
        Some((format!("file{f}.html"), format!("kp{at}")))
    });
    Ok(Book { title: h.title(), authors: h.authors(), chapters, toc, language: h.language(), fonts: Vec::new() })
}
