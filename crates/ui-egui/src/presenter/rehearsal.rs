//! Rehearsing a talk: while Rehearse is on, the time spent on each slide is counted; when it
//! stops, the timings are kept beside the PDF (`talk.pdf` → `talk.rehearsal.json`) and shown in
//! the console next time, beside each slide's notes, with how far ahead or behind the talk runs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Where the timings of the PDF at `pdf` are kept: beside it, `talk.pdf` → `talk.rehearsal.json`.
pub fn rehearsal_path(pdf: &Path) -> PathBuf {
    pdf.with_extension("rehearsal.json")
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Stored {
    /// Seconds on each page, by page number from 1 (as the notes file counts them).
    pages: BTreeMap<usize, f64>,
    /// When it was rehearsed.
    #[serde(default)]
    made: String,
}

/// A talk's rehearsed timings, and the file they are kept in.
#[derive(Clone, Debug, Default)]
pub struct Rehearsal {
    /// `None` keeps them in memory only (a document with no file).
    file: Option<PathBuf>,
    /// Seconds on each page (from 0).
    pub seconds: BTreeMap<usize, f64>,
    pub made: String,
}

impl Rehearsal {
    /// The timings kept in `file`, or none yet.
    pub fn open(file: PathBuf) -> Rehearsal {
        let stored: Stored = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let seconds = stored.pages.into_iter().filter(|(p, s)| *p >= 1 && s.is_finite() && *s >= 0.0).map(|(p, s)| (p - 1, s)).collect();
        Rehearsal { file: Some(file), seconds, made: stored.made }
    }

    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// Seconds rehearsed on `page`.
    pub fn on(&self, page: usize) -> Option<f64> {
        self.seconds.get(&page).copied()
    }

    /// Seconds rehearsed on the pages before `page`: where the talk should be when it starts.
    pub fn before(&self, page: usize) -> f64 {
        self.seconds.range(..page).map(|(_, s)| s).sum()
    }

    pub fn total(&self) -> f64 {
        self.seconds.values().sum()
    }

    pub fn is_empty(&self) -> bool {
        self.seconds.is_empty()
    }

    /// Keeps `seconds` as the talk's timings, and writes them (when there is a file).
    pub fn replace(&mut self, seconds: BTreeMap<usize, f64>) -> Result<(), String> {
        self.seconds = seconds;
        self.made = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
        let Some(file) = &self.file else { return Ok(()) };
        let stored = Stored { pages: self.seconds.iter().map(|(p, s)| (p + 1, (s * 10.0).round() / 10.0)).collect(), made: self.made.clone() };
        let json = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
        let tmp = file.with_extension("json.part");
        std::fs::write(&tmp, json).and_then(|()| std::fs::rename(&tmp, file)).map_err(|e| e.to_string())
    }
}

/// The time counted while rehearsing.
#[derive(Clone, Debug, Default)]
pub struct Recording {
    pub seconds: BTreeMap<usize, f64>,
}

impl Recording {
    /// Counts `dt` seconds on `page`.
    pub fn add(&mut self, page: usize, dt: f64) {
        if dt.is_finite() && dt > 0.0 {
            *self.seconds.entry(page).or_insert(0.0) += dt;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timings_are_kept_beside_the_pdf_by_page_number_and_read_back() {
        let dir = std::env::temp_dir().join(format!("mekuri-rehearsal-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = rehearsal_path(&dir.join("talk.pdf"));
        assert!(file.to_string_lossy().ends_with("talk.rehearsal.json"));
        let mut r = Rehearsal::open(file.clone());
        assert!(r.is_empty());
        let mut rec = Recording::default();
        rec.add(0, 30.0);
        rec.add(2, 45.0);
        rec.add(0, 15.0);
        rec.add(1, f64::NAN);
        r.replace(rec.seconds).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("\"1\"") && text.contains("\"3\""), "pages counted from 1 in the file: {text}");
        let back = Rehearsal::open(file);
        assert_eq!(back.on(0), Some(45.0));
        assert_eq!(back.on(1), None);
        assert!(back.before(2) < back.before(3) && back.before(3) == back.total());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
