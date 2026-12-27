//! File ▸ Library…: the documents of the library folders as covers, indexed on disk, and a
//! search through their text that opens a document at the page found.

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use pdfcraft_ui_egui::PdfCraftApp;

/// A PDF of our own whose page `i` shows the text `pages[i]`.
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
        let content = format!("BT /F1 14 Tf 30 150 Td ({text}) Tj ET");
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

#[test]
fn the_library_lists_its_folders_documents_and_finds_their_text() {
    let dir = std::env::temp_dir().join(format!("mekuri-library-it-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let docs = dir.join("docs");
    std::fs::create_dir_all(docs.join("nested")).unwrap();
    std::fs::write(docs.join("alpha.pdf"), text_pdf(&["Rivers and hills"])).unwrap();
    std::fs::write(docs.join("nested").join("beta.pdf"), text_pdf(&["The harbour at dawn", "The lighthouse keeper slept"])).unwrap();
    std::fs::write(docs.join("notes.txt"), b"not a document").unwrap();
    let (index, folders) = (dir.join("index"), docs.clone());
    let mut h = Harness::builder().with_size(egui::vec2(1300.0, 950.0)).build_eframe(move |_cc| {
        let mut app = PdfCraftApp::new();
        app.set_option("language", "en").unwrap();
        app.set_option("library_index", &index.to_string_lossy()).unwrap();
        app.set_option("library_folders", &folders.to_string_lossy()).unwrap();
        app
    });
    h.state_mut().execute("file.library");
    // Indexed on a thread of its own; done when Update is offered again.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        h.run_steps(2);
        if h.query_by_label("Update").is_some() && h.query_by_label("2 documents").is_some() {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "the library is indexed in time");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // Both documents have a cover button; the text file is not listed.
    h.get_by_role_and_label(Role::Button, "alpha");
    h.get_by_role_and_label(Role::Button, "beta");
    assert!(h.query_by_label("notes").is_none());
    assert!(dir.join("index").join("index.tsv").is_file(), "the index is kept on disk");

    let search = h.get_by_role_and_label(Role::SearchInput, "Search the library");
    search.focus();
    search.type_text("lighthouse KEEPER");
    h.run_steps(1);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert!(h.query_by_label("alpha, page 1").is_none(), "only the document that has the words");
    h.get_by_label("beta, page 2").click();
    for _ in 0..40 {
        h.run_steps(2);
        if h.state().views.first().is_some_and(|v| v.current == 1) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let view = &h.state().views[0];
    assert_eq!(view.current, 1, "opened at the page the words are on");
    // The folders are remembered.
    assert!(h.state().persist().contains("library_folders"));
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}
