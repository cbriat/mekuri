//! View ▸ Presenter screen: the slides in a window of their own, and in the app's window the
//! console that turns them, with the next slide, the speaker notes (kept beside the PDF) and the
//! timers. Pages with notes on one half show the audience only their slide half.

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use pdfcraft_ui_egui::presenter::{Cover, NotesHalf};
use pdfcraft_ui_egui::{PdfCraftApp, QuickTool};

use super::support::fixtures::pdf_pages;

/// A folder of its own for `name`'s talk.
fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pdfcraft-presenter-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `bytes` opened as `talk.pdf` in `dir`, with the Hand tool picked.
fn harness(dir: &std::path::Path, bytes: Vec<u8>) -> Harness<'static, PdfCraftApp> {
    let path = dir.join("talk.pdf").to_string_lossy().into_owned();
    let mut h = Harness::builder().with_size(egui::vec2(1400.0, 900.0)).build_eframe(move |_cc| {
        let mut app = PdfCraftApp::new();
        app.run_inline = true;
        app.set_option("language", "en").unwrap();
        app.open_bytes("talk.pdf", Some(path.clone()), bytes.clone()).unwrap();
        app
    });
    h.run_steps(4);
    h.state_mut().quick_tool = QuickTool::Hand;
    h
}

fn current(h: &Harness<'static, PdfCraftApp>) -> usize {
    h.state().views[0].current
}

fn present(h: &mut Harness<'static, PdfCraftApp>) {
    h.state_mut().execute("view.presenter");
    h.run_steps(6);
    assert!(h.state().presenter.is_some(), "the presenter screen is on");
}

#[test]
fn the_console_turns_the_slides_shown_in_their_own_window_and_esc_gives_the_view_back() {
    let dir = folder("turns");
    let mut h = harness(&dir, pdf_pages(3));
    present(&mut h);
    assert!(h.state().views[0].presenting(), "the slides show one page at a time");
    assert!(h.query_by_label_contains("talk.pdf — Slides").is_some(), "in a window of their own");
    assert!(h.query_by_label("Current slide, 1").is_some() && h.query_by_label("Next slide, 2").is_some());

    h.key_press(egui::Key::ArrowRight);
    h.run_steps(3);
    assert_eq!(current(&h), 1, "→ goes forward");
    h.get_by(|n| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("Next "))).click();
    h.run_steps(3);
    assert_eq!(current(&h), 2, "so does the console's Next");
    assert!(h.query_by_label("End of the slides").is_some(), "after the last slide, nothing comes next");
    h.key_press(egui::Key::Home);
    h.run_steps(3);
    assert_eq!(current(&h), 0);

    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.state().presenter.is_none(), "Esc ends it");
    assert!(!h.state().views[0].presenting(), "the document's display comes back");
    assert_eq!(h.state().quick_tool, QuickTool::Hand, "with the tool from before");
    assert!(h.query_by_label_contains("talk.pdf — Slides").is_none(), "and the slides window closes");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn black_and_white_cover_the_slide_and_the_first_esc_takes_the_cover_away() {
    let dir = folder("cover");
    let mut h = harness(&dir, pdf_pages(2));
    present(&mut h);
    h.key_press(egui::Key::B);
    h.run_steps(2);
    assert_eq!(h.state().presenter.as_ref().unwrap().cover, Cover::Black);
    assert!(h.query_by_label_contains("black screen (B").is_some(), "the console says what the audience sees");
    h.key_press(egui::Key::ArrowRight);
    h.run_steps(3);
    assert_eq!(current(&h), 1, "slides still turn while covered");
    h.key_press(egui::Key::W);
    h.run_steps(2);
    assert_eq!(h.state().presenter.as_ref().unwrap().cover, Cover::White);
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    let p = h.state().presenter.as_ref().expect("still presenting");
    assert_eq!(p.cover, Cover::None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_talk_timer_runs_until_paused() {
    let dir = folder("timer");
    let mut h = harness(&dir, pdf_pages(2));
    present(&mut h);
    let start = h.state().presenter.as_ref().unwrap().elapsed();
    h.run_steps(8);
    let running = h.state().presenter.as_ref().unwrap().elapsed();
    assert!(running > start, "it runs: {start} → {running}");
    h.get_by_label("Pause").click();
    h.run_steps(2);
    let paused = h.state().presenter.as_ref().unwrap().elapsed();
    h.run_steps(8);
    assert_eq!(h.state().presenter.as_ref().unwrap().elapsed(), paused, "paused, it stays");
    h.get_by_label("Resume").click();
    h.run_steps(8);
    assert!(h.state().presenter.as_ref().unwrap().elapsed() > paused, "and goes on from there");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn notes_typed_in_the_console_are_kept_beside_the_pdf_and_shown_again() {
    let dir = folder("notes");
    let mut h = harness(&dir, pdf_pages(2));
    present(&mut h);
    h.get_by(|n| n.role() == Role::MultilineTextInput).click();
    h.run_steps(2);
    h.event(egui::Event::Text("Thank the organisers.".into()));
    h.run_steps(2);
    // Esc leaves the notes first, then ends the presentation.
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert!(h.state().presenter.is_none());
    let file = dir.join("talk.notes.md");
    let text = std::fs::read_to_string(&file).expect("the notes file is written beside the PDF");
    assert!(text.contains("## Page 1") && text.contains("Thank the organisers."), "{text}");

    present(&mut h);
    assert!(h.query_by_label_contains("Thank the organisers.").is_some() || notes_field_has(&h, "Thank the organisers."), "shown again next time");
    let _ = std::fs::remove_dir_all(&dir);
}

fn notes_field_has(h: &Harness<'static, PdfCraftApp>, text: &str) -> bool {
    h.query_all_by_role(Role::MultilineTextInput).any(|n| n.value().is_some_and(|v| v.contains(text)))
}

/// A page twice as wide as a slide, its notes on the right half (LaTeX Beamer's notes on a second
/// screen), is laid out twice the screen's width so only the slide half is in the window.
#[test]
fn a_page_with_notes_on_its_right_half_shows_the_audience_only_the_slide() {
    let dir = folder("halves");
    // 600 × 200: two 300 × 200 slides side by side.
    let wide = String::from_utf8_lossy(&pdf_pages(2)).replace("/MediaBox [0 0 300 200]", "/MediaBox [0 0 600 200]").into_bytes();
    let mut h = harness(&dir, wide);
    present(&mut h);
    assert!(h.query_by_label("Notes on the page").is_some(), "the console shows the notes half");
    let halves = h.state().views[0].viewport_rect().width();
    h.state_mut().presenter_settings.notes_half = NotesHalf::Neither;
    h.run_steps(4);
    let whole = h.state().views[0].viewport_rect().width();
    assert!(halves > 1.5 * whole, "with a notes half the page is laid out wider than the window: {halves} vs {whole}");
    assert!(h.query_by_label("Notes on the page").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// One notch of the mouse wheel at `at`, scrolling towards the end (`down`) or back.
fn wheel(h: &mut Harness<'static, PdfCraftApp>, at: egui::Pos2, down: bool) {
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(1);
    let delta = egui::vec2(0.0, if down { -3.0 } else { 3.0 });
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta,
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    });
    h.run_steps(3);
}

#[test]
fn the_wheel_turns_the_slides_over_the_console_and_the_slides_window_but_scrolls_the_notes() {
    let dir = folder("wheel");
    let mut h = harness(&dir, pdf_pages(4));
    present(&mut h);
    let on_current = h.get_by_label("Current slide, 1").rect().center();
    wheel(&mut h, on_current, true);
    assert_eq!(current(&h), 1, "down over the current slide: the next one");
    // Notches close together turn a page each, as a wheel's clicks do; wait out the last.
    h.run_steps(8);
    let notes = h.get_by(|n| n.role() == Role::MultilineTextInput).rect().center();
    wheel(&mut h, notes, true);
    h.run_steps(8);
    assert_eq!(current(&h), 1, "the notes keep the wheel");
    let slides = h.get_by_label_contains("talk.pdf — Slides").rect();
    wheel(&mut h, slides.center() + egui::vec2(0.0, 40.0), true);
    assert_eq!(current(&h), 2, "the slides window turns them too");
    h.run_steps(8);
    wheel(&mut h, on_current, false);
    assert_eq!(current(&h), 1, "up goes back");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The slides on the display the console's window was put on, and the console on the other: Swap
/// displays changes them over.
#[test]
fn swap_displays_puts_the_slides_where_the_console_was_and_the_console_where_the_slides_were() {
    let dir = folder("swap");
    let mut h = harness(&dir, pdf_pages(2));
    let laptop = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1512.0, 982.0));
    let projector = egui::Rect::from_min_size(egui::pos2(1512.0, 0.0), egui::vec2(1920.0, 1080.0));
    h.state_mut().displays = Some(Box::new(move || vec![laptop, projector]));
    present(&mut h);
    // The test window is at the origin, on the first display: the slides go to the other.
    assert_eq!(h.state().presenter.as_ref().unwrap().display, Some(1));
    h.get_by_label("Swap displays").click();
    h.run_steps(3);
    let p = h.state().presenter.as_ref().unwrap();
    assert_eq!(p.display, Some(0), "the slides on the console's display");
    assert_eq!(p.console_display, Some(1), "the console moved to the one the slides were on");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_update_offer_waits_for_the_end_of_the_talk() {
    let dir = folder("update");
    let path = dir.join("talk.pdf").to_string_lossy().into_owned();
    let bytes = pdf_pages(2);
    let mut h = Harness::builder().with_size(egui::vec2(1400.0, 900.0)).build_eframe(move |_cc| {
        let mut app = PdfCraftApp::new();
        app.run_inline = true;
        app.set_option("language", "en").unwrap();
        app.open_bytes("talk.pdf", Some(path.clone()), bytes.clone()).unwrap();
        let release = craft_update::Release {
            tag: "v99.0.0".into(),
            version: craft_update::parse_version("v99.0.0"),
            html_url: "https://github.com/storytold/pdfcraft/releases/tag/v99.0.0".into(),
            ..Default::default()
        };
        app.set_update_source(std::sync::Arc::new(move || Ok(Some(release.clone()))));
        app.set_startup_update_check(true);
        app
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while h.query_by_label_contains("is available").is_none() {
        h.run_steps(2);
        assert!(std::time::Instant::now() < deadline, "timed out waiting for the update offer");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    present(&mut h);
    assert!(h.query_by_label_contains("is available").is_none(), "no offer over the console");
    h.key_press(egui::Key::ArrowRight);
    h.run_steps(3);
    assert_eq!(current(&h), 1, "the console's keys still turn the slides");

    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.state().presenter.is_none());
    assert!(h.query_by_label_contains("is available").is_some(), "the offer comes back after the talk");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Presses and drags the primary button from `from` to `to`.
fn drag(h: &mut Harness<'static, PdfCraftApp>, from: egui::Pos2, to: egui::Pos2) {
    use egui::{Event, Modifiers, PointerButton};
    h.hover_at(from);
    h.run_steps(1);
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.run_steps(1);
    for k in 1..=4 {
        h.hover_at(from + (to - from) * (k as f32 / 4.0));
        h.run_steps(1);
    }
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
}

#[test]
fn the_laser_pen_and_zoom_work_from_the_consoles_slide() {
    use pdfcraft_ui_egui::presenter::aids::Aid;
    let dir = folder("aids");
    let mut h = harness(&dir, pdf_pages(3));
    present(&mut h);
    let slide = h.get_by_label("Current slide, 1").rect();
    let aids = |h: &Harness<'static, PdfCraftApp>| {
        let p = h.state().presenter.as_ref().unwrap();
        (p.aids.aid, p.aids.laser, p.aids.ink.get(&0).map_or(0, Vec::len), p.aids.zoom)
    };

    // L: the laser follows the pointer over the slide, as a place on the slide.
    h.key_press(egui::Key::L);
    h.hover_at(slide.left_top() + slide.size() * egui::vec2(0.25, 0.75));
    h.run_steps(2);
    let (aid, laser, ..) = aids(&h);
    assert_eq!(aid, Aid::Laser);
    let laser = laser.expect("the laser is on the slide");
    assert!(laser.x < 0.5 && laser.y > 0.5, "left and low, where the pointer is: {laser:?}");
    h.hover_at(slide.right_bottom() + egui::vec2(40.0, 40.0));
    h.run_steps(2);
    assert!(aids(&h).1.is_none(), "off the slide, no laser");

    // D: the pen draws a stroke; E erases it.
    h.key_press(egui::Key::D);
    h.run_steps(1);
    drag(&mut h, slide.left_top() + slide.size() * 0.3, slide.left_top() + slide.size() * 0.6);
    assert_eq!(aids(&h).2, 1, "one stroke on the first slide");
    h.get_by_label("Erase").click();
    h.run_steps(2);
    assert_eq!(aids(&h).2, 0, "erased");

    // Z: a region dragged out is what the audience sees enlarged; Esc gives the slide back.
    h.key_press(egui::Key::Z);
    h.run_steps(1);
    drag(&mut h, slide.left_top() + slide.size() * 0.1, slide.left_top() + slide.size() * 0.4);
    let (_, _, _, zoom) = aids(&h);
    let (page, region) = zoom.expect("a zoomed region");
    assert_eq!(page, 0);
    assert!(region.min.x < region.max.x && region.max.x < 0.5 && region.width() > 0.1, "{region:?}");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert!(aids(&h).3.is_none(), "Esc takes the zoom away first");
    assert!(h.state().presenter.is_some(), "and doesn't end the talk");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_time_left_warns_near_the_end_of_the_talk() {
    let dir = folder("warn");
    let mut h = harness(&dir, pdf_pages(2));
    present(&mut h);
    h.state_mut().presenter_settings.talk_minutes = 30;
    h.run_steps(2);
    assert!(h.query_by_label("Time left").is_some() && h.query_by_label("Time left — wrap up").is_none(), "far from the end, no warning");
    h.state_mut().presenter_settings.talk_minutes = 1;
    h.run_steps(2);
    assert!(h.query_by_label("Time left — wrap up").is_some(), "within the warning time");
    h.state_mut().presenter_settings.warn_minutes = 0;
    h.run_steps(2);
    assert!(h.query_by_label("Time left — wrap up").is_none(), "no warning when it is off");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_rehearsal_times_each_slide_and_its_timings_are_shown_next_time() {
    let dir = folder("rehearse");
    let mut h = harness(&dir, pdf_pages(3));
    present(&mut h);
    h.key_press(egui::Key::R);
    h.run_steps(10);
    h.key_press(egui::Key::ArrowRight);
    h.run_steps(20);
    h.get_by_label("Rehearse").click();
    h.run_steps(2);
    let file = dir.join("talk.rehearsal.json");
    assert!(file.is_file(), "the timings are kept beside the PDF");
    let p = h.state().presenter.as_ref().unwrap();
    let (first, second) = (p.rehearsed.on(0).unwrap(), p.rehearsed.on(1).unwrap());
    assert!(second > first, "longer on the second slide: {first} then {second}");
    assert!(p.rehearsed.on(2).is_none(), "the third was never shown");

    // Next time: the slide's rehearsed time beside its notes, and the pace against it.
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    h.state_mut().views[0].go_to_page(1);
    h.run_steps(2);
    present(&mut h);
    assert!(h.query_by_label_contains("Rehearsed: ").is_some(), "beside the notes");
    assert!(h.query_by_label("Behind rehearsal").is_some() || h.query_by_label("Ahead of rehearsal").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}
