//! A DjVu document opens as itself, for reading: its own name and file, its pages drawn and its
//! text read from the DjVu file, nothing to save and no question on closing. An indirect one, an
//! index file and a file per page, reads its pages from beside the index, and says so when they
//! aren't there.

use djvu_rs::Bitmap;
use djvu_rs::djvm::{merge, to_indirect};
use djvu_rs::djvu_encode::PageEncoder;
use djvu_rs::text::{Rect, TextLayer, TextZone, TextZoneKind};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use pdfcraft_ui_egui::{PdfCraftApp, SaveTarget};

use super::support::wait_until;

/// A 300 dpi page with a bar `n` tenths of the way down and the word "page" written over it.
fn page(n: u32) -> Vec<u8> {
    let mut bitmap = Bitmap::new(600, 800);
    for y in (n * 80)..(n * 80 + 30) {
        for x in 60..540 {
            bitmap.set(x, y, true);
        }
    }
    let zone = |kind, children| TextZone { kind, rect: Rect { x: 60, y: n * 80, width: 480, height: 30 }, text: "page".into(), children };
    let layer = TextLayer {
        text: "page".into(),
        zones: vec![zone(TextZoneKind::Page, vec![zone(TextZoneKind::Line, vec![zone(TextZoneKind::Word, vec![])])])],
    };
    PageEncoder::from_bitmap(&bitmap).with_dpi(300).with_text_layer(layer).encode().expect("encodes")
}

/// A bundled DjVu document of `count` pages.
fn book(count: u32) -> Vec<u8> {
    let pages: Vec<Vec<u8>> = (0..count).map(|n| page(n + 1)).collect();
    merge(&pages.iter().map(Vec::as_slice).collect::<Vec<_>>()).expect("bundles")
}

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pdfcraft-djvu-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn harness() -> Harness<'static, PdfCraftApp> {
    Harness::builder().with_size(egui::vec2(1200.0, 800.0)).build_eframe(|_cc| {
        let mut app = PdfCraftApp::new();
        app.set_option("language", "en").unwrap();
        app
    })
}

fn notice(h: &Harness<'static, PdfCraftApp>) -> String {
    h.state().toast.as_ref().map(|(m, _)| m.clone()).unwrap_or_default()
}

#[test]
fn a_djvu_book_opens_as_itself_for_reading_with_its_pages_and_text() {
    let dir = folder("book");
    let path = dir.join("book.djvu");
    std::fs::write(&path, book(3)).unwrap();
    let mut h = harness();
    h.state_mut().open_path(&path.to_string_lossy());
    wait_until(&mut h, "the DjVu book to open", |app| !app.views.is_empty());
    {
        let app = h.state();
        let doc = app.session.get(app.views[0].id).expect("open");
        assert_eq!((doc.name.as_str(), doc.info.pages.len()), ("book.djvu", 3), "the book itself, not a PDF made of it");
        assert_eq!(doc.path.as_deref(), Some(&*path.to_string_lossy()));
        assert!(!doc.dirty && doc.read_only_reason.is_some() && doc.is_djvu(), "for reading: nothing to save");
    }
    wait_until(&mut h, "the first page to be drawn and its text read", |app| {
        app.views[0].drawn_page_size(0).is_some() && app.views[0].has_page_text(0)
    });

    // Save As would write the DjVu file under a PDF's name: it says why it doesn't.
    assert!(!h.state_mut().save_active(SaveTarget::As));
    h.run_steps(2);
    assert!(notice(&h).contains("DjVu"), "{}", notice(&h));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing written beside it");

    // Nothing was changed, so closing asks nothing.
    h.state_mut().request_close_tab(0);
    h.run_steps(3);
    assert!(h.state().views.is_empty() && h.state().close_request.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A DjVu document prints as pictures of its pages (it has no vectors to send), each its scan.
#[test]
fn a_djvu_book_prints_its_pages() {
    let mut h = harness();
    h.state_mut().open_bytes("book.djvu", None, book(2)).unwrap();
    h.run_steps(2);
    let id = h.state().views[0].id;
    let settings = pdfcraft_engine::print::Settings { pages: vec![1], ..Default::default() };
    let printed = h.state().session.print_pdf(id, &settings).expect("prints");
    let printed = std::sync::Arc::new(printed);
    let info = pdfcraft_render::inspect(printed.clone(), None).expect("a PDF to print");
    assert_eq!(info.pages.len(), 1, "the page asked for");
    // Page 2's bar is a fifth of the way down the scan, wherever the sheet puts it: its picture
    // has dark pixels and paper around them.
    let mut r = pdfcraft_render::PageRenderer::new(printed, Default::default());
    let out = r.render(pdfcraft_render::RenderRequest { scale: 0.5, ..Default::default() });
    let dark = out.rgba.chunks_exact(4).filter(|p| p[0] < 80).count();
    let light = out.rgba.chunks_exact(4).filter(|p| p[0] > 200).count();
    assert!(dark > 0 && light > dark, "the scan on paper: {dark} dark, {light} light");
}

/// `count` pages; on the first, a link to the last over the box 100 pixels in and 600 up from
/// its bottom: 24 to 72 points across and 24 to 48 down from its top as shown.
fn linked_book(count: u32) -> Vec<u8> {
    use djvu_rs::annotation::{Annotation, MapArea, Rect, Shape};
    let mut doc = djvu_rs::djvu_mut::DjVuDocumentMut::from_bytes(&book(count)).expect("opens");
    let link = MapArea {
        url: format!("#{count}"),
        target: None,
        description: String::new(),
        shape: Shape::Rect(Rect { x: 100, y: 600, width: 200, height: 100 }),
        border: None,
        highlight: None,
        extra: Vec::new(),
    };
    doc.page_mut(0).expect("page 1").set_annotations(&Annotation::default(), &[link]);
    doc.into_bytes()
}

#[test]
fn a_link_on_a_djvu_page_is_followed_with_a_click() {
    let mut h = harness();
    h.state_mut().open_bytes("linked.djvu", None, linked_book(3)).unwrap();
    wait_until(&mut h, "the first page to be drawn", |app| app.views.first().is_some_and(|v| v.drawn_page_size(0).is_some()));
    let page = h.state().views[0].visible_page_rects().into_iter().find(|(p, _)| *p == 0).expect("page 1 on screen").1;
    let k = page.width() / 144.0;
    let at = page.min + egui::vec2(40.0 * k, 36.0 * k);
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(2);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        h.run_steps(1);
    }
    wait_until(&mut h, "the page the link goes to", |app| app.views[0].current == 2);
}

#[test]
fn an_indirect_djvu_reads_its_pages_from_beside_its_index_and_says_when_they_are_missing() {
    let split = to_indirect(&book(2)).expect("splits");
    let dir = folder("indirect");
    let index = dir.join("index.djvu");
    std::fs::write(&index, &split.index).unwrap();
    for (name, bytes) in &split.components {
        std::fs::write(dir.join(name), bytes).unwrap();
    }
    let mut h = harness();
    h.state_mut().open_path(&index.to_string_lossy());
    wait_until(&mut h, "the indirect DjVu to open", |app| !app.views.is_empty());
    let pages = h.state().session.get(h.state().views[0].id).map(|d| d.info.pages.len());
    assert_eq!(pages, Some(2), "both pages, read from beside the index");
    wait_until(&mut h, "its first page to be drawn", |app| app.views[0].drawn_page_size(0).is_some());

    // The index on its own, without its pages.
    let alone = folder("alone");
    let lonely = alone.join("index.djvu");
    std::fs::write(&lonely, &split.index).unwrap();
    let mut h = harness();
    h.state_mut().open_path(&lonely.to_string_lossy());
    wait_until(&mut h, "a notice", |app| app.toast.is_some());
    assert!(h.state().views.is_empty() && notice(&h).contains("keep the DjVu files of the document together"), "{}", notice(&h));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&alone);
}

/// With a DjVu document in front, the tools that would change it are off: the All tools entries
/// (but those that make new documents from files), the Edit and E-Sign tabs, and the tool in hand.
/// A PDF in front has them all again.
#[test]
fn the_editing_tools_are_off_for_a_djvu_document_and_back_for_a_pdf() {
    let mut h = harness();
    h.state_mut().open_bytes("report.pdf", None, super::support::fixtures::pdf_pages(1)).unwrap();
    h.state_mut().open_bytes("book.djvu", None, book(1)).unwrap();
    h.state_mut().active = Some(1);
    h.run_steps(4);
    let enabled = |h: &Harness<'static, PdfCraftApp>, label: &str| !h.get_by_label(label).accesskit_node().is_disabled();
    // The mode tabs, buttons, told from the Edit menu's item.
    let tab = |h: &Harness<'static, PdfCraftApp>, label: &str| {
        !h.get_by(|n| n.label().as_deref() == Some(label) && n.role() == egui::accesskit::Role::Button).accesskit_node().is_disabled()
    };
    assert!(!enabled(&h, "Edit a PDF") && !tab(&h, "Edit") && !tab(&h, "E-Sign"));
    assert!(enabled(&h, "Combine files"), "a tool that makes a new document from files stays");
    h.get_by_label("Edit a PDF").click();
    h.run_steps(2);
    assert_ne!(h.state().left, pdfcraft_ui_egui::LeftPanel::Tool("edit"), "an entry that is off opens nothing");
    // A tool in hand from before (or from another tab) is put down.
    h.state_mut().quick_tool = pdfcraft_ui_egui::QuickTool::Crop;
    h.run_steps(2);
    assert_eq!(h.state().quick_tool, pdfcraft_ui_egui::QuickTool::Select);

    h.state_mut().active = Some(0);
    h.run_steps(3);
    assert!(enabled(&h, "Edit a PDF") && tab(&h, "Edit") && tab(&h, "E-Sign"), "a PDF in front has them back");
}
