//! File ▸ Library…: the documents in the reader's library folders (Zotero's storage among
//! them) as a grid of covers, and a search through all of their text. The index lives in the
//! per-user data folder (`pdfcraft_engine::library`); it is brought up to date on a thread of its
//! own, so the window stays usable while a large library is read.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use pdfcraft_engine::library::{Hit, Library};

use crate::PdfCraftApp;

/// How far the indexing thread has got.
#[derive(Default)]
pub(crate) struct Progress {
    pub running: AtomicBool,
    pub done: AtomicUsize,
    pub total: AtomicUsize,
}

/// A cover as shown: loaded, or known missing.
pub(crate) enum Cover {
    Shown(egui::TextureHandle),
    Missing,
}

#[derive(Default)]
pub(crate) struct LibraryState {
    /// The folders whose documents are listed (saved with the preferences).
    pub folders: Vec<PathBuf>,
    /// Where the index is kept; `None` where files aren't kept (then nothing is indexed).
    pub dir: Option<PathBuf>,
    pub index: Arc<Mutex<Library>>,
    pub progress: Arc<Progress>,
    pub query: String,
    /// The last search: its words and hits.
    pub hits: Option<(String, Vec<Hit>)>,
    pub covers: HashMap<PathBuf, Cover>,
}

/// The library index folder: `Library` in the portable data folder in portable mode, otherwise
/// in the platform's per-user data folder.
pub(crate) fn default_dir() -> Option<PathBuf> {
    crate::persist::recovery::RecoveryStore::default_dir()
        .and_then(|d| d.parent().map(|p| p.join(if cfg!(target_os = "linux") { "library" } else { "Library" })))
}

impl PdfCraftApp {
    /// File ▸ Library…: the window, and the index brought up to date.
    pub(crate) fn show_library(&mut self) {
        self.dialog = Some(crate::state::Dialog::Library);
        self.update_library();
    }

    /// Reads the library folders again and indexes what is new or changed, on its own thread.
    pub(crate) fn update_library(&mut self) {
        // Nothing to read: nothing written either (the index of folders taken out is kept until
        // there is a folder again, when its documents leave it).
        if self.library.folders.is_empty() {
            if let Ok(mut shown) = self.library.index.lock() {
                shown.entries.clear();
            }
            return;
        }
        let Some(dir) = self.library.dir.clone().or_else(default_dir) else { return };
        self.library.dir = Some(dir.clone());
        // Covers read again: a document indexed anew may have a new first page.
        self.library.covers.clear();
        let progress = self.library.progress.clone();
        if progress.running.swap(true, Ordering::SeqCst) {
            return;
        }
        let folders = self.library.folders.clone();
        let index = self.library.index.clone();
        let size = self.session.book_text_size();
        let ctx = self.ctx.clone();
        let spawned = std::thread::Builder::new().name("library index".into()).spawn(move || {
            let mut lib = Library::open(&dir);
            let found = pdfcraft_engine::library::scan(&folders);
            let todo = lib.plan(&found);
            if let Ok(mut shown) = index.lock() {
                *shown = lib.clone();
            }
            progress.total.store(todo.len(), Ordering::SeqCst);
            progress.done.store(0, Ordering::SeqCst);
            for (n, path) in todo.iter().enumerate() {
                lib.index(path, size);
                progress.done.store(n + 1, Ordering::SeqCst);
                // Shown as it grows, and saved now and then so a quit keeps the work done.
                if n % 8 == 7 || n + 1 == todo.len() {
                    let _ = lib.save();
                    if let Ok(mut shown) = index.lock() {
                        *shown = lib.clone();
                    }
                    if let Some(ctx) = &ctx {
                        ctx.request_repaint();
                    }
                }
            }
            let _ = lib.save();
            if let Ok(mut shown) = index.lock() {
                *shown = lib;
            }
            progress.running.store(false, Ordering::SeqCst);
            if let Some(ctx) = &ctx {
                ctx.request_repaint();
            }
        });
        if spawned.is_err() {
            self.library.progress.running.store(false, Ordering::SeqCst);
            self.notify_tr("The library couldn't be read: no thread could be started.");
        }
    }

    /// Adds a folder to the library and indexes it.
    pub(crate) fn add_library_folder(&mut self, folder: PathBuf) {
        if !self.library.folders.contains(&folder) {
            self.library.folders.push(folder);
            self.library.folders.sort();
        }
        self.library.hits = None;
        self.update_library();
    }

    /// Takes a folder out of the library; its documents leave the index at the next update.
    pub(crate) fn remove_library_folder(&mut self, folder: &Path) {
        self.library.folders.retain(|f| f != folder);
        self.library.hits = None;
        self.update_library();
    }

    /// Searches the library's text for `query` (kept as the last search).
    pub(crate) fn search_library(&mut self, query: &str) {
        let hits = self.library.index.lock().map(|lib| lib.search(query, 500)).unwrap_or_default();
        self.library.hits = Some((query.to_string(), hits));
    }

    /// Opens a library document, at `page` (from 0) when a search found it there.
    pub(crate) fn open_from_library(&mut self, path: &Path, page: Option<usize>) {
        let mut target = path.to_string_lossy().into_owned();
        if let Some(page) = page {
            target.push_str(&format!("#page={}", page + 1));
        }
        self.dialog = None;
        let _ = self.open_path(&target);
    }

    /// The cover of `path`, loaded from the index on first use.
    pub(crate) fn library_cover(&mut self, ctx: &egui::Context, path: &Path) -> Option<egui::TextureHandle> {
        if let Some(c) = self.library.covers.get(path) {
            return match c {
                Cover::Shown(t) => Some(t.clone()),
                Cover::Missing => None,
            };
        }
        let file = self.library.index.lock().ok()?.cover_path(path);
        let image = std::fs::read(&file).ok().and_then(|bytes| craft_image_codecs::decode(&bytes).ok());
        let cover = match image {
            Some(img) => {
                let (w, h) = img.dimensions();
                let pixels = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &img.to_rgba8());
                Cover::Shown(ctx.load_texture(format!("library-cover-{}", path.display()), pixels, egui::TextureOptions::LINEAR))
            }
            // Not indexed yet: asked again once the index has it.
            None if self.library.progress.running.load(Ordering::SeqCst) => return None,
            None => Cover::Missing,
        };
        let shown = if let Cover::Shown(t) = &cover { Some(t.clone()) } else { None };
        self.library.covers.insert(path.to_path_buf(), cover);
        shown
    }
}
