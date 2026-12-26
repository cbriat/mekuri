//! File ▸ History (⌘Y): documents opened are listed newest first, a search narrows them, × removes
//! one, a document closed is remembered at its page, and a row reopens it.

use egui::Modifiers;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use pdfcraft_ui_egui::{Dialog, PdfCraftApp};

/// Three portrait pages.
fn fixture() -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 /MediaBox [0 0 300 400] >>",
        "<< /Type /Page /Parent 2 0 R >>",
        "<< /Type /Page /Parent 2 0 R >>",
        "<< /Type /Page /Parent 2 0 R >>",
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

fn harness() -> Harness<'static, PdfCraftApp> {
    let mut h = Harness::builder().with_size(egui::vec2(1400.0, 900.0)).build_eframe(|_cc| {
        let mut app = PdfCraftApp::new();
        app.run_inline = true;
        app.set_option("language", "en").unwrap();
        app.open_bytes("budget.pdf", Some("/nowhere/budget.pdf".into()), fixture()).unwrap();
        app.open_bytes("minutes.pdf", Some("/nowhere/minutes.pdf".into()), fixture()).unwrap();
        // Never saved: nothing to reopen, so not in the history.
        app.open_bytes("scratch.pdf", None, fixture()).unwrap();
        app
    });
    h.run_steps(4);
    h
}

fn listed(h: &Harness<'static, PdfCraftApp>) -> Vec<String> {
    h.state().history.entries.iter().map(|e| e.name.clone()).collect()
}

#[test]
fn documents_opened_are_listed_newest_first_and_searched_and_removed_in_the_window() {
    let mut h = harness();
    assert_eq!(listed(&h), ["minutes.pdf", "budget.pdf"]);
    h.key_press_modifiers(Modifiers::COMMAND, egui::Key::Y);
    h.run_steps(3);
    assert_eq!(h.state().dialog, Some(Dialog::History));
    let row = |h: &Harness<'static, PdfCraftApp>, name: &str| {
        h.query_by(|n| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with(name))).is_some()
    };
    assert!(row(&h, "budget.pdf") && row(&h, "minutes.pdf"));
    // The search field has the cursor: typing narrows the list.
    h.event(egui::Event::Text("budg".into()));
    h.run_steps(3);
    assert!(row(&h, "budget.pdf") && !row(&h, "minutes.pdf"), "search narrows it");
    h.get_by_role_and_label(Role::Button, "Remove budget.pdf from History").click();
    h.run_steps(3);
    assert_eq!(listed(&h), ["minutes.pdf"]);
}

#[test]
fn a_document_closed_is_remembered_at_its_page_and_a_row_reopens_it_there() {
    let mut h = harness();
    let i = h.state().views.iter().position(|v| h.state().session.get(v.id).is_some_and(|d| d.name == "budget.pdf")).unwrap();
    h.state_mut().views[i].go_to_page(2);
    h.run_steps(2);
    h.state_mut().close_tab(i);
    h.run_steps(2);
    let budget = h.state().history.entries.iter().find(|e| e.name == "budget.pdf").cloned().unwrap();
    assert_eq!(budget.page, 3, "pages count from 1");
    assert!(h.state_mut().execute("file.history"));
    h.run_steps(3);
    h.get_by(|n| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("budget.pdf"))).click();
    h.run_steps(3);
    assert_eq!(h.state().dialog, None, "the window closes as the document opens");
    // The file isn't on disk here: reopening it is attempted and its failure reported.
    assert!(h.state().toast.is_some());
}
