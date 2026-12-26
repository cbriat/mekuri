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
