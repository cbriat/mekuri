//! LaTeX source ↔ PDF through SyncTeX: an editor's forward search (`file.pdf#src=LINE:source.tex`)
//! brings the PDF up at that line's page and marks it; Preferences ▸ LaTeX says which editor a
//! ⌘-click opens the source in.

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use pdfcraft_ui_egui::PdfCraftApp;

use super::support::fixtures::pdf_pages;

/// A folder with `talk.pdf` (three pages) and its SyncTeX file: `talk.tex` line 7 is on page 2.
fn talk(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("mekuri-synctex-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("talk.pdf"), pdf_pages(3)).unwrap();
    std::fs::write(dir.join("talk.tex"), "% the source\n").unwrap();
    let tex = dir.join("talk.tex");
    let synctex = format!(
        "SyncTeX Version:1\nInput:1:{}\nOutput:pdf\nMagnification:1000\nUnit:1\nX Offset:0\nY Offset:0\nContent:\n{{1\n(1,3:4736286,9000000:20000000,655360,131072\n)\n}}1\n{{2\n(1,7:4736286,7000000:20000000,655360,131072\nx1,7:4736286,7000000\n)\n}}2\n{{3\n(1,9:4736286,9000000:20000000,655360,131072\n)\n}}3\n",
        tex.display()
    );
    std::fs::write(dir.join("talk.synctex"), synctex).unwrap();
    dir
}

fn harness() -> Harness<'static, PdfCraftApp> {
    let mut h = Harness::builder().with_size(egui::vec2(1200.0, 800.0)).build_eframe(|_cc| {
        let mut app = PdfCraftApp::new();
        app.run_inline = true;
        app.set_option("language", "en").unwrap();
        app
    });
    h.run_steps(3);
    h
}

#[test]
fn a_forward_search_shows_the_line_and_marks_it() {
    let dir = talk("forward");
    let mut h = harness();
    let pdf = dir.join("talk.pdf");
    let target = format!("{}#src=7:{}", pdf.display(), dir.join("talk.tex").display());
    let _ = h.state_mut().open_path(&target);
    h.run_steps(6);
    let view = &h.state().views[0];
    assert_eq!(view.current, 1, "the line's page");
    assert!(view.flash.is_some_and(|(page, _, _)| page == 1), "and its place marked");

    // Again with the PDF open already: it comes to the front at the new line.
    let target = format!("{}#src=9:{}", pdf.display(), dir.join("talk.tex").display());
    let _ = h.state_mut().open_path(&target);
    h.run_steps(6);
    assert_eq!(h.state().views.len(), 1, "the same tab");
    assert_eq!(h.state().views[0].current, 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_forward_search_without_synctex_says_so_and_still_opens_the_pdf() {
    let dir = talk("missing");
    std::fs::remove_file(dir.join("talk.synctex")).unwrap();
    let mut h = harness();
    let target = format!("{}#src=7:{}", dir.join("talk.pdf").display(), dir.join("talk.tex").display());
    let _ = h.state_mut().open_path(&target);
    h.run_steps(6);
    assert_eq!(h.state().views.len(), 1, "the PDF opens");
    assert!(h.query_by_label_contains("no SyncTeX file").is_some(), "and the notice says why it isn't at the line");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn preferences_choose_the_editor_a_source_line_opens_in() {
    let mut h = harness();
    h.state_mut().execute("app.preferences");
    h.run_steps(3);
    for editor in ["Automatic", "VS Code", "Zed", "TeXstudio", "Other"] {
        assert!(h.query_all_by(|n| n.role() == Role::RadioButton && n.label().as_deref() == Some(editor)).count() >= 1, "{editor} is offered");
    }
    h.state_mut().set_option("source_editor", "custom").unwrap();
    h.state_mut().set_option("source_editor_command", "subl {file}:{line}").unwrap();
    assert!(h.state_mut().set_option("source_editor", "notepad").is_err());
    assert!(h.state().persist().contains("subl {file}:{line}"), "remembered");
}
