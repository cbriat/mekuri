//! Kindle books made here byte by byte (our own text): a Palm database, the MOBI headers, and for
//! KF8 the skeleton and fragment indexes and the flows, laid out and read back as PDFs.

use std::sync::Arc;

use pdfcraft_render::{LinkTarget, PageRenderer, RenderRequest, RequestKind};

use crate::{EbookError, Settings, ebook_to_pdf, is_kindle};

fn be32(v: u32) -> [u8; 4] {
    v.to_be_bytes()
}

/// A Palm database of `records`, typed as a Mobipocket book.
fn pdb(records: &[Vec<u8>]) -> Vec<u8> {
    let head = 78 + 8 * records.len() + 2;
    let mut out = vec![0u8; head];
    out[..4].copy_from_slice(b"Test");
    out[60..68].copy_from_slice(b"BOOKMOBI");
    out[76..78].copy_from_slice(&(records.len() as u16).to_be_bytes());
    let mut at = head;
    for (i, r) in records.iter().enumerate() {
        out[78 + 8 * i..82 + 8 * i].copy_from_slice(&be32(at as u32));
        at += r.len();
    }
    for r in records {
        out.extend_from_slice(r);
    }
    out
}

/// Record 0: an uncompressed text of `text_len` bytes in `text_records` records, MOBI `version`,
/// `encryption`, the record-number `fields` given, and the title and author in EXTH.
fn record0(text_len: usize, text_records: u16, version: u32, encryption: u16, fields: &[(usize, u32)]) -> Vec<u8> {
    let mut r = vec![0u8; 16 + 264];
    r[0..2].copy_from_slice(&1u16.to_be_bytes());
    r[4..8].copy_from_slice(&be32(text_len as u32));
    r[8..10].copy_from_slice(&text_records.to_be_bytes());
    r[10..12].copy_from_slice(&4096u16.to_be_bytes());
    r[12..14].copy_from_slice(&encryption.to_be_bytes());
    r[16..20].copy_from_slice(b"MOBI");
    r[20..24].copy_from_slice(&be32(264));
    r[24..28].copy_from_slice(&be32(2));
    r[28..32].copy_from_slice(&be32(65001));
    r[36..40].copy_from_slice(&be32(version));
    for at in (0x6C..0x118).step_by(4) {
        r[at..at + 4].copy_from_slice(&be32(u32::MAX));
    }
    r[0x80..0x84].copy_from_slice(&be32(0x40));
    r[0xF0..0xF4].copy_from_slice(&be32(0));
    for &(at, v) in fields {
        r[at..at + 4].copy_from_slice(&be32(v));
    }
    let exth_record = |kind: u32, data: &[u8]| [&be32(kind)[..], &be32(8 + data.len() as u32), data].concat();
    let records = [exth_record(503, b"The Lantern Keeper"), exth_record(100, b"A. Writer")].concat();
    r.extend_from_slice(b"EXTH");
    r.extend_from_slice(&be32(12 + records.len() as u32));
    r.extend_from_slice(&be32(2));
    r.extend_from_slice(&records);
    r
}

/// The text cut into records of at most 4096 bytes.
fn text_records(text: &[u8]) -> Vec<Vec<u8>> {
    text.chunks(4096).map(<[u8]>::to_vec).collect()
}

fn page_text(pdf: &[u8], page: usize) -> String {
    let mut r = PageRenderer::new(Arc::new(pdf.to_vec()), Default::default());
    r.render(RenderRequest { page, kind: RequestKind::Text, ..Default::default() }).text.expect("a text layer").plain_text()
}

fn pages_with(pdf: &[u8], needle: &str) -> Vec<usize> {
    let pages = pdfcraft_render::inspect(Arc::new(pdf.to_vec()), None).unwrap().pages.len();
    (0..pages).filter(|&p| page_text(pdf, p).contains(needle)).collect()
}

fn filler() -> String {
    (0..60).map(|i| format!("<p>Line {i} of the long road past the lighthouse.</p>")).collect()
}

#[test]
fn a_mobi_link_by_byte_offset_lands_where_it_points() {
    let head = format!("<html><body><p>Go <a filepos=0000000000>to the lantern</a>.</p>{}<mbp:pagebreak/>", filler());
    let target = head.len();
    let text = format!("{}<p>The lantern burned Quixotically.</p></body></html>", head.replacen("0000000000", &format!("{target:010}"), 1));
    let mut records = vec![record0(text.len(), 0, 6, 0, &[])];
    let body = text_records(text.as_bytes());
    records[0][8..10].copy_from_slice(&(body.len() as u16).to_be_bytes());
    records.extend(body);
    let book = pdb(&records);
    assert!(is_kindle(&book));

    let pdf = ebook_to_pdf(&book, &Settings::default()).unwrap();
    let info = pdfcraft_render::inspect(Arc::new(pdf.clone()), None).unwrap();
    assert_eq!(info.title.as_deref(), Some("The Lantern Keeper"));
    assert_eq!(info.author.as_deref(), Some("A. Writer"));
    let lantern = pages_with(&pdf, "Quixotically");
    assert_eq!(lantern.len(), 1);
    assert!(lantern[0] > 0, "the page break starts a page");
    let link = info.links.iter().find_map(|l| if let LinkTarget::Page(p, _) = l.target { Some((l.page, p)) } else { None }).expect("a link");
    assert_eq!(link.0, 0);
    assert_eq!(link.1, lantern[0], "the link leads to the text at its offset");
}

/// A forward-encoded number (the last byte has bit 8 set).
fn forward(mut v: u64) -> Vec<u8> {
    let mut out = vec![(v & 0x7F) as u8 | 0x80];
    v >>= 7;
    while v > 0 {
        out.insert(0, (v & 0x7F) as u8);
        v >>= 7;
    }
    out
}

/// An index entry: its label and each tag's values.
type IndexEntry = (String, Vec<(u8, Vec<u64>)>);

/// An index: its header record (with `tags`: tag, values per group, mask) and one record of
/// `entries`.
fn index(tags: &[(u8, u8, u8)], entries: &[IndexEntry]) -> Vec<Vec<u8>> {
    let mut tagx = b"TAGX".to_vec();
    tagx.extend_from_slice(&be32(12 + 4 * (tags.len() as u32 + 1)));
    tagx.extend_from_slice(&be32(1));
    for &(t, n, m) in tags {
        tagx.extend_from_slice(&[t, n, m, 0]);
    }
    tagx.extend_from_slice(&[0, 0, 0, 1]);
    let mut head = vec![0u8; 192];
    head[..4].copy_from_slice(b"INDX");
    head[4..8].copy_from_slice(&be32(192));
    head[24..28].copy_from_slice(&be32(1));
    head.extend_from_slice(&tagx);
    let mut data = vec![0u8; 192];
    data[..4].copy_from_slice(b"INDX");
    data[4..8].copy_from_slice(&be32(192));
    let mut starts = Vec::new();
    for (label, values) in entries {
        starts.push(data.len() as u16);
        data.push(label.len() as u8);
        data.extend_from_slice(label.as_bytes());
        let mut control = 0u8;
        let mut body = Vec::new();
        for &(t, n, m) in tags {
            if let Some((_, v)) = values.iter().find(|(tag, _)| *tag == t) {
                control |= ((v.len() / usize::from(n)) as u8) << m.trailing_zeros();
                for x in v {
                    body.extend(forward(*x));
                }
            }
        }
        data.push(control);
        data.extend(body);
    }
    let idxt = data.len();
    data[20..24].copy_from_slice(&be32(idxt as u32));
    data[24..28].copy_from_slice(&be32(entries.len() as u32));
    data.extend_from_slice(b"IDXT");
    for s in starts {
        data.extend_from_slice(&s.to_be_bytes());
    }
    vec![head, data]
}

#[test]
fn a_kf8_book_is_put_together_from_skeletons_and_fragments() {
    let skel0 = r#"<html><head><link rel="stylesheet" href="kindle:flow:0001?mime=text/css"/></head><body><p><span class="em">Intro</span></p></body></html>"#;
    let frag0 = format!("{}<p>Middle <a href=\"kindle:pos:fid:0001:off:0000000000\">onward</a></p>", filler());
    let skel1 = "<html><body></body></html>";
    let frag1 = "<p>The keeper slept Quixotically.</p>";
    let start1 = skel0.len() + frag0.len();
    let raw = [skel0, frag0.as_str(), skel1, frag1].concat();
    let css = ".em { font-style: italic }";
    let text = [raw.as_str(), css].concat();
    let insert0 = skel0.find("</body>").unwrap();
    let insert1 = start1 + skel1.find("</body>").unwrap();
    let skel = index(
        &[(1, 1, 3), (6, 2, 12)],
        &[
            ("SKEL0000000000".into(), vec![(1, vec![1]), (6, vec![0, skel0.len() as u64])]),
            ("SKEL0000000001".into(), vec![(1, vec![1]), (6, vec![start1 as u64, skel1.len() as u64])]),
        ],
    );
    let frag = index(
        &[(3, 1, 1), (4, 1, 2), (6, 2, 4)],
        &[
            (format!("{insert0:010}"), vec![(3, vec![0]), (4, vec![0]), (6, vec![0, frag0.len() as u64])]),
            (format!("{insert1:010}"), vec![(3, vec![1]), (4, vec![1]), (6, vec![0, frag1.len() as u64])]),
        ],
    );
    let mut fdst = b"FDST".to_vec();
    for v in [12, 2, 0, raw.len() as u32, raw.len() as u32, text.len() as u32] {
        fdst.extend_from_slice(&be32(v));
    }
    let body = text_records(text.as_bytes());
    let n = body.len() as u32;
    let (frag_at, skel_at, fdst_at) = (1 + n, 3 + n, 5 + n);
    let mut records = vec![record0(text.len(), n as u16, 8, 0, &[(0xF8, frag_at), (0xFC, skel_at), (0xC0, fdst_at)])];
    records.extend(body);
    records.extend(frag);
    records.extend(skel);
    records.push(fdst);
    let pdf = ebook_to_pdf(&pdb(&records), &Settings::default()).unwrap();

    let first = page_text(&pdf, 0);
    assert!(first.find("Intro").is_some_and(|i| first.find("Line 0").is_some_and(|j| i < j)), "the fragment goes in its skeleton: {first}");
    let keeper = pages_with(&pdf, "Quixotically");
    assert_eq!(keeper.len(), 1);
    let info = pdfcraft_render::inspect(Arc::new(pdf.clone()), None).unwrap();
    let link = info.links.iter().find_map(|l| if let LinkTarget::Page(p, _) = l.target { Some(p) } else { None }).expect("a link");
    assert_eq!(link, keeper[0], "kindle:pos leads to the second file's text");
    let fonts: Vec<String> = info.fonts.iter().map(|f| f.name.clone()).collect();
    assert!(fonts.iter().any(|f| f.contains("Times-Italic")), "the stylesheet flow applies: {fonts:?}");
}

#[test]
fn drm_and_damage_are_refused_without_panicking() {
    let text = b"<html><body><p>Locked.</p></body></html>".to_vec();
    let locked = pdb(&[record0(text.len(), 1, 6, 2, &[]), text.clone()]);
    assert!(matches!(ebook_to_pdf(&locked, &Settings::default()), Err(EbookError::Drm)));
    let open = pdb(&[record0(text.len(), 1, 6, 0, &[]), text]);
    assert!(ebook_to_pdf(&open, &Settings::default()).is_ok());
    for cut in [70, 78, 100, 200, open.len() - 5] {
        let _ = ebook_to_pdf(&open[..cut], &Settings::default());
    }
    // Every byte of the header changed in turn still reads, or is refused.
    for i in 0..open.len().min(400) {
        let mut bent = open.clone();
        bent[i] ^= 0xFF;
        let _ = ebook_to_pdf(&bent, &Settings::default());
    }
}
