//! EPUB books open for reading: laid out into pages in memory, read-only with nothing to save,
//! and laid out again larger or smaller with View ▸ Book text size.

use egui_kittest::Harness;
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
fn book_text_size_is_off_for_a_pdf() {
    let h = harness(|app| {
        app.open_bytes("plain.pdf", None, pdf_pages(2)).unwrap();
    });
    let spec = pdfcraft_engine::commands::command("view.book_text_larger").unwrap();
    let app = h.state();
    assert!(!pdfcraft_engine::commands::is_enabled(spec, &app.session, Some(app.views[0].id)));
}
