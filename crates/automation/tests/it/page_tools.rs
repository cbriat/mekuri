//! Remove white margins, resize, merge front and back scans, blank and duplicate pages, and
//! splitting at blank pages or several files at once, through the tools.

use std::path::{Path, PathBuf};

use pdfcraft_automation::{Automation, Content};
use serde_json::{Value, json};

/// A document whose pages show `texts` (an empty text is a blank page), 200 × 300 points each.
fn pages(texts: &[&str]) -> Vec<u8> {
    let n = texts.len();
    let mut objs: Vec<Vec<u8>> = vec![b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()];
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + 2 * i)).collect();
    objs.push(format!("<< /Type /Pages /Kids [{}] /Count {n} /MediaBox [0 0 200 300] >>", kids.join(" ")).into_bytes());
    objs.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    for (i, t) in texts.iter().enumerate() {
        objs.push(format!("<< /Type /Page /Parent 2 0 R /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>", 5 + 2 * i).into_bytes());
        let body = if t.is_empty() { String::new() } else { format!("BT /F1 24 Tf 20 150 Td ({t}) Tj ET") };
        objs.push(format!("<< /Length {} >>\nstream\n{body}\nendstream", body.len()).into_bytes());
    }
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

fn workdir(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mekuri-page-tools-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("made");
    dir
}

fn auto(dir: &Path) -> Automation {
    Automation::new().with_root(dir).expect("root").with_clock(|| 1_700_000_000)
}

fn ok(a: &mut Automation, tool: &str, args: Value) -> Value {
    match a.call(tool, &args) {
        Ok(mut c) => match c.remove(0) {
            Content::Json(v) => v,
            other => panic!("{tool}: expected JSON, got {other:?}"),
        },
        Err(e) => panic!("{tool} {args}: {e}"),
    }
}

fn open(a: &mut Automation, dir: &Path, name: &str, texts: &[&str]) -> u64 {
    std::fs::write(dir.join(name), pages(texts)).expect("written");
    ok(a, "doc_open", json!({ "path": name }))["doc"].as_u64().expect("doc")
}

fn texts(a: &mut Automation, doc: u64) -> Vec<String> {
    let out = ok(a, "text_extract", json!({ "doc": doc }));
    out["pages"].as_array().expect("pages").iter().map(|p| p["text"].as_str().unwrap_or_default().trim().to_string()).collect()
}

fn size(a: &mut Automation, doc: u64, page: usize) -> (f64, f64) {
    let info = ok(a, "doc_info", json!({ "doc": doc }));
    let p = &info["pages"][page];
    (p["width"].as_f64().expect("width"), p["height"].as_f64().expect("height"))
}

#[test]
fn white_margins_are_cropped_off_and_blank_pages_left_alone() {
    let dir = workdir("trim");
    let mut a = auto(&dir);
    let doc = open(&mut a, &dir, "a.pdf", &["One", ""]);
    let out = ok(&mut a, "page_trim_margins", json!({ "doc": doc, "margin": 2 }));
    assert_eq!(out["cropped"], 1);
    assert_eq!(out["empty_pages"], json!([2]));
    let (w, h) = size(&mut a, doc, 0);
    assert!(w < 200.0 && h < 300.0, "{w} × {h}");
    assert_eq!(size(&mut a, doc, 1), (200.0, 300.0));
    assert_eq!(texts(&mut a, doc)[0], "One");
}

#[test]
fn pages_take_a_paper_size_by_name_and_keep_their_text() {
    let dir = workdir("resize");
    let mut a = auto(&dir);
    let doc = open(&mut a, &dir, "a.pdf", &["One", "Two"]);
    ok(&mut a, "page_resize", json!({ "doc": doc, "size": "A4" }));
    let (w, h) = size(&mut a, doc, 1);
    assert!((w - 595.28).abs() < 0.5 && (h - 841.89).abs() < 0.5, "{w} × {h}");
    assert_eq!(texts(&mut a, doc), ["One", "Two"]);
    assert!(a.call("page_resize", &json!({ "doc": doc, "size": "Napkin" })).is_err());
}

#[test]
fn the_second_half_of_a_scan_goes_behind_the_first() {
    let dir = workdir("interleave");
    let mut a = auto(&dir);
    let doc = open(&mut a, &dir, "a.pdf", &["F1", "F2", "B2", "B1"]);
    ok(&mut a, "page_interleave", json!({ "doc": doc }));
    assert_eq!(texts(&mut a, doc), ["F1", "B1", "F2", "B2"]);
}

#[test]
fn blank_and_duplicate_pages_are_found_and_deleted() {
    let dir = workdir("blank");
    let mut a = auto(&dir);
    let doc = open(&mut a, &dir, "a.pdf", &["One", "", "Two", "One", ""]);
    assert_eq!(ok(&mut a, "page_find_blank", json!({ "doc": doc }))["blank_pages"], json!([2, 5]));
    assert_eq!(ok(&mut a, "page_find_duplicates", json!({ "doc": doc }))["groups"], json!([[1, 4]]));
    ok(&mut a, "page_find_blank", json!({ "doc": doc, "delete": true }));
    ok(&mut a, "page_find_duplicates", json!({ "doc": doc, "delete": true }));
    assert_eq!(texts(&mut a, doc), ["One", "Two"]);
}

#[test]
fn a_split_at_blank_pages_leaves_them_out_and_never_replaces_a_file() {
    let dir = workdir("split-blank");
    let mut a = auto(&dir);
    let doc = open(&mut a, &dir, "a.pdf", &["One", "", "Two", "Three", "", ""]);
    std::fs::create_dir_all(dir.join("out")).expect("made");
    std::fs::write(dir.join("out/a-part1.pdf"), b"keep me").expect("written");
    let out = ok(&mut a, "doc_split", json!({ "doc": doc, "blank_pages": true, "out_dir": "out" }));
    let files = out["files"].as_array().expect("files");
    assert_eq!(files.len(), 2);
    assert_eq!((files[1]["first_page"].as_u64(), files[1]["last_page"].as_u64()), (Some(3), Some(4)));
    assert_eq!(std::fs::read(dir.join("out/a-part1.pdf")).expect("kept"), b"keep me");
    assert!(files.iter().all(|f| !f["path"].as_str().unwrap_or_default().ends_with("a-part1.pdf")));
}

#[test]
fn several_files_are_split_the_same_way_in_one_run() {
    let dir = workdir("split-files");
    let mut a = auto(&dir);
    std::fs::write(dir.join("x.pdf"), pages(&["1", "2", "3"])).expect("written");
    std::fs::write(dir.join("y.pdf"), pages(&["1", "2"])).expect("written");
    std::fs::write(dir.join("broken.pdf"), b"not a pdf").expect("written");
    let out = ok(&mut a, "doc_split_files", json!({ "paths": ["x.pdf", "y.pdf", "broken.pdf"], "every": 1, "out_dir": "parts" }));
    let results = out["results"].as_array().expect("results");
    assert_eq!(results[0]["files"].as_array().map(Vec::len), Some(3));
    assert_eq!(results[1]["files"].as_array().map(Vec::len), Some(2));
    assert!(results[2]["error"].is_string());
    assert_eq!(std::fs::read_dir(dir.join("parts")).expect("folder").count(), 5);
}

/// Review notes quote what a highlight marks, with its note and its replies, under its page.
#[test]
fn review_notes_quote_highlights_with_their_notes_and_replies() {
    let dir = workdir("review-notes");
    let mut a = auto(&dir);
    let doc = open(&mut a, &dir, "a.pdf", &["Intro", "Results hold"]);
    let hl = ok(
        &mut a,
        "comment_add",
        json!({ "doc": doc, "page": 2, "type": "highlight", "find": "Results", "contents": "Which data set?", "author": "Ada" }),
    );
    let id = hl["comment"]["id"].clone();
    ok(&mut a, "comment_reply", json!({ "doc": doc, "id": id, "text": "The second one", "author": "Bob" }));
    let out = ok(&mut a, "comment_review_notes", json!({ "doc": doc, "out": "notes.md" }));
    let notes = out["notes"].as_str().expect("notes");
    let page2 = notes.find("## Page 2").expect("page 2 has a section");
    let section = &notes[page2..];
    assert!(section.contains("“Results”") && section.contains("Which data set?") && section.contains("Bob: The second one"), "{notes}");
    assert_eq!(std::fs::read_to_string(dir.join("notes.md")).expect("written"), notes);
}

/// Compare page ranges: a chapter compared with itself where it moved to shows only what changed
/// in it, not the pages around it.
#[test]
fn a_moved_chapter_is_compared_with_itself() {
    let dir = workdir("compare-ranges");
    let mut a = auto(&dir);
    let old = open(&mut a, &dir, "old.pdf", &["Intro", "Chapter one"]);
    let new = open(&mut a, &dir, "new.pdf", &["Preface", "Intro", "Chapter two"]);
    let whole = ok(&mut a, "doc_compare", json!({ "doc": new, "other": old }));
    let ranged = ok(&mut a, "doc_compare", json!({ "doc": new, "other": old, "pages": [3], "other_pages": [2] }));
    let changes = |v: &Value| v["changes"].as_array().map_or(0, Vec::len);
    assert!(changes(&ranged) < changes(&whole), "{ranged} vs {whole}");
    assert_eq!(changes(&ranged), 1, "{ranged}");
    assert_eq!(ranged["changes"][0]["old"]["text"], "one");
    assert_eq!(ranged["changes"][0]["new"]["text"], "two");
    assert!(a.call("doc_compare", &json!({ "doc": new, "other": old, "other_pages": [9] })).is_err());
}

/// Spelling: a misspelled word in typed text is found with its corrections.
#[test]
fn misspelled_words_are_found_with_corrections() {
    let dir = workdir("spelling");
    let mut a = auto(&dir);
    let out = ok(&mut a, "text_check_spelling", json!({ "text": "Please chekc the figures." }));
    let words = out["misspelled"].as_array().expect("list");
    assert_eq!(words.len(), 1, "{out}");
    assert_eq!(words[0]["word"], "chekc");
    assert!(words[0]["suggestions"].as_array().expect("fixes").iter().any(|s| s == "check"), "{out}");
}
