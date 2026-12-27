//! Resting the pointer on a link to another place in the document shows that place beside it;
//! moving off the link closes the preview.

use egui::Pos2;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use pdfcraft_ui_egui::PdfCraftApp;

/// Two pages; a link on the first goes to the top of the second.
const LINKED: &[u8] = b"%PDF-1.7
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
2 0 obj << /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >> endobj
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Annots [4 0 R] >> endobj
4 0 obj << /Type /Annot /Subtype /Link /Rect [40 40 160 60] /Border [0 0 0] /Dest [5 0 R /XYZ 0 380 null] >> endobj
5 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] >> endobj
trailer << /Root 1 0 R >>
%%EOF";

fn on_page(h: &Harness<'static, PdfCraftApp>, x: f32, y: f32) -> Pos2 {
    let r = h.state().views[0].page_screen_rect(0).unwrap();
    let k = r.width() / 300.0;
    r.min + egui::vec2(x * k, y * k)
}

#[test]
fn resting_on_a_link_previews_where_it_leads() {
    let mut h = Harness::builder().with_size(egui::vec2(1200.0, 900.0)).with_step_dt(1.0 / 30.0).build_eframe(|_cc| {
        let mut app = PdfCraftApp::new();
        app.set_option("language", "en").unwrap();
        app.open_bytes("linked.pdf", None, LINKED.to_vec()).unwrap();
        app.set_option("zoom", "100").unwrap();
        app
    });
    h.run_steps(6);
    // The link is 40–160 across and 40–60 up from the bottom of a 400-point page.
    let link = on_page(&h, 100.0, 350.0);
    h.hover_at(link);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while h.query_by_label("Link preview").is_none() {
        h.hover_at(link);
        h.run_steps(2);
        assert!(std::time::Instant::now() < deadline, "no preview showed");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(h.query_by_label("Page 2").is_some(), "the preview names the page it shows");
    assert_eq!(h.state().views[0].current, 0, "nothing moved");

    h.hover_at(on_page(&h, 250.0, 100.0));
    h.run_steps(3);
    assert!(h.query_by_label("Link preview").is_none(), "off the link, the preview goes");
}
