//! EPUB books open for reading: laid out into pages in memory, read-only with nothing to save,
//! and laid out again larger or smaller with View ▸ Book text size.

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use pdfcraft_ui_egui::PdfCraftApp;

use super::support::fixtures::pdf_pages;

/// A two-chapter book of our own text, made with craft-epub's writer.
pub(crate) fn book() -> Vec<u8> {
    let chapter = |title: &str, n: usize| {
        let body: String = (0..n).map(|i| format!("<p>Line {i} of {title}, about rivers and hills and the turning seasons.</p>")).collect();
        craft_epub::xhtml("en", title, "", "", &format!("<h1>{title}</h1>{body}"))
    };
    let book = craft_epub::Book {
        metadata: craft_epub::Metadata {
            identifier: "urn:uuid:3b1f9a5e-0000-4000-8000-000000000003".into(),
            title: "Rivers".into(),
            language: "en".into(),
            modified: "2026-12-27T00:00:00Z".into(),
            ..Default::default()
        },
        layout: Default::default(),
        resources: vec![
            craft_epub::Resource::new("one", "one.xhtml", "application/xhtml+xml", chapter("One", 40).into_bytes()),
            craft_epub::Resource::new("two", "two.xhtml", "application/xhtml+xml", chapter("Two", 40).into_bytes()),
        ],
        spine: vec!["one".into(), "two".into()],
        nav: craft_epub::Nav { items: vec![craft_epub::NavItem { href: "one.xhtml".into(), label: "One".into(), level: 1 }], ..Default::default() },
        ncx: false,
    };
    craft_epub::write(&book).expect("the book")
}

fn harness(setup: impl FnOnce(&mut PdfCraftApp) + 'static) -> Harness<'static, PdfCraftApp> {
    let mut h = Harness::builder().with_size(egui::vec2(1200.0, 800.0)).build_eframe(move |_cc| {
        let mut app = PdfCraftApp::new();
        app.set_option("language", "en").unwrap();
        setup(&mut app);
        app
    });
    h.run_steps(4);
    h
}

fn pages(h: &Harness<'static, PdfCraftApp>) -> usize {
    let id = h.state().views[0].id;
    h.state().session.get(id).unwrap().info.pages.len()
}

#[test]
fn an_epub_opens_for_reading_with_nothing_to_save() {
    let mut h = harness(|app| {
        app.open_bytes("rivers.epub", None, book()).unwrap();
    });
    let id = h.state().views[0].id;
    let doc = h.state().session.get(id).unwrap();
    assert!(doc.is_book() && doc.reads_only() && doc.read_only_reason.is_some());
    assert_eq!(doc.info.title.as_deref(), Some("Rivers"));
    assert!(doc.info.pages.len() >= 2, "each chapter starts a page");
    assert!(!h.state().tool_usable("edit"), "the tools that change a document are off");
    h.state_mut().execute("file.save_as");
    h.run_steps(2);
    assert!(!h.state().session.get(id).unwrap().dirty, "nothing is saved");
}

#[test]
fn book_text_size_lays_the_book_out_again_in_its_tab() {
    let mut h = harness(|app| {
        app.open_bytes("rivers.epub", None, book()).unwrap();
    });
    let before = pages(&h);
    let id = h.state().views[0].id;
    for _ in 0..4 {
        h.state_mut().execute("view.book_text_larger");
    }
    h.run_steps(3);
    assert!(pages(&h) > before, "larger text takes more pages ({} then {before})", pages(&h));
    assert_eq!(h.state().views[0].id, id, "the same tab");
    assert!(h.state().session.get(id).unwrap().is_book(), "still the book, still read-only");
    h.state_mut().execute("view.book_text_default");
    h.run_steps(3);
    assert_eq!(pages(&h), before, "back at the default size");
    // Remembered for the next start, and settable by automation.
    assert!(h.state().persist().contains("book_text_size"));
    assert!(h.state_mut().set_option("book_text_size", "40").is_err());
}

#[test]
fn books_open_as_two_page_spreads_when_asked_and_pdfs_stay_as_they_were() {
    use pdfcraft_ui_egui::canvas::PageLayout;
    let mut h = harness(|app| {
        app.open_bytes("rivers.epub", None, book()).unwrap();
        app.open_bytes("plain.pdf", None, pdf_pages(2)).unwrap();
    });
    let layouts = |h: &Harness<'static, PdfCraftApp>| h.state().views.iter().map(|v| (v.layout, v.cover)).collect::<Vec<_>>();
    let before = layouts(&h);
    h.state_mut().execute("view.book_spreads");
    h.run_steps(2);
    let after = layouts(&h);
    assert_eq!(after[0], (PageLayout::TwoUp, true), "the open book shows spreads, its cover alone");
    assert_eq!(after[1], before[1], "the PDF keeps its own layout");
    // A book opened later opens the same way; the setting is remembered and settable by automation.
    h.state_mut().open_bytes("rivers again.epub", None, book()).unwrap();
    h.run_steps(2);
    assert_eq!(layouts(&h)[2], (PageLayout::TwoUp, true));
    assert!(h.state().persist().contains("\"book_spreads\":true"));
    h.state_mut().set_option("book_spreads", "false").unwrap();
    h.run_steps(2);
    assert_eq!(layouts(&h)[0].0, PageLayout::Single, "off again: one page at a time");
}

#[test]
fn book_text_size_is_off_for_a_pdf() {
    let h = harness(|app| {
        app.open_bytes("plain.pdf", None, pdf_pages(2)).unwrap();
    });
    let spec = pdfcraft_engine::commands::command("view.book_text_larger").unwrap();
    let app = h.state();
    assert!(!pdfcraft_engine::commands::is_enabled(spec, &app.session, Some(app.views[0].id)));
}

/// A minimal Kindle (MOBI 6) book of our own text: a Palm database, record 0 with the PalmDOC and
/// MOBI headers (uncompressed text), and one text record.
fn kindle_book() -> Vec<u8> {
    let text = b"<html><body><p>The keeper lit the lamp.</p><mbp:pagebreak/><p>Morning came.</p></body></html>";
    let mut r0 = vec![0u8; 16 + 232];
    r0[0..2].copy_from_slice(&1u16.to_be_bytes());
    r0[4..8].copy_from_slice(&(text.len() as u32).to_be_bytes());
    r0[8..10].copy_from_slice(&1u16.to_be_bytes());
    r0[10..12].copy_from_slice(&4096u16.to_be_bytes());
    r0[16..20].copy_from_slice(b"MOBI");
    r0[20..24].copy_from_slice(&232u32.to_be_bytes());
    r0[28..32].copy_from_slice(&65001u32.to_be_bytes());
    r0[36..40].copy_from_slice(&6u32.to_be_bytes());
    for at in (0x6C..0xF8).step_by(4) {
        r0[at..at + 4].copy_from_slice(&u32::MAX.to_be_bytes());
    }
    r0[0xF0..0xF4].copy_from_slice(&0u32.to_be_bytes());
    let head = 78 + 2 * 8 + 2;
    let mut out = vec![0u8; head];
    out[60..68].copy_from_slice(b"BOOKMOBI");
    out[76..78].copy_from_slice(&2u16.to_be_bytes());
    out[78..82].copy_from_slice(&(head as u32).to_be_bytes());
    out[86..90].copy_from_slice(&((head + r0.len()) as u32).to_be_bytes());
    out.extend_from_slice(&r0);
    out.extend_from_slice(text);
    out
}

#[test]
fn a_mobi_book_opens_for_reading_too() {
    let h = harness(|app| {
        app.open_bytes("keeper.mobi", None, kindle_book()).unwrap();
    });
    let id = h.state().views[0].id;
    let doc = h.state().session.get(id).unwrap();
    assert!(doc.is_book() && doc.reads_only());
    assert!(doc.read_only_reason.as_deref().is_some_and(|r| r.contains("MOBI")), "{:?}", doc.read_only_reason);
    assert!(doc.info.pages.len() >= 2, "the page break starts a page");
    assert!(!h.state().tool_usable("edit"));
}

#[test]
fn highlights_are_kept_beside_the_book_found_again_after_a_new_layout_and_exported() {
    let dir = std::env::temp_dir().join(format!("mekuri-highlights-it-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("rivers.epub");
    std::fs::write(&path, book()).unwrap();
    let file = path.to_string_lossy().into_owned();
    let mut h = harness(move |app| {
        app.run_inline = true;
        app.open_bytes("rivers.epub", Some(file.clone()), std::fs::read(&file).unwrap()).unwrap();
    });
    // Select words on the first page once its text is there.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        h.state_mut().views[0].select_text(0, 4, 20);
        h.run_steps(2);
        if h.state().views[0].selected_text().is_some_and(|t| !t.trim().is_empty()) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "the page's text never came");
    }
    let quote = h.state().views[0].selected_text().unwrap();
    assert!(h.state_mut().execute("read.highlight"));
    h.run_steps(3);
    let kept = std::fs::read_to_string(dir.join("rivers.epub.highlights.json")).expect("kept beside the book");
    assert!(kept.contains(quote.split_whitespace().next().unwrap()), "{kept}");
    assert!(h.state().views[0].highlights_shown() > 0, "drawn on the page");

    // Laid out again larger: still found, by its words.
    for _ in 0..3 {
        h.state_mut().execute("view.book_text_larger");
    }
    h.state_mut().views[0].go_to_page(0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while h.state().views[0].highlights_shown() == 0 {
        h.run_steps(2);
        assert!(std::time::Instant::now() < deadline, "the highlight wasn't found in the new layout");
    }

    h.state_mut().execute("read.highlights");
    h.run_steps(3);
    h.get_by_label("Export as Markdown").click();
    h.run_steps(2);
    let md = std::fs::read_to_string(dir.join("rivers.epub.highlights.md")).expect("exported beside the book");
    assert!(md.starts_with("# Highlights") && md.contains("> "), "{md}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn highlights_are_for_documents_read_as_they_are() {
    let h = harness(|app| {
        app.open_bytes("plain.pdf", None, pdf_pages(2)).unwrap();
    });
    let app = h.state();
    for id in ["read.highlight", "read.highlights"] {
        let spec = pdfcraft_engine::commands::command(id).unwrap();
        assert!(!pdfcraft_engine::commands::is_enabled(spec, &app.session, Some(app.views[0].id)), "{id} is off for a PDF");
    }
}
