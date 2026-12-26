/// Files delivered asynchronously: (name, bytes).
pub type Inbox = std::sync::Arc<std::sync::Mutex<Vec<(String, Vec<u8>)>>>;

/// Files that failed to arrive asynchronously (a browser `?file=` URL that couldn't be fetched):
/// `(name, error)`, reported to the user on the next frame (#173).
pub type FailedInbox = std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>;

/// A request the operating system sends the running app, outside its window: on macOS, Finder
/// double-clicks, Open With and drops on the Dock icon arrive as Apple events, not arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OsEvent {
    /// Open these files.
    Open(Vec<String>),
    /// Add these files to Combine files and show it (`pdfcraft --combine`, File Explorer's
    /// "Combine files in PdfCraft", #585).
    Combine(Vec<String>),
    /// Quit (the Dock's Quit, logging out), asking about unsaved changes first.
    Quit,
}

/// Returns the [`OsEvent`]s that arrived since it was last called (set by the desktop app).
pub type OsEventsFn = Box<dyn FnMut() -> Vec<OsEvent>>;

/// Hands a saved PDF to the page embedding PdfCraft (web): `(name, bytes, save_as)`. `save_as`
/// is `true` for Save As. Set by the web app when a host page (such as a Nextcloud app) asked
/// for saves; without it the browser downloads the file.
pub type HostSaveFn = Box<dyn Fn(&str, &[u8], bool) -> Result<(), String>>;

/// A saved document to move to another window: the tab dragged out of the window, or moved by the
/// tab menu's Move to New Window.
pub struct DetachedTab {
    /// The file, as the tab opened it.
    pub path: String,
    /// The page the tab was on, from 1.
    pub page: usize,
    /// Where on screen the tab was let go, in points: a PdfCraft window there takes it, or else
    /// the new window's tab strip goes there.
    pub at: Option<egui::Pos2>,
}

/// Where a [`DetachedTab`] went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabDestination {
    /// A new window, of its own.
    NewWindow,
    /// The PdfCraft window it was let go over.
    OtherWindow,
}

/// Moves a [`DetachedTab`] to the PdfCraft window it was let go over, or to a new one (set by the
/// desktop app); without it, tabs stay in their window.
pub type NewWindowFn = Box<dyn Fn(&DetachedTab) -> Result<TabDestination, String>>;

/// Told every frame where the window's content area is on screen (points), and whether it has
/// focus and is minimized, so other PdfCraft windows can hand it tabs let go over it.
pub type WindowPlaceFn = Box<dyn FnMut(Option<egui::Rect>, bool, bool)>;

/// The displays connected now, in the order `egui::ViewportBuilder::with_monitor` counts them,
/// each as its area in the desktop's logical points (set by the desktop app where it can tell),
/// so the presenter screen can put the slides on the display the app's window isn't on.
pub type DisplaysFn = Box<dyn Fn() -> Vec<egui::Rect>>;

/// Told every frame whether any tab has unsaved work, or an OCR review is not yet accepted or
/// rejected, so a host page can warn before leaving.
pub type HostDirtyFn = Box<dyn FnMut(bool)>;
