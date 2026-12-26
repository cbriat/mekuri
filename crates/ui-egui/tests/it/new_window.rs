//! A tab dragged out of the window (or moved by its menu's Move to New Window) opens in a new
//! window and closes here, but only once its file holds everything: a tab with changes not saved,
//! or with no file, stays. Document Properties' Location shows the file's folder and reveals the
//! file when clicked.

use std::sync::{Arc, Mutex};

use egui::Modifiers;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use pdfcraft_ui_egui::{DetachedTab, PdfCraftApp, TabDestination};

/// Two portrait pages.
fn fixture() -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 300 400] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R >>".to_string(),
        "<< /Type /Page /Parent 2 0 R >>".to_string(),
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

/// What the new-window hook was asked to open: (path, page).
type Opened = Arc<Mutex<Vec<(String, usize)>>>;

/// `saved.pdf` with a file, `untitled.pdf` without one, and a hook that records what it opens.
fn harness() -> (Harness<'static, PdfCraftApp>, Opened) {
    let opened: Opened = Arc::default();
    let record = opened.clone();
    let h = Harness::builder().with_size(egui::vec2(1400.0, 900.0)).build_eframe(move |_cc| {
        let mut app = PdfCraftApp::new();
        app.run_inline = true;
        app.set_option("language", "en").unwrap();
        app.open_bytes("saved.pdf", Some("/nowhere/reports/saved.pdf".into()), fixture()).unwrap();
        app.open_bytes("untitled.pdf", None, fixture()).unwrap();
        app.new_window = Some(Box::new(move |tab: &DetachedTab| {
            record.lock().unwrap().push((tab.path.clone(), tab.page));
            Ok(TabDestination::NewWindow)
        }));
        app
    });
    let mut h = h;
    h.run_steps(4);
    (h, opened)
}

fn names(h: &Harness<'static, PdfCraftApp>) -> Vec<String> {
    let s = h.state();
    s.views.iter().filter_map(|v| s.session.get(v.id).map(|d| d.name.clone())).collect()
}

fn index(h: &Harness<'static, PdfCraftApp>, name: &str) -> usize {
    names(h).iter().position(|n| n == name).unwrap_or_else(|| panic!("{name} not in {:?}", names(h)))
}

fn drag_tab(h: &mut Harness<'static, PdfCraftApp>, name: &str, to: egui::Pos2) {
    // An edited tab's name says so after the file name ("saved.pdf (edited)").
    let from = h.get_by(|n| n.role() == Role::Tab && n.label().is_some_and(|l| l.starts_with(name))).rect().center();
    h.event(egui::Event::PointerMoved(from));
    h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.run_steps(1);
    for k in 1..=8 {
        h.event(egui::Event::PointerMoved(from.lerp(to, k as f32 / 8.0)));
        h.run_steps(1);
    }
    h.event(egui::Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(3);
}

/// Above the window's top edge: outside it.
const OUTSIDE: egui::Pos2 = egui::pos2(700.0, -60.0);

#[test]
fn a_saved_tab_dragged_out_of_the_window_opens_in_a_new_window_at_its_page() {
    let (mut h, opened) = harness();
    let i = index(&h, "saved.pdf");
    h.state_mut().views[i].go_to_page(1);
    h.run_steps(2);
    drag_tab(&mut h, "saved.pdf", OUTSIDE);
    assert_eq!(*opened.lock().unwrap(), [("/nowhere/reports/saved.pdf".to_string(), 2)]);
    assert!(!names(&h).contains(&"saved.pdf".to_string()), "the tab left this window: {:?}", names(&h));
    assert!(names(&h).contains(&"untitled.pdf".to_string()));
}

#[test]
fn a_tab_let_go_inside_the_window_stays_in_it() {
    let (mut h, opened) = harness();
    // Over the left half of the page area, where a tab moves along the strip.
    drag_tab(&mut h, "saved.pdf", egui::pos2(300.0, 450.0));
    assert!(opened.lock().unwrap().is_empty());
    assert!(names(&h).contains(&"saved.pdf".to_string()));
}

#[test]
fn tabs_whose_file_lacks_their_content_stay_and_say_why() {
    let (mut h, opened) = harness();
    // No file at all.
    drag_tab(&mut h, "untitled.pdf", OUTSIDE);
    assert!(names(&h).contains(&"untitled.pdf".to_string()));
    assert!(h.state().toast.is_some(), "the user is told why the tab stayed");
    // A change not saved yet.
    h.state_mut().toast = None;
    let i = index(&h, "saved.pdf");
    h.state_mut().active = Some(i);
    h.run_steps(2);
    assert!(h.state_mut().execute("page.rotate"));
    h.run_steps(2);
    drag_tab(&mut h, "saved.pdf", OUTSIDE);
    assert!(names(&h).contains(&"saved.pdf".to_string()), "its unsaved change isn't lost");
    assert!(h.state().toast.is_some());
    assert!(opened.lock().unwrap().is_empty());
}

#[test]
fn the_tab_menu_moves_a_tab_to_a_new_window_by_keyboard_or_mouse() {
    let (mut h, opened) = harness();
    h.get_by_role_and_label(Role::Tab, "saved.pdf").click_secondary();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Move to New Window").click();
    h.run_steps(3);
    assert_eq!(opened.lock().unwrap().len(), 1);
    assert!(!names(&h).contains(&"saved.pdf".to_string()));
}

#[test]
fn properties_location_reveals_the_file() {
    let (mut h, _) = harness();
    let i = index(&h, "saved.pdf");
    h.state_mut().active = Some(i);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, egui::Key::D);
    h.run_steps(3);
    let folder = std::path::Path::new("/nowhere/reports").display().to_string();
    h.get_by_role_and_label(Role::Link, &folder).click();
    h.run_steps(3);
    // Revealed (inline in tests): the file isn't there, which is reported rather than ignored.
    let toast = h.state().toast.as_ref().map(|(m, _)| m.clone()).unwrap_or_default();
    assert!(toast.contains("no longer exists"), "{toast:?}");
}
