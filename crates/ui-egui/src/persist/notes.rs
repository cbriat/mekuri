//! Speaker notes for the presenter screen, kept beside the PDF in plain text so they travel with
//! the slides and can be written in any editor: `talk.pdf` has its notes in `talk.notes.md`.
//!
//! ```markdown
//! <!-- Speaker notes for talk.pdf … -->
//!
//! ## Page 1
//!
//! Welcome everyone.
//!
//! ## Page 4
//!
//! Point at the second curve.
//! ```
//!
//! A `## Page N` heading (N counts from 1, as the pages do, whatever their labels) starts a page's
//! notes, and they run to the next heading. Text before the first heading is kept as it is. A page
//! without notes of its own shows those of the page before it that shares its label: the steps of
//! one slide, as LaTeX Beamer numbers them, share their notes. The file is read again when it
//! changes on disk, unless notes typed in the app are waiting to be written.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Where the notes of the PDF at `pdf` are kept: beside it, `talk.pdf` → `talk.notes.md`.
pub fn notes_path(pdf: &Path) -> PathBuf {
    pdf.with_extension("notes.md")
}

/// The notes of one document, by page (from 0), and their file.
#[derive(Default)]
pub struct SpeakerNotes {
    /// `None` keeps them in memory only (a document with no file).
    file: Option<PathBuf>,
    /// Text before the first heading, written back as it was.
    preamble: String,
    notes: BTreeMap<usize, String>,
    /// The file's modification time when last read or written.
    stamp: Option<std::time::SystemTime>,
    /// Notes typed since the last write.
    dirty: bool,
    /// Why the file couldn't be read or written, while it couldn't.
    pub error: Option<String>,
}

impl SpeakerNotes {
    /// The notes kept in `file`, read now (none yet when it doesn't exist).
    pub fn open(file: PathBuf) -> Self {
        let mut notes = Self { file: Some(file), ..Self::default() };
        notes.reload();
        notes
    }

    /// The file, if the notes have one.
    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// Whether notes typed in the app wait to be written.
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// Read the file again if it changed on disk since (an editor saved it), unless notes typed
    /// here wait to be written: those win.
    pub fn refresh(&mut self) {
        let Some(file) = &self.file else { return };
        if self.dirty {
            return;
        }
        let stamp = std::fs::metadata(file).and_then(|m| m.modified()).ok();
        if stamp != self.stamp {
            self.reload();
        }
    }

    fn reload(&mut self) {
        let Some(file) = &self.file else { return };
        self.stamp = std::fs::metadata(file).and_then(|m| m.modified()).ok();
        match std::fs::read_to_string(file) {
            Ok(text) => {
                (self.preamble, self.notes) = parse(&text);
                self.error = None;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.preamble.clear();
                self.notes.clear();
                self.error = None;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    /// Page `page`'s own notes (from 0), empty when it has none.
    pub fn get(&self, page: usize) -> &str {
        self.notes.get(&page).map_or("", String::as_str)
    }

    /// The page whose notes show on `page`, and where notes typed there go: `page` when it has
    /// notes of its own, else the nearest page before it with notes among those sharing its label
    /// (one slide's steps), else the first of those pages. `labels` are the pages' labels.
    pub fn owner(&self, page: usize, labels: &[String]) -> usize {
        let label = labels.get(page).filter(|l| !l.is_empty());
        let mut first = page;
        for p in (0..=page).rev() {
            if p != page && labels.get(p).filter(|l| !l.is_empty()) != label {
                break;
            }
            if label.is_none() && p != page {
                break;
            }
            if !self.get(p).is_empty() {
                return p;
            }
            first = p;
        }
        first
    }

    /// The notes that show on `page`: its own or its slide's ([`Self::owner`]).
    pub fn shown(&self, page: usize, labels: &[String]) -> &str {
        self.get(self.owner(page, labels))
    }

    /// Set page `page`'s notes (empty removes them). Written by [`Self::save`].
    pub fn set(&mut self, page: usize, text: String) {
        if self.get(page) == text {
            return;
        }
        if text.trim().is_empty() {
            self.notes.remove(&page);
        } else {
            self.notes.insert(page, text);
        }
        self.dirty = true;
    }

    /// Write the notes typed since the last write. A file is only made once there are notes.
    pub fn save(&mut self) -> Result<(), String> {
        if !self.dirty {
            return Ok(());
        }
        let Some(file) = &self.file else {
            self.dirty = false;
            return Ok(());
        };
        if self.notes.is_empty() && !file.exists() {
            self.dirty = false;
            return Ok(());
        }
        let name = file.file_name().map(|n| n.to_string_lossy().replace(".notes.md", ".pdf")).unwrap_or_default();
        let text = to_text(&self.preamble, &self.notes, &name);
        let part = file.with_extension("md.part");
        let written = std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, file));
        match written {
            Ok(()) => {
                self.stamp = std::fs::metadata(file).and_then(|m| m.modified()).ok();
                self.dirty = false;
                self.error = None;
                Ok(())
            }
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                let e = format!("{} ({e})", file.display());
                self.error = Some(e.clone());
                Err(e)
            }
        }
    }
}

/// The page number of a `## Page N` heading line, from 0.
fn heading(line: &str) -> Option<usize> {
    let n: usize = line.trim_end().strip_prefix("## Page ")?.trim().parse().ok()?;
    n.checked_sub(1)
}

/// A notes file's preamble and notes by page.
fn parse(text: &str) -> (String, BTreeMap<usize, String>) {
    let mut preamble = String::new();
    let mut notes: BTreeMap<usize, String> = BTreeMap::new();
    let mut current: Option<(usize, String)> = None;
    let finish = |current: Option<(usize, String)>, notes: &mut BTreeMap<usize, String>| {
        if let Some((page, body)) = current {
            let body = body.trim_matches(|c| c == '\n' || c == '\r').to_string();
            if !body.trim().is_empty() {
                // A page given twice keeps both parts, in order.
                notes.entry(page).and_modify(|b| *b = format!("{b}\n\n{body}")).or_insert(body);
            }
        }
    };
    for line in text.lines() {
        if let Some(page) = heading(line) {
            finish(current.take(), &mut notes);
            current = Some((page, String::new()));
        } else if let Some((_, body)) = &mut current {
            body.push_str(line);
            body.push('\n');
        } else {
            preamble.push_str(line);
            preamble.push('\n');
        }
    }
    finish(current, &mut notes);
    (preamble.trim_end().to_string(), notes)
}

/// The file's text: the preamble (a note on the format, the first time), then each page's notes.
fn to_text(preamble: &str, notes: &BTreeMap<usize, String>, pdf_name: &str) -> String {
    let mut out = if preamble.trim().is_empty() {
        format!(
            "<!-- Speaker notes for {pdf_name}, shown by PdfCraft's presenter screen. Each \"## Page N\" heading starts the notes of page N (from 1); a page without notes shows those of the page before it with the same label. -->\n"
        )
    } else {
        format!("{preamble}\n")
    };
    for (page, text) in notes {
        out.push_str(&format!("\n## Page {}\n\n{}\n", page + 1, text.trim_end()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pdfcraft-notes-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("talk.notes.md")
    }

    #[test]
    fn notes_round_trip_and_keep_what_was_written_by_hand() {
        let file = temp("round-trip");
        std::fs::write(&file, "My talk, version 2.\n\n## Page 2\n\nFirst point.\n\nSecond paragraph.\n\n## Page 9\nLast.\n").unwrap();
        let mut notes = SpeakerNotes::open(file.clone());
        assert_eq!(notes.get(1), "First point.\n\nSecond paragraph.");
        assert_eq!(notes.get(8), "Last.");
        assert!(notes.get(0).is_empty());
        notes.set(0, "Welcome.".into());
        notes.set(8, String::new());
        notes.save().unwrap();
        let again = SpeakerNotes::open(file.clone());
        assert_eq!((again.get(0), again.get(1), again.get(8)), ("Welcome.", "First point.\n\nSecond paragraph.", ""));
        assert!(std::fs::read_to_string(&file).unwrap().starts_with("My talk, version 2."), "the text before the headings stays");
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn a_slides_steps_share_its_notes_until_one_has_its_own() {
        let labels: Vec<String> = ["1", "2", "2", "2", "3"].map(String::from).to_vec();
        let mut notes = SpeakerNotes::default();
        // Typed on a later step of slide 2 with no notes yet: they go to its first step.
        assert_eq!(notes.owner(3, &labels), 1);
        notes.set(1, "Slide two.".into());
        assert_eq!(notes.shown(2, &labels), "Slide two.");
        assert_eq!(notes.shown(3, &labels), "Slide two.");
        assert!(notes.shown(4, &labels).is_empty(), "another slide doesn't inherit them");
        assert!(notes.shown(0, &labels).is_empty(), "nor does the slide before");
        notes.set(3, "Last step.".into());
        assert_eq!((notes.shown(2, &labels), notes.shown(3, &labels)), ("Slide two.", "Last step."));
    }

    #[test]
    fn nothing_is_written_until_there_are_notes_and_edits_on_disk_are_read() {
        let file = temp("disk");
        let mut notes = SpeakerNotes::open(file.clone());
        notes.set(0, " ".into());
        notes.save().unwrap();
        assert!(!file.exists(), "no file for no notes");
        std::fs::write(&file, "## Page 1\nFrom the editor.\n").unwrap();
        // The modification time may not move within the same instant on every file system.
        notes.stamp = None;
        notes.refresh();
        assert_eq!(notes.get(0), "From the editor.");
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }
}
