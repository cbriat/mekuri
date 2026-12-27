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

/// A one-page book in `language` whose page has `head` and `body`, with `extra` resources.
fn one_page_book(language: &str, head: &str, body: &str, extra: Vec<Resource<'static>>) -> Vec<u8> {
    let mut resources =
        vec![Resource::new("one", "one.xhtml", "application/xhtml+xml", craft_epub::xhtml(language, "One", head, "", body).into_bytes())];
    resources.extend(extra);
    let book = craft_epub::Book {
        resources,
        spine: vec!["one".into()],
        metadata: Metadata {
            identifier: "urn:uuid:3b1f9a5e-0000-4000-8000-000000000003".into(),
            title: "One page".into(),
            language: language.into(),
            modified: "2026-12-27T00:00:00Z".into(),
            ..Default::default()
        },
        layout: Default::default(),
        nav: Nav { items: vec![NavItem { href: "one.xhtml".into(), label: "One".into(), level: 1 }], ..Default::default() },
        ncx: false,
    };
    craft_epub::write(&book).expect("the one-page book")
}

/// Lines of the first page's text that end in a hyphen after a letter.
fn divided_lines(pdf: &[u8]) -> usize {
    page_text(pdf, 0).lines().filter(|l| l.trim_end().strip_suffix('-').is_some_and(|w| w.ends_with(char::is_alphabetic))).count()
}

#[test]
fn english_words_are_divided_at_line_ends_and_still_found_whole() {
    let words = "<p>Extraordinarily incomprehensible characteristically unquestionably conventionalities \
                 notwithstanding, administratively interdisciplinary responsibilities multiplied.</p>";
    let english = ebook_to_pdf(&one_page_book("en", "", words, vec![]), &Settings { text_size: 20.0 }).unwrap();
    let unknown = ebook_to_pdf(&one_page_book("xx", "", words, vec![]), &Settings { text_size: 20.0 }).unwrap();
    assert!(divided_lines(&english) > 0, "{}", page_text(&english, 0));
    assert_eq!(divided_lines(&unknown), 0, "a language without patterns is not divided: {}", page_text(&unknown, 0));

    // Search finds every word whole, divided or not.
    let mut r = PageRenderer::new(Arc::new(english), Default::default());
    let text = r.render(RenderRequest { page: 0, kind: RequestKind::Text, ..Default::default() }).text.expect("a text layer");
    for word in
        ["Extraordinarily", "incomprehensible", "characteristically", "unquestionably", "conventionalities", "interdisciplinary", "responsibilities"]
    {
        assert!(!text.find(word).is_empty(), "{word} in {}", text.plain_text());
    }
}

#[test]
fn the_books_own_font_sets_the_text_its_stylesheet_names() {
    let font = include_bytes!("../../../assets/fonts/Inter-Regular.ttf").to_vec();
    let css = "@font-face { font-family: 'Book Face'; src: url(fonts/face.ttf) format('truetype') }\np { font-family: 'Book Face', serif }";
    let extra =
        vec![Resource::new("css", "style.css", "text/css", css.as_bytes().to_vec()), Resource::new("font", "fonts/face.ttf", "font/ttf", font)];
    let head = r#"<link rel="stylesheet" type="text/css" href="style.css"/>"#;
    let own = ebook_to_pdf(&one_page_book("en", head, "<p>Set in the book's own face.</p>", extra), &Settings::default()).unwrap();
    let fonts: Vec<String> = info(&own).fonts.iter().map(|f| f.name.clone()).collect();
    assert!(fonts.iter().any(|f| f.contains("BookFace")), "{fonts:?}");
    assert!(page_text(&own, 0).contains("Set in the book's own face."));

    // Without the font file, the text is in Times as before.
    let css = vec![Resource::new("css", "style.css", "text/css", b"p { font-family: 'Book Face', serif }".to_vec())];
    let plain = ebook_to_pdf(&one_page_book("en", head, "<p>Set in Times.</p>", css), &Settings::default()).unwrap();
    let fonts: Vec<String> = info(&plain).fonts.iter().map(|f| f.name.clone()).collect();
    assert!(!fonts.iter().any(|f| f.contains("BookFace")) && fonts.iter().any(|f| f.contains("Times")), "{fonts:?}");
}

#[test]
fn chinese_and_japanese_lines_break_between_letters_but_not_before_closing_marks() {
    use crate::layout::Draw;
    let sentence = "吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。";
    let html = format!("<p>{}</p>", sentence.repeat(12));
    let chapter = crate::book::chapter("one.xhtml".into(), &craft_epub::xhtml("ja", "One", "", "", &html), &|_| None, &|_| None);
    let book =
        crate::book::Book { title: String::new(), authors: vec![], chapters: vec![chapter], toc: vec![], language: Some("ja".into()), fonts: vec![] };
    let mut doc = pdfcraft_cos::Document::new_empty();
    let laid = crate::layout::lay_out(&book, crate::fonts::Faces::default(), 11.0, &mut doc).unwrap();
    // Each line's text, in order of its baseline.
    let mut lines: Vec<(i64, f64, String)> = Vec::new();
    for draw in &laid.pages[0].draws {
        if let Draw::Text { x, y, text, size, .. } = draw
            && *size > 10.0
        {
            let key = (*y * 10.0).round() as i64;
            match lines.iter_mut().find(|(k, ..)| *k == key) {
                Some((_, start, t)) if *x >= *start => t.push_str(text),
                Some((_, start, t)) => {
                    *start = *x;
                    t.insert_str(0, text);
                }
                None => lines.push((key, *x, text.clone())),
            }
        }
    }
    assert!(lines.len() > 3, "the text runs over several lines: {lines:?}");
    for (_, _, line) in &lines {
        assert!(!line.starts_with(['。', '、']), "a line starts with a closing mark: {line}");
    }
    let joined: String = lines.iter().map(|(_, _, t)| t.as_str()).collect();
    assert_eq!(joined, sentence.repeat(12), "every letter is drawn once, in order");
}

#[test]
fn chinese_japanese_and_korean_books_are_drawn_in_their_own_letters_with_craft_fonts() {
    if pdfcraft_fonts::CRAFT_FONTS.is_empty() {
        eprintln!("skipping: built without craft-fonts (set CRAFT_FONTS_DIR to run it)");
        return;
    }
    for (language, text) in [
        ("ja", "吾輩は猫である。名前はまだ無い。"),
        ("zh-Hans", "我们的书在这里，大家都来读。"),
        ("ko", "우리는 책을 읽습니다."),
        ("zh-Hant", "我們的書在這裡，大家都來讀。"),
    ] {
        let pdf = ebook_to_pdf(&one_page_book(language, "", &format!("<p>{text}</p>"), vec![]), &Settings::default()).unwrap();
        let read: String = page_text(&pdf, 0).split_whitespace().collect();
        let wanted: String = text.split_whitespace().collect();
        assert!(read.contains(&wanted), "{language}: {read}");
        assert!(!read.contains('?'), "{language}: no letter is left undrawn: {read}");
    }
}
