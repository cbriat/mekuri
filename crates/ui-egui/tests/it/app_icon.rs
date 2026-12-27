//! Preferences ▸ App icon: six designs, brush by default; the choice is shown at once through the
//! desktop app's hook (the Finder icon too), remembered, and shown again at the next start.

use std::cell::RefCell;
use std::rc::Rc;

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use pdfcraft_ui_egui::PdfCraftApp;
use pdfcraft_ui_egui::app_icon::AppIcon;

type Shown = Rc<RefCell<Vec<(AppIcon, bool)>>>;

fn harness(saved: Option<String>) -> (Harness<'static, PdfCraftApp>, Shown) {
    let shown: Shown = Rc::default();
    let record = Rc::clone(&shown);
    let h = Harness::builder().with_size(egui::vec2(1400.0, 900.0)).build_eframe(move |_cc| {
        let mut app = PdfCraftApp::new();
        if let Some(json) = &saved {
            app.restore(json);
        }
        app.set_option("language", "en").unwrap();
        let record = Rc::clone(&record);
        app.app_icon_hook = Some(Box::new(move |icon, in_finder| record.borrow_mut().push((icon, in_finder))));
        app
    });
    (h, shown)
}

#[test]
fn preferences_offer_every_design_and_a_click_shows_it_in_finder_too() {
    let (mut h, shown) = harness(None);
    h.run_steps(4);
    assert_eq!(h.state().app_icon, AppIcon::Brush, "brush by default");
    assert!(shown.borrow().is_empty(), "the default icon is the bundle's: nothing to show at start");
    h.state_mut().execute("app.preferences");
    h.run_steps(4);
    for icon in AppIcon::ALL {
        let offered = h.query_all_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(icon.label())).count();
        assert_eq!(offered, 1, "{} is offered once", icon.label());
    }
    h.get_by_role_and_label(Role::Button, "Day calendar").scroll_to_me();
    h.run_steps(3);
    h.get_by_role_and_label(Role::Button, "Day calendar").click();
    h.run_steps(2);
    assert_eq!(h.state().app_icon, AppIcon::Calendar);
    assert_eq!(shown.borrow().last(), Some(&(AppIcon::Calendar, true)), "shown at once, in Finder too");
}

#[test]
fn the_choice_is_remembered_and_shown_in_the_dock_at_the_next_start() {
    let (mut h, _) = harness(None);
    h.state_mut().set_option("app_icon", "stand").unwrap();
    assert!(h.state_mut().set_option("app_icon", "lion").is_err());
    let saved = h.state().persist();

    let (mut again, shown) = harness(Some(saved));
    again.run_steps(4);
    assert_eq!(again.state().app_icon, AppIcon::Stand);
    assert_eq!(shown.borrow().as_slice(), &[(AppIcon::Stand, false)], "shown once at start, in the Dock only");
}
