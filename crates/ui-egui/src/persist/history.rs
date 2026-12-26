//! File ▸ History: every document opened, kept in `history.json` beside the settings, for as long
//! as the user keeps it (the newest [`MAX_ENTRIES`]).
//!
//! The file is meant to be read and edited by hand:
//!
//! ```json
//! {
//!   "version": 1,
//!   "entries": [
//!     { "path": "/Users/me/Reports/Q3.pdf", "name": "Q3.pdf", "opened": "2026-12-26T10:42:07+01:00", "page": 12 }
//!   ]
//! }
//! ```
//!
//! Newest first. `opened` is RFC 3339 and `page` counts from 1. A document opened again on the same
//! day moves up instead of being listed twice. Every change reads the file again first, so edits
//! made by hand, and by other PdfCraft windows (each its own process), are kept. A file that can't
//! be read is never written over: the History window says what is wrong, and the app keeps what
//! it opens in memory until the file is fixed or cleared.

use std::path::{Path, PathBuf};

use chrono::{DateTime, FixedOffset, Local};

/// The most entries kept: the oldest go first.
pub const MAX_ENTRIES: usize = 10_000;

/// One document opened.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryEntry {
    pub path: String,
    pub name: String,
    pub opened: DateTime<FixedOffset>,
    /// The page it was on when last seen, from 1.
    pub page: usize,
}

impl HistoryEntry {
    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({ "path": self.path, "name": self.name, "opened": self.opened.to_rfc3339(), "page": self.page })
    }

    fn from_json(v: &serde_json::Value) -> Result<Self, String> {
        let text = |k: &str| v.get(k).and_then(serde_json::Value::as_str).ok_or_else(|| format!("\"{k}\" is missing or not text"));
        let path = text("path")?.to_string();
        if path.is_empty() {
            return Err("\"path\" is empty".into());
        }
        let name = v.get("name").and_then(serde_json::Value::as_str).map_or_else(|| file_name(&path), str::to_string);
        let opened = DateTime::parse_from_rfc3339(text("opened")?).map_err(|e| format!("\"opened\" isn't a date and time ({e})"))?;
        let page = match v.get("page") {
            None => 1,
            Some(p) => p.as_u64().and_then(|p| usize::try_from(p).ok()).filter(|p| *p >= 1).ok_or("\"page\" isn't a page number from 1")?,
        };
        Ok(Self { path, name, opened, page })
    }
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// The history and its file.
#[derive(Default)]
pub struct History {
    /// `history.json`; `None` keeps the history in memory only (tests, the web).
    file: Option<PathBuf>,
    /// Newest first.
    pub entries: Vec<HistoryEntry>,
    /// The file's modification time when last read or written: a different one means someone
    /// else changed it.
    stamp: Option<std::time::SystemTime>,
    /// Why the file can't be read, while it can't: it is then never written.
    pub error: Option<String>,
}

impl History {
    /// The history kept in `file`, read now.
    pub fn open(file: PathBuf) -> Self {
        let mut history = Self { file: Some(file), ..Self::default() };
        history.reload();
        history
    }

    /// The file, if the history has one.
    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// Read the file again if it changed since it was last read or written (by hand, or by another
    /// window).
    pub fn refresh(&mut self) {
        let Some(file) = &self.file else { return };
        let stamp = std::fs::metadata(file).and_then(|m| m.modified()).ok();
        if stamp != self.stamp || stamp.is_none() {
            self.reload();
        }
    }

    fn reload(&mut self) {
        let Some(file) = &self.file else { return };
        self.stamp = std::fs::metadata(file).and_then(|m| m.modified()).ok();
        match std::fs::read_to_string(file) {
            Ok(text) => match parse(&text) {
                Ok(entries) => {
                    self.entries = entries;
                    self.error = None;
                }
                Err(e) => self.error = Some(e),
            },
            // Not there yet: an empty history, written on the first change.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.entries.clear();
                self.error = None;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    /// A document was opened now.
    pub fn opened(&mut self, path: &str, name: &str) {
        self.opened_at(path, name, Local::now().fixed_offset());
    }

    fn opened_at(&mut self, path: &str, name: &str, now: DateTime<FixedOffset>) {
        self.refresh();
        let day = now.with_timezone(&Local).date_naive();
        let page = self.entries.iter().find(|e| e.path == path).map_or(1, |e| e.page);
        // Opened again the same day: one entry, moved up.
        self.entries.retain(|e| !(e.path == path && e.opened.with_timezone(&Local).date_naive() == day));
        self.entries.insert(0, HistoryEntry { path: path.to_string(), name: name.to_string(), opened: now, page });
        self.entries.truncate(MAX_ENTRIES);
        self.write();
    }

    /// The pages documents were on as they closed (`(path, page from 1)`), on their newest entries.
    pub fn left_at(&mut self, pages: &[(String, usize)]) {
        if pages.is_empty() {
            return;
        }
        self.refresh();
        let mut changed = false;
        for (path, page) in pages {
            if let Some(e) = self.entries.iter_mut().find(|e| &e.path == path)
                && e.page != *page
            {
                e.page = *page;
                changed = true;
            }
        }
        if changed {
            self.write();
        }
    }

    /// Remove one entry (as it was shown: the file may have changed since).
    pub fn remove(&mut self, entry: &HistoryEntry) {
        self.refresh();
        self.entries.retain(|e| !(e.path == entry.path && e.opened == entry.opened));
        self.write();
    }

    /// Forget everything. Also how a file that can't be read is started over.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.error = None;
        self.write();
    }

    /// Write the file (pretty, for hand edits), unless it couldn't be read: then it stays as the
    /// user left it.
    fn write(&mut self) {
        if self.error.is_some() {
            return;
        }
        let Some(file) = &self.file else { return };
        let text = to_text(&self.entries);
        let part = file.with_extension("json.part");
        let written = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&part, text))
            .and_then(|()| std::fs::rename(&part, file));
        match written {
            Ok(()) => self.stamp = std::fs::metadata(file).and_then(|m| m.modified()).ok(),
            Err(e) => log::warn!("history: {} ({e})", file.display()),
        }
    }
}

/// The file's text for `entries`.
fn to_text(entries: &[HistoryEntry]) -> String {
    let value = serde_json::json!({ "version": 1, "entries": entries.iter().map(HistoryEntry::to_json).collect::<Vec<_>>() });
    let mut text = serde_json::to_string_pretty(&value).unwrap_or_default();
    text.push('\n');
    text
}

/// The entries of a history file, newest first, or what is wrong with it.
fn parse(text: &str) -> Result<Vec<HistoryEntry>, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("not JSON ({e})"))?;
    let list = value.get("entries").and_then(serde_json::Value::as_array).ok_or("\"entries\" is missing or not a list")?;
    let mut entries = list
        .iter()
        .enumerate()
        .map(|(i, v)| HistoryEntry::from_json(v).map_err(|e| format!("entry {}: {e}", i + 1)))
        .collect::<Result<Vec<_>, _>>()?;
    // Hand edits may leave them in any order.
    entries.sort_by_key(|e| std::cmp::Reverse(e.opened));
    entries.truncate(MAX_ENTRIES);
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(text).unwrap()
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pdfcraft-history-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("history.json")
    }

    #[test]
    fn opening_again_the_same_day_moves_the_entry_up_and_another_day_adds_one() {
        let mut h = History::default();
        let monday = Local::now().fixed_offset();
        h.opened_at("/a.pdf", "a.pdf", monday);
        h.opened_at("/b.pdf", "b.pdf", monday);
        h.opened_at("/a.pdf", "a.pdf", monday);
        assert_eq!(h.entries.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(), ["/a.pdf", "/b.pdf"]);
        h.left_at(&[("/a.pdf".into(), 7)]);
        h.opened_at("/a.pdf", "a.pdf", monday + chrono::Duration::days(2));
        assert_eq!(h.entries.len(), 3, "another day is another entry");
        assert_eq!(h.entries[0].page, 7, "it reopens where it was left");
    }

    #[test]
    fn the_file_round_trips_and_keeps_edits_made_by_hand_or_by_other_windows() {
        let file = temp("round-trip");
        let mut h = History::open(file.clone());
        h.opened_at("/a.pdf", "a.pdf", at("2026-12-01T09:00:00+01:00"));
        // Another window (or the user) adds an entry behind this one's back.
        let mut other = History::open(file.clone());
        other.opened_at("/b.pdf", "b.pdf", at("2026-12-02T09:00:00+01:00"));
        h.opened_at("/c.pdf", "c.pdf", at("2026-12-03T09:00:00+01:00"));
        let names: Vec<String> = History::open(file.clone()).entries.into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["c.pdf", "b.pdf", "a.pdf"], "nothing lost between the two writers");
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn a_file_that_cant_be_read_is_never_written_over() {
        let file = temp("broken");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let broken = r#"{"version":1,"entries":[{"path":"/a.pdf","opened":"yesterday"}]}"#;
        std::fs::write(&file, broken).unwrap();
        let mut h = History::open(file.clone());
        assert!(h.error.as_deref().is_some_and(|e| e.contains("entry 1") && e.contains("opened")), "{:?}", h.error);
        h.opened("/b.pdf", "b.pdf");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), broken, "the user's text is left alone");
        h.clear();
        assert!(h.error.is_none() && History::open(file.clone()).entries.is_empty(), "clearing starts it over");
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn hand_written_entries_need_only_a_path_and_a_time() {
        let entries = parse(
            r#"{"entries":[{"path":"/x/old.pdf","opened":"2025-01-01T00:00:00Z"},{"path":"/x/new.pdf","opened":"2026-01-01T00:00:00Z","page":4}]}"#,
        )
        .unwrap();
        assert_eq!(entries[0].name, "new.pdf", "newest first, whatever the order in the file");
        assert_eq!((entries[1].name.as_str(), entries[1].page), ("old.pdf", 1));
        for bad in ["[]", "{}", r#"{"entries":[{"path":""}]}"#, r#"{"entries":[{"path":"/a","opened":"2026-01-01T00:00:00Z","page":0}]}"#] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
