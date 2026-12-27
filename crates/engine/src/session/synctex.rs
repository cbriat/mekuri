//! SyncTeX through the session: a document's page and point to its LaTeX source line, and a
//! source line to the place in the PDF. The `.synctex.gz` beside the PDF is read once and again
//! only when TeX writes it anew.

use std::path::Path;
use std::sync::Arc;

use super::{DocId, Session};
use crate::synctex::{SyncTex, file_for};

impl Session {
    /// The SyncTeX data of the PDF at `pdf`, read again only when its file has changed.
    fn synctex_for(&self, pdf: &Path) -> Result<Arc<SyncTex>, String> {
        let file = file_for(pdf).ok_or_else(|| {
            format!("there is no SyncTeX file beside {}: build it with SyncTeX on (pdflatex -synctex=1, or latexmk's default)", pdf.display())
        })?;
        let written = std::fs::metadata(&file).and_then(|m| m.modified()).map_err(|e| format!("{}: {e}", file.display()))?;
        let mut cache = self.synctex.lock().map_err(|_| "the SyncTeX cache is unavailable".to_string())?;
        if let Some((when, data)) = cache.get(&file)
            && *when == written
        {
            return Ok(data.clone());
        }
        let mut data = SyncTex::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        if let Some(dir) = pdf.parent() {
            data.relocate(dir);
        }
        let data = Arc::new(data);
        cache.insert(file, (written, data.clone()));
        Ok(data)
    }

    /// The LaTeX source file and line that made the point `(x, y)` (view space: points from the
    /// page's top-left corner) of page `page` (from 0) of document `id`.
    pub fn synctex_source(&self, id: DocId, page: usize, x: f32, y: f32) -> Result<(String, u32), String> {
        let doc = self.get(id).ok_or("the document is not open")?;
        let path = doc.path.as_deref().ok_or("the document has no file, so it has no SyncTeX file")?;
        self.synctex_for(Path::new(path))?.source_at(page, x, y).ok_or_else(|| format!("SyncTeX has nothing for page {} there", page + 1))
    }

    /// Where line `line` of LaTeX source `source` shows in the PDF at `pdf`: its page (from 0) and
    /// area, `[x0, y0, x1, y1]` in view space.
    pub fn synctex_place(&self, pdf: &Path, source: &Path, line: u32) -> Result<(usize, [f32; 4]), String> {
        self.synctex_for(pdf)?.place_of(source, line).ok_or_else(|| format!("line {line} of {} isn't in the PDF's SyncTeX file", source.display()))
    }
}
