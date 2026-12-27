//! Books made here with craft-epub's writer (our own text), laid out and read back as PDFs.

use std::sync::Arc;

use craft_epub::{Book, Metadata, Nav, NavItem, Resource};
use pdfcraft_render::{DocInfo, LinkTarget, PageRenderer, RenderRequest, RequestKind};

use crate::{EbookError, Settings, ebook_to_pdf, is_epub};

/// A paragraph of plain text, long enough to fill a few lines.
fn filler(n: usize) -> String {
    (0..n).map(|i| format!("<p>Paragraph {i} tells of rivers, hills and the slow turning of the seasons over the old town.</p>")).collect()
}

/// A two-chapter book: chapter one links to a note in chapter two and uses a class from a linked
/// stylesheet; chapter two's note is an `<aside id>`.
fn sample() -> Vec<u8> {
    let one = craft_epub::xhtml(
        "en",
        "One",
        r#"<link rel="stylesheet" type="text/css" href="style.css"/>"#,
        "",
        &format!(
            r#"<h1 id="c1">The first chapter</h1><p>A <span class="em">marked</span> word and a note<a href="two.xhtml#note1"><sup>1</sup></a>.</p>{}"#,
            filler(40)
        ),
    );
    let two = craft_epub::xhtml(
        "en",
        "Two",
        "",
        "",
        &format!(r#"<h1 id="c2">The second chapter</h1>{}<aside id="note1"><p>1. The note itself, Zephyrine.</p></aside>"#, filler(30)),
    );
    let book = Book {
        metadata: Metadata {
            identifier: "urn:uuid:3b1f9a5e-0000-4000-8000-000000000001".into(),
            title: "A Sample".into(),
            language: "en".into(),
            creators: vec!["An Author".into()],
            modified: "2026-12-27T00:00:00Z".into(),
            ..Default::default()
        },
        layout: Default::default(),
        resources: vec![
            Resource::new("one", "one.xhtml", "application/xhtml+xml", one.into_bytes()),
            Resource::new("two", "two.xhtml", "application/xhtml+xml", two.into_bytes()),
            Resource::new("css", "style.css", "text/css", b".em { font-style: italic }".to_vec()),
        ],
        spine: vec!["one".into(), "two".into()],
        nav: Nav {
            items: vec![
                NavItem { href: "one.xhtml#c1".into(), label: "The first chapter".into(), level: 1 },
                NavItem { href: "two.xhtml#c2".into(), label: "The second chapter".into(), level: 1 },
            ],
            ..Default::default()
        },
        ncx: false,
    };
    craft_epub::write(&book).expect("the sample book")
}

fn info(pdf: &[u8]) -> DocInfo {
    pdfcraft_render::inspect(Arc::new(pdf.to_vec()), None).expect("the laid-out book reads as a PDF")
}

fn page_text(pdf: &[u8], page: usize) -> String {
    let mut r = PageRenderer::new(Arc::new(pdf.to_vec()), Default::default());
    let text = r.render(RenderRequest { page, kind: RequestKind::Text, ..Default::default() }).text.expect("a text layer");
    text.plain_text()
}

#[test]
fn chapters_start_pages_and_the_note_link_lands_on_the_note() {
    let epub = sample();
    assert!(is_epub(&epub));
    let pdf = ebook_to_pdf(&epub, &Settings::default()).unwrap();
    let info = info(&pdf);
    assert_eq!(info.title.as_deref(), Some("A Sample"));
    assert_eq!(info.author.as_deref(), Some("An Author"));
    assert!(info.pages.len() >= 2);

    // The outline is the table of contents; the second chapter starts a page of its own.
    let titles: Vec<&str> = info.outline.iter().map(|o| o.title.as_str()).collect();
    assert_eq!(titles, ["The first chapter", "The second chapter"]);
    let (first, second) = (info.outline[0].page.unwrap(), info.outline[1].page.unwrap());
    assert!(second > first);
    assert!(page_text(&pdf, second).contains("The second chapter"));

    // The note's link goes to the page that holds the note.
    let note = info.links.iter().find_map(|l| if let LinkTarget::Page(p, _) = &l.target { Some((l.page, *p)) } else { None }).expect("the note link");
    assert_eq!(note.0, first, "the link is in the first chapter");
    assert!(page_text(&pdf, note.1).contains("Zephyrine"), "it lands on the note");
}

#[test]
fn a_larger_text_size_takes_more_pages() {
    let epub = sample();
    let small = info(&ebook_to_pdf(&epub, &Settings { text_size: 9.0 }).unwrap()).pages.len();
    let large = info(&ebook_to_pdf(&epub, &Settings { text_size: 16.0 }).unwrap()).pages.len();
    assert!(large > small, "{large} pages at 16 pt, {small} at 9 pt");
}

#[test]
fn the_linked_stylesheet_and_letters_beyond_winansi_are_drawn() {
    let epub = sample();
    let pdf = ebook_to_pdf(&epub, &Settings::default()).unwrap();
    let fonts: Vec<String> = info(&pdf).fonts.iter().map(|f| f.name.clone()).collect();
    assert!(fonts.iter().any(|f| f.contains("Times-Italic")), "the class from style.css sets italics: {fonts:?}");

    let greek = craft_epub::Book {
        resources: vec![Resource::new(
            "one",
            "one.xhtml",
            "application/xhtml+xml",
            craft_epub::xhtml("el", "Α", "", "", "<p>Καλημέρα κόσμε</p>").into_bytes(),
        )],
        spine: vec!["one".into()],
        metadata: Metadata {
            identifier: "urn:uuid:3b1f9a5e-0000-4000-8000-000000000002".into(),
            title: "Greek".into(),
            language: "el".into(),
            modified: "2026-12-27T00:00:00Z".into(),
            ..Default::default()
        },
        layout: Default::default(),
        nav: Nav { items: vec![NavItem { href: "one.xhtml".into(), label: "Α".into(), level: 1 }], ..Default::default() },
        ncx: false,
    };
    let pdf = ebook_to_pdf(&craft_epub::write(&greek).unwrap(), &Settings::default()).unwrap();
    assert!(page_text(&pdf, 0).contains("Καλημέρα"), "Greek is set in the embedded face and reads back");
}

#[test]
fn what_is_not_a_book_is_refused_without_panicking() {
    assert!(matches!(ebook_to_pdf(b"%PDF-1.7 not a book", &Settings::default()), Err(EbookError::NotEbook(_))));
    let epub = sample();
    for cut in [0, 10, 100, epub.len() / 2, epub.len() - 1] {
        let _ = ebook_to_pdf(&epub[..cut], &Settings::default());
    }
    // Any text size is taken, within the sizes a book is set at.
    for size in [f64::NAN, -3.0, 0.0, 1e9] {
        assert!(ebook_to_pdf(&epub, &Settings { text_size: size }).is_ok());
    }
}
