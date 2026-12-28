//! Pages ▸ Delete blank pages, Find duplicate pages, Remove white margins, Resize pages and
//! Merge front and back scans, through their dialogs.

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use pdfcraft_render::{PageRenderer, RenderRequest, RequestKind};
use pdfcraft_ui_egui::PdfCraftApp;

/// A PDF of our own whose page `i` shows `pages[i]`; an empty string is a blank page.
fn text_pdf(pages: &[&str]) -> Vec<u8> {
    let mut objs = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            (0..pages.len()).map(|i| format!("{} 0 R", 4 + 2 * i)).collect::<Vec<_>>().join(" "),
            pages.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
    ];
    for (i, text) in pages.iter().enumerate() {
        let content = if text.is_empty() { String::new() } else { format!("BT /F1 14 Tf 30 150 Td ({text}) Tj ET") };
        objs.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>",
            5 + 2 * i
        ));
        objs.push(format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()));
    }
    let mut out = String::from("%PDF-1.7\n");
    for (i, o) in objs.iter().enumerate() {
        out.push_str(&format!("{} 0 obj {o} endobj\n", i + 1));
    }
    out.push_str("trailer << /Root 1 0 R >>\n%%EOF");
    out.into_bytes()
}

fn harness(pages: &[&str]) -> Harness<'static, PdfCraftApp> {
    let bytes = text_pdf(pages);
    let mut h = Harness::builder().with_size(egui::vec2(1300.0, 950.0)).build_eframe(move |_cc| {
        let mut app = PdfCraftApp::new();
        app.set_option("language", "en").expect("language");
        app
    });
    h.state_mut().open_bytes("pages.pdf", None, bytes).expect("opens");
    h.run_steps(2);
    h
}

fn page_count(h: &Harness<'static, PdfCraftApp>) -> usize {
    let app = h.state();
    app.views.first().map_or(0, |v| app.session.get(v.id).map_or(0, |d| d.info.pages.len()))
}

/// Run frames until `label` shows (the pages are looked at on a thread of their own).
fn wait_for(h: &mut Harness<'static, PdfCraftApp>, label: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        h.run_steps(2);
        if h.query_by_label(label).is_some() {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "{label} shows in time");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn blank_pages_are_found_and_one_can_be_kept() {
    let mut h = harness(&["One", "", "Two", ""]);
    h.state_mut().execute("page.delete_blank");
    wait_for(&mut h, "Delete 2 pages");
    // Keep page 4: only page 2 goes.
    h.get_by_label("Page 4").click();
    h.run_steps(2);
    h.get_by_label("Delete 1 pages").click();
    h.run_steps(3);
    assert_eq!(page_count(&h), 3);
    assert!(h.state().dialog.is_none());
}

#[test]
fn duplicate_pages_are_found_and_the_copies_deleted() {
    let mut h = harness(&["One", "Two", "One", "One"]);
    h.state_mut().execute("page.find_duplicates");
    wait_for(&mut h, "Delete 2 pages");
    h.get_by_label("Delete 2 pages").click();
    h.run_steps(3);
    assert_eq!(page_count(&h), 2);
}

#[test]
fn white_margins_are_removed_from_every_page() {
    let mut h = harness(&["One", "Two"]);
    h.state_mut().execute("page.trim_margins");
    h.run_steps(2);
    h.get_by_label("Remove margins").click();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while h.state().dialog.is_some() {
        h.run_steps(2);
        assert!(std::time::Instant::now() < deadline, "the margins are removed in time");
    }
    let app = h.state();
    let doc = app.session.get(app.views[0].id).expect("open");
    assert!(doc.info.pages.iter().all(|p| p.width < 300.0 && p.height < 200.0), "every page is smaller");
}

#[test]
fn pages_are_resized_to_the_chosen_paper() {
    let mut h = harness(&["One"]);
    h.state_mut().execute("page.resize");
    h.run_steps(2);
    h.get_by_label("Resize").click();
    h.run_steps(3);
    let app = h.state();
    let page = &app.session.get(app.views[0].id).expect("open").info.pages[0];
    // A4, turned for the landscape page.
    assert!((page.width - 841.89).abs() < 0.5 && (page.height - 595.28).abs() < 0.5, "{} × {}", page.width, page.height);
}

#[test]
fn the_backs_in_the_second_half_go_behind_their_fronts() {
    let mut h = harness(&["F1", "F2", "B2", "B1"]);
    h.state_mut().execute("page.interleave");
    h.run_steps(2);
    h.get_by_label("The backs follow the fronts in this document").click();
    h.run_steps(2);
    h.get_by_label("Merge").click();
    h.run_steps(3);
    let app = h.state();
    let doc = app.session.get(app.views[0].id).expect("open");
    let mut r = PageRenderer::new(doc.bytes.clone(), Default::default());
    let texts: Vec<String> = (0..r.page_count())
        .map(|p| {
            let out = r.render(RenderRequest { page: p, kind: RequestKind::Text, scale: 1.0, ..Default::default() });
            out.text.map(|t| t.plain_text().trim().to_string()).unwrap_or_default()
        })
        .collect();
    assert_eq!(texts, ["F1", "B1", "F2", "B2"]);
}

fn view_named(h: &Harness<'static, PdfCraftApp>, name: &str) -> usize {
    let app = h.state();
    app.views.iter().position(|v| app.session.get(v.id).is_some_and(|d| d.name == name)).expect("open")
}

#[test]
fn pages_dragged_from_one_grid_to_the_other_pane_are_copied_there() {
    let mut h = harness(&["A1", "A2"]);
    h.state_mut().open_bytes("b.pdf", None, text_pdf(&["B1"])).expect("opens");
    h.run_steps(2);
    // pages.pdf isn't the tab shown, so it moves to the second pane; b.pdf stays in the first.
    let a = view_named(&h, "pages.pdf");
    h.state_mut().split_tab(a, false);
    for v in &mut h.state_mut().views {
        v.organize = true;
    }
    h.run_steps(4);
    let (a, b) = (view_named(&h, "pages.pdf"), view_named(&h, "b.pdf"));
    let (from, to) = (h.state().views[a].viewport_rect(), h.state().views[b].viewport_rect());
    assert!(from.is_positive() && to.is_positive() && !from.intersects(to), "both grids are shown side by side: {from:?} {to:?}");
    // Grab the first page of pages.pdf and let go over b.pdf's grid, after its only page.
    let start = from.min + egui::vec2(115.0, 161.0);
    let end = to.min + egui::vec2(to.width() - 20.0, 161.0);
    let press = |pressed| egui::Event::PointerButton { pos: start, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    h.event(egui::Event::PointerMoved(start));
    h.event(press(true));
    h.run_steps(1);
    for k in 1..=10 {
        h.event(egui::Event::PointerMoved(start + (end - start) * (k as f32 / 10.0)));
        h.run_steps(1);
    }
    h.event(egui::Event::PointerButton { pos: end, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
    h.run_steps(4);
    let app = h.state();
    let count = |name: &str| app.views.get(view_named(&h, name)).and_then(|v| app.session.get(v.id)).map(|d| d.info.pages.len());
    assert_eq!(count("b.pdf"), Some(2), "a copy went in");
    assert_eq!(count("pages.pdf"), Some(2), "the document it came from keeps its pages");
}

#[test]
fn an_image_on_the_clipboard_goes_in_as_a_page() {
    let mut h = harness(&["One"]);
    h.state_mut().clipboard_override = Some(pdfcraft_ui_egui::Clip::Image { width: 40, height: 20, rgba: vec![200; 40 * 20 * 4] });
    h.state_mut().execute("page.insert_clipboard");
    h.run_steps(2);
    assert_eq!(page_count(&h), 2);
}

/// View ▸ Rulers and guides: a guide is dragged out of the top ruler onto the page, and goes
/// again when dragged back onto it.
#[test]
fn a_guide_is_dragged_out_of_the_ruler_and_back() {
    let mut h = harness(&["One"]);
    h.state_mut().execute("view.rulers");
    h.run_steps(3);
    let area = h.state().views[0].viewport_rect();
    let on_ruler = area.min + egui::vec2(area.width() / 2.0, 9.0);
    let on_page = h.state().views[0].page_screen_rect(0).expect("the page is shown").center();
    let drag = |h: &mut Harness<'static, PdfCraftApp>, from: egui::Pos2, to: egui::Pos2| {
        h.event(egui::Event::PointerMoved(from));
        h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
        h.run_steps(1);
        for k in 1..=8 {
            h.event(egui::Event::PointerMoved(from + (to - from) * (k as f32 / 8.0)));
            h.run_steps(1);
        }
        h.event(egui::Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
        h.run_steps(2);
    };
    drag(&mut h, on_ruler, on_page);
    assert_eq!(h.state().views[0].guides.len(), 1, "a guide across the page");
    assert!(!h.state().views[0].guides[0].vertical);
    drag(&mut h, egui::pos2(on_ruler.x + 40.0, on_page.y), on_ruler);
    assert!(h.state().views[0].guides.is_empty(), "dragged back onto the ruler, it goes");
}

/// View ▸ Loupe: the page under the pointer is shown larger.
#[test]
fn the_loupe_shows_the_page_under_the_pointer() {
    let mut h = harness(&["One"]);
    h.state_mut().execute("view.loupe");
    let on_page = h.state().views[0].page_screen_rect(0).expect("the page is shown").center();
    h.event(egui::Event::PointerMoved(on_page));
    h.run_steps(3);
    assert!(h.state().loupe_shown());
    h.state_mut().execute("view.loupe");
    h.run_steps(2);
    assert!(!h.state().loupe_shown());
}

/// View ▸ Read aloud: each page with text is read in turn, the view turning to it, and Stop
/// reading ends it at once.
#[test]
fn reading_aloud_goes_page_by_page_and_stops_when_asked() {
    let mut h = harness(&["One", "", "Three"]);
    // A speech program that reads its input and ends, as `say` does once it has spoken.
    h.state_mut().speech_override = Some(vec!["cat".into()]);
    h.state_mut().execute("view.read_aloud");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while h.state().reading_aloud() {
        h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(std::time::Instant::now() < deadline, "the reading ends");
    }
    assert_eq!(h.state().views[0].current, 2, "the last page with text was read last");
    // One that would go on speaking: Stop ends it.
    h.state_mut().speech_override = Some(vec!["sleep".into(), "30".into()]);
    h.state_mut().views[0].go_to_page(0);
    h.state_mut().execute("view.read_aloud");
    h.run_steps(2);
    assert!(h.state().reading_aloud());
    h.state_mut().execute("view.stop_reading");
    assert!(!h.state().reading_aloud());
}

/// Ask about this document: off until turned on; a question goes to the API (here a local
/// stand-in) with the document's text, and the answer's citation turns to the page it quotes.
#[test]
fn a_question_is_answered_with_a_button_to_the_page_it_cites() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().expect("accept");
        let mut seen = Vec::new();
        let mut buf = [0u8; 65536];
        loop {
            let n = s.read(&mut buf).expect("read");
            seen.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&seen).to_string();
            if let Some(end) = text.find("\r\n\r\n") {
                let length =
                    text.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length: ").and_then(|v| v.trim().parse::<usize>().ok()));
                if seen.len() >= end + 4 + length.unwrap_or(0) || n == 0 {
                    break;
                }
            }
        }
        let body = r#"{"choices":[{"message":{"role":"assistant","content":"It is on the second page [p. 2: \"Results\"]."},"finish_reason":"stop"}],"usage":{"prompt_tokens":30,"completion_tokens":7}}"#;
        let reply = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len());
        s.write_all(reply.as_bytes()).expect("write");
        String::from_utf8_lossy(&seen).to_string()
    });
    let mut h = harness(&["Intro", "Results"]);
    h.state_mut().ask_endpoint = Some(format!("http://127.0.0.1:{port}"));
    h.state_mut().set_ask_key("test-key");
    h.state_mut().set_ask_provider(pdfcraft_engine::ask::Provider::OpenAi, "some-model");
    h.state_mut().right = Some(pdfcraft_ui_egui::RightPanel::Ask);
    h.run_steps(2);
    assert!(h.query_by_label("Question").is_none(), "nothing can be asked before it is turned on");
    h.get_by_label("Turn on").click();
    h.run_steps(2);
    let field = h.get_by_label("Question");
    field.focus();
    field.type_text("Where are the results?");
    h.run_steps(1);
    h.get_by_label("Ask").click();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        h.run_steps(1);
        if !h.state().asking() && h.query_by_label("Page 2").is_some() {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "the answer comes");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let request = server.join().expect("server");
    assert!(request.contains("Where are the results?") && request.contains("Results"), "the question and the pages' text were sent");
    h.get_by_label("Page 2").click();
    h.run_steps(3);
    assert_eq!(h.state().views[0].current, 1, "the citation turns to page 2");
}

/// Ask's settings: Ollama is the provider until another is chosen, and List models fills the
/// model menu with the models it has.
#[test]
fn list_models_offers_the_models_ollama_has() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    std::thread::spawn(move || {
        let (mut s, _) = listener.accept().expect("accept");
        let mut buf = [0u8; 8192];
        let _ = s.read(&mut buf);
        let body = r#"{"models":[{"name":"local-model:7b"}]}"#;
        let _ = s.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len()).as_bytes());
    });
    let mut h = harness(&["Intro"]);
    h.state_mut().ask_endpoint = Some(format!("http://127.0.0.1:{port}"));
    h.state_mut().right = Some(pdfcraft_ui_egui::RightPanel::Ask);
    h.run_steps(2);
    h.get_by_label("Turn on").click();
    h.run_steps(2);
    let shows = |h: &Harness<'static, PdfCraftApp>, text: &str| {
        h.query_by(|n| n.label().as_deref() == Some(text) || n.value().as_deref() == Some(text)).is_some()
    };
    assert!(shows(&h, "Ollama (on this computer)"), "Ollama is the provider at first");
    h.get_by_label("List models").click();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !shows(&h, "local-model:7b") {
        h.run_steps(1);
        assert!(std::time::Instant::now() < deadline, "the models are listed");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
