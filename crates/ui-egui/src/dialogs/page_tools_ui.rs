//! Pages ▸ Remove white margins, Resize pages, Merge front and back scans, Delete blank pages,
//! Find duplicate pages and Split several files.
//!
//! The tools that look at what pages show draw them small in the background
//! ([`pdfcraft_engine::page_scan`]) and keep the result for the document's current state, so
//! changing a setting (how much ink still counts as blank) doesn't draw the pages again.

use std::collections::BTreeSet;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

use egui::{Align, Layout};
use pdfcraft_engine::page_scan::{self, PageLook, Scanner};
use pdfcraft_engine::{DocId, Edit, ResizeFit};

use crate::theme::{self, Tokens};
use crate::{PdfCraftApp, widgets};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageTool {
    TrimMargins,
    Resize,
    Interleave,
    DeleteBlank,
    Duplicates,
    SplitFiles,
}

/// How much ink still counts as a blank page: (label, share of the page).
const TOLERANCES: [(&str, f64); 3] =
    [("Only empty pages", 0.0), ("Allow a scanner's specks", page_scan::BLANK_TOLERANCE), ("Also nearly empty pages", 0.002)];

#[derive(Clone, Debug, PartialEq, Eq)]
struct ScanKey {
    doc: DocId,
    generation: u64,
    pages: Vec<usize>,
}

struct ScanJob {
    key: ScanKey,
    receiver: mpsc::Receiver<Result<PageLook, String>>,
    cancel: Arc<AtomicBool>,
    got: Vec<PageLook>,
}

impl Drop for ScanJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Split several files: how to split each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesRule {
    Pages,
    Bookmarks,
    Blank,
}

/// Named files: each part's file name and bytes.
type Named = Vec<(String, Arc<Vec<u8>>)>;

struct SplitFilesJob {
    receiver: mpsc::Receiver<Result<Named, String>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for SplitFilesJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub(crate) struct PageToolsState {
    pub margin: f64,
    pub selected_only: bool,
    /// Resize: index into the paper list (Print's), or `None` for the custom size below.
    pub paper: Option<usize>,
    pub custom: (f64, f64),
    pub fit_scale: bool,
    pub match_orientation: bool,
    /// Merge front and back scans: the backs' file (name, bytes, pages); `None` for the
    /// document's own second half.
    pub backs: Option<(String, Arc<Vec<u8>>)>,
    pub backs_from_file: bool,
    /// The first page of the backs (1-based); 0 until the dialog sets it to the second half.
    pub backs_from: usize,
    pub reverse_backs: bool,
    pub tolerance: usize,
    /// Pages the user took out of what Delete would remove.
    pub spared: BTreeSet<usize>,
    pub files: Vec<(String, Arc<Vec<u8>>)>,
    pub files_rule: FilesRule,
    pub files_every: usize,
    scan: Option<ScanJob>,
    looks: Option<(ScanKey, Vec<PageLook>)>,
    scan_error: Option<String>,
    /// Remove white margins once the scan it started is done.
    trim_when_done: bool,
    split_files_job: Option<SplitFilesJob>,
}

impl Default for PageToolsState {
    fn default() -> Self {
        Self {
            margin: 6.0,
            selected_only: false,
            paper: pdfcraft_engine::print::PAPERS.iter().position(|(n, _)| *n == "A4"),
            custom: (595.28, 841.89),
            fit_scale: true,
            match_orientation: true,
            backs: None,
            backs_from_file: true,
            backs_from: 0,
            reverse_backs: true,
            tolerance: 1,
            spared: BTreeSet::new(),
            files: Vec::new(),
            files_rule: FilesRule::Pages,
            files_every: 1,
            scan: None,
            looks: None,
            scan_error: None,
            trim_when_done: false,
            split_files_job: None,
        }
    }
}

impl PageToolsState {
    /// Stop any background work when the dialog closes.
    pub(crate) fn close(&mut self) {
        self.scan = None;
        self.trim_when_done = false;
        self.split_files_job = None;
        self.spared.clear();
    }

    /// `None` when the looks for `key` are ready; otherwise starts or continues drawing them and
    /// returns how many of the pages are done.
    fn poll(&mut self, key: &ScanKey, scanner: impl FnOnce() -> Scanner, ctx: &egui::Context) -> Option<usize> {
        if self.looks.as_ref().is_some_and(|(k, _)| k == key) {
            return None;
        }
        if self.scan.as_ref().is_none_or(|j| j.key != *key) {
            self.scan_error = None;
            let (sender, receiver) = mpsc::channel();
            let cancel = Arc::new(AtomicBool::new(false));
            let stop = cancel.clone();
            let pages = key.pages.clone();
            let mut scanner = scanner();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                for p in pages {
                    if stop.load(Ordering::Relaxed) || sender.send(scanner.look(p)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
            self.scan = Some(ScanJob { key: key.clone(), receiver, cancel, got: Vec::new() });
        }
        let job = self.scan.as_mut()?;
        loop {
            match job.receiver.try_recv() {
                Ok(Ok(look)) => job.got.push(look),
                Ok(Err(e)) => {
                    self.scan_error = Some(e);
                    self.scan = None;
                    return Some(0);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if job.got.len() < job.key.pages.len() {
                        self.scan_error = Some(tl!("Looking at the pages stopped unexpectedly.").into());
                        self.scan = None;
                        return Some(0);
                    }
                    break;
                }
            }
        }
        if job.got.len() < job.key.pages.len() {
            return Some(job.got.len());
        }
        let done = self.scan.take().map(|mut j| std::mem::take(&mut j.got)).unwrap_or_default();
        self.looks = Some((key.clone(), done));
        None
    }
}

/// The dialog. Returns `true` when it should close.
pub(crate) fn body(ui: &mut egui::Ui, app: &mut PdfCraftApp, tool: PageTool) -> bool {
    let title = match tool {
        PageTool::TrimMargins => tl!("Remove white margins"),
        PageTool::Resize => tl!("Resize pages"),
        PageTool::Interleave => tl!("Merge front and back scans"),
        PageTool::DeleteBlank => tl!("Delete blank pages"),
        PageTool::Duplicates => tl!("Find duplicate pages"),
        PageTool::SplitFiles => tl!("Split several files"),
    };
    ui.label(egui::RichText::new(title).font(theme::semibold(18.0)));
    ui.add_space(8.0);
    if tool == PageTool::SplitFiles {
        return split_files(ui, app);
    }
    let Some((vi, id)) = app.active_ids() else { return true };
    let close = match tool {
        PageTool::TrimMargins => trim_margins(ui, app, vi, id),
        PageTool::Resize => resize(ui, app, vi, id),
        PageTool::Interleave => interleave(ui, app, id),
        PageTool::DeleteBlank => delete_blank(ui, app, id),
        PageTool::Duplicates => duplicates(ui, app, id),
        PageTool::SplitFiles => true,
    };
    if close {
        app.page_tools.close();
    }
    close
}

fn buttons(ui: &mut egui::Ui, ok: &str, enabled: bool) -> (bool, bool) {
    ui.add_space(12.0);
    let (mut go, mut cancel) = (false, false);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            go = ui.add_enabled_ui(enabled, |ui| widgets::pill_button(ui, ok, true)).inner.clicked();
            cancel = widgets::pill_button(ui, tl!("Cancel"), false).clicked();
        });
    });
    (go, cancel)
}

fn muted(ui: &mut egui::Ui, text: impl Into<String>) {
    let t = Tokens::get(ui.ctx());
    ui.label(egui::RichText::new(text.into()).color(t.text_muted));
}

/// "All pages" or "Selected pages (n)", and the pages that means.
fn which_pages(ui: &mut egui::Ui, app: &mut PdfCraftApp, vi: usize, id: DocId) -> Vec<usize> {
    let n = app.session.get(id).map_or(0, |d| d.info.pages.len());
    let selected: Vec<usize> = app.views[vi].selected.iter().copied().filter(|p| *p < n).collect();
    if selected.is_empty() {
        app.page_tools.selected_only = false;
    }
    widgets::radio_value(ui, &mut app.page_tools.selected_only, false, tl!("All pages"));
    ui.add_enabled_ui(!selected.is_empty(), |ui| {
        widgets::radio_value(
            ui,
            &mut app.page_tools.selected_only,
            true,
            crate::i18n::fmt(tl!("Selected pages ({n})"), &[("n", &selected.len().to_string())]),
        )
    });
    if app.page_tools.selected_only { selected } else { (0..n).collect() }
}

fn key(app: &PdfCraftApp, id: DocId, pages: Vec<usize>) -> Option<ScanKey> {
    let doc = app.session.get(id)?;
    Some(ScanKey { doc: id, generation: doc.edit_generation(), pages })
}

/// A progress line while pages are drawn; `None` once they are ready.
fn scanned(ui: &mut egui::Ui, app: &mut PdfCraftApp, id: DocId, pages: Vec<usize>) -> Option<Vec<PageLook>> {
    let key = key(app, id, pages)?;
    let total = key.pages.len();
    let ctx = ui.ctx().clone();
    let doc = app.session.get(id)?;
    // Made only when a scan starts: making one reads the whole document.
    if let Some(done) = app.page_tools.poll(&key, || Scanner::new(doc), &ctx) {
        if let Some(e) = &app.page_tools.scan_error {
            ui.label(crate::i18n::fmt(tl!("Couldn't look at the pages: {e}"), &[("e", e)]));
        } else {
            ui.add(egui::ProgressBar::new(done as f32 / total.max(1) as f32).show_percentage());
            muted(
                ui,
                crate::i18n::fmt(tl!("Looking at page {n} of {total}…"), &[("n", &(done + 1).min(total).to_string()), ("total", &total.to_string())]),
            );
        }
        return None;
    }
    app.page_tools.looks.as_ref().map(|(_, l)| l.clone())
}

/// Split document ▸ At blank pages: the pages of each part, once the pages are looked at.
pub(crate) fn blank_parts(ui: &mut egui::Ui, app: &mut PdfCraftApp, id: DocId) -> Option<Vec<Vec<usize>>> {
    let n = app.session.get(id).map_or(0, |d| d.info.pages.len());
    let looks = scanned(ui, app, id, (0..n).collect())?;
    let (starts, blank) = page_scan::blank_page_splits(&looks, page_scan::BLANK_TOLERANCE);
    Some(
        pdfcraft_engine::split_ranges(n, &pdfcraft_engine::SplitBy::Before(starts))
            .into_iter()
            .map(|r| r.filter(|p| !blank.contains(p)).collect::<Vec<usize>>())
            .filter(|p| !p.is_empty())
            .collect(),
    )
}

fn trim_margins(ui: &mut egui::Ui, app: &mut PdfCraftApp, vi: usize, id: DocId) -> bool {
    let pages = which_pages(ui, app, vi, id);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let label = ui.label(tl!("Keep a margin of"));
        ui.add(egui::DragValue::new(&mut app.page_tools.margin).range(0.0..=144.0).speed(0.5).suffix(" pt")).labelled_by(label.id);
    });
    muted(ui, tl!("Each page is cropped to what it shows. Nothing is deleted: Set page boxes brings the margins back."));
    if app.page_tools.trim_when_done {
        ui.add_space(6.0);
        if let Some(looks) = scanned(ui, app, id, pages.clone()) {
            let crops = page_scan::margin_crops(&looks, app.page_tools.margin);
            app.page_tools.trim_when_done = false;
            if crops.is_empty() {
                app.notify_tr("The pages show nothing to crop to");
            } else {
                let n = crops.len();
                app.apply_edit(Edit::CropPagesTo { crops });
                app.notify_fmt("Removed the white margins of {n} pages", &[("n", &n.to_string())]);
            }
            return true;
        }
    }
    let (go, cancel) = buttons(ui, tl!("Remove margins"), !pages.is_empty() && !app.page_tools.trim_when_done);
    if go {
        app.page_tools.trim_when_done = true;
    }
    cancel
}

fn resize(ui: &mut egui::Ui, app: &mut PdfCraftApp, vi: usize, id: DocId) -> bool {
    let pages = which_pages(ui, app, vi, id);
    let units = app.units;
    let current = app.session.get(id).and_then(|d| d.info.pages.get(app.views[vi].current)).map(|p| (f64::from(p.width), f64::from(p.height)));
    let s = &mut app.page_tools;
    ui.add_space(6.0);
    let papers = pdfcraft_engine::print::PAPERS;
    let shown = match s.paper.and_then(|i| papers.get(i)) {
        Some((name, _)) => (*name).to_string(),
        None => tl!("Custom size").to_string(),
    };
    ui.horizontal(|ui| {
        let label = ui.label(tl!("New size"));
        craft_ui::ComboBox::from_id_salt("resize-paper")
            .selected_text(shown)
            .width(220.0)
            .show_ui(ui, |ui| {
                for (i, (name, (w, h))) in papers.iter().enumerate() {
                    ui.selectable_value(&mut s.paper, Some(i), format!("{name}  ·  {}", units.size(*w, *h)));
                }
                ui.selectable_value(&mut s.paper, None, tl!("Custom size"));
            })
            .response
            .labelled_by(label.id);
    });
    if s.paper.is_none() {
        ui.horizontal(|ui| {
            let per = units.per_point();
            let (mut w, mut h) = (s.custom.0 * per, s.custom.1 * per);
            let wl = ui.label(tl!("Width"));
            ui.add(egui::DragValue::new(&mut w).speed(units.speed()).max_decimals(units.decimals()).suffix(format!(" {}", units.label())))
                .labelled_by(wl.id);
            let hl = ui.label(tl!("Height"));
            ui.add(egui::DragValue::new(&mut h).speed(units.speed()).max_decimals(units.decimals()).suffix(format!(" {}", units.label())))
                .labelled_by(hl.id);
            s.custom = ((w / per).clamp(3.0, 14_400.0), (h / per).clamp(3.0, 14_400.0));
            if let Some((cw, ch)) = current
                && ui.button(tl!("Use the current page's size")).clicked()
            {
                s.custom = (cw, ch);
            }
        });
    }
    ui.add_space(6.0);
    widgets::radio_value(ui, &mut s.fit_scale, true, tl!("Scale the content to fit, keeping its proportions"));
    widgets::radio_value(ui, &mut s.fit_scale, false, tl!("Keep the content's size and centre it"));
    ui.add(widgets::checkbox(&mut s.match_orientation, tl!("Turn the size for landscape pages")));
    muted(ui, tl!("Comments, links and bookmarks move with the content."));
    let size = s.paper.and_then(|i| papers.get(i)).map_or(s.custom, |(_, size)| *size);
    let edit = Edit::ResizePages {
        pages: pages.clone(),
        width: size.0,
        height: size.1,
        fit: if s.fit_scale { ResizeFit::Scale } else { ResizeFit::Center },
        match_orientation: s.match_orientation,
    };
    let (go, cancel) = buttons(ui, tl!("Resize"), !pages.is_empty());
    if go {
        app.apply_edit(edit);
    }
    go || cancel
}

fn interleave(ui: &mut egui::Ui, app: &mut PdfCraftApp, id: DocId) -> bool {
    let n = app.session.get(id).map_or(0, |d| d.info.pages.len());
    let s = &mut app.page_tools;
    widgets::radio_value(ui, &mut s.backs_from_file, true, tl!("The backs are in another file"));
    let mut pick = false;
    ui.add_enabled_ui(s.backs_from_file, |ui| {
        ui.horizontal(|ui| {
            ui.add_space(24.0);
            pick = ui.button(tl!("Choose file…")).clicked();
            match &s.backs {
                Some((name, _)) => ui.label(name.as_str()),
                None => ui.label(egui::RichText::new(tl!("No file chosen")).color(Tokens::get(ui.ctx()).text_muted)),
            };
        });
    });
    widgets::radio_value(ui, &mut s.backs_from_file, false, tl!("The backs follow the fronts in this document"));
    ui.add_enabled_ui(!s.backs_from_file && n >= 2, |ui| {
        ui.horizontal(|ui| {
            ui.add_space(24.0);
            let label = ui.label(tl!("The backs start at page"));
            if s.backs_from < 2 || s.backs_from > n.max(2) {
                s.backs_from = n.div_ceil(2) + 1;
            }
            ui.add(egui::DragValue::new(&mut s.backs_from).range(2..=n.max(2))).labelled_by(label.id);
        });
    });
    ui.add_space(6.0);
    ui.add(widgets::checkbox(&mut s.reverse_backs, tl!("The backs were scanned last page first (the stack was turned over)")));
    muted(ui, tl!("The pages are put in reading order: front 1, back 1, front 2, back 2…"));
    let ready = if s.backs_from_file { s.backs.is_some() } else { n >= 2 };
    let (go, cancel) = buttons(ui, tl!("Merge"), ready);
    if pick {
        app.pick_files(crate::FilePurpose::InterleaveBacks, false);
    }
    if go {
        let s = &app.page_tools;
        let edit = Edit::InterleavePages {
            backs: if s.backs_from_file { s.backs.clone() } else { None },
            backs_at: s.backs_from.saturating_sub(1),
            reverse_backs: s.reverse_backs,
        };
        app.apply_edit(edit);
    }
    go || cancel
}

/// Page numbers as a person counts them: "3, 7 and 12".
fn page_list(pages: &[usize]) -> String {
    pages.iter().map(|p| (p + 1).to_string()).collect::<Vec<_>>().join(", ")
}

/// Toggle buttons for `pages`; those in `spared` are off.
fn page_chips(ui: &mut egui::Ui, pages: &[usize], spared: &mut BTreeSet<usize>) {
    egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            for &p in pages {
                let mut on = !spared.contains(&p);
                if ui.toggle_value(&mut on, crate::i18n::fmt(tl!("Page {n}"), &[("n", &(p + 1).to_string())])).changed() {
                    if on {
                        spared.remove(&p);
                    } else {
                        spared.insert(p);
                    }
                }
            }
        });
    });
}

fn delete_blank(ui: &mut egui::Ui, app: &mut PdfCraftApp, id: DocId) -> bool {
    let n = app.session.get(id).map_or(0, |d| d.info.pages.len());
    ui.horizontal(|ui| {
        let label = ui.label(tl!("Count as blank"));
        craft_ui::ComboBox::from_id_salt("blank-tolerance")
            .selected_text(tl!(TOLERANCES[app.page_tools.tolerance.min(2)].0))
            .show_ui(ui, |ui| {
                for (i, (name, _)) in TOLERANCES.iter().enumerate() {
                    ui.selectable_value(&mut app.page_tools.tolerance, i, tl!(name));
                }
            })
            .response
            .labelled_by(label.id);
    });
    ui.add_space(6.0);
    let tolerance = TOLERANCES[app.page_tools.tolerance.min(2)].1;
    let Some(looks) = scanned(ui, app, id, (0..n).collect()) else {
        return buttons(ui, tl!("Delete"), false).1;
    };
    let blank: Vec<usize> = looks.iter().filter(|l| page_scan::is_blank(l, tolerance)).map(|l| l.page).collect();
    let mut chosen: Vec<usize> = Vec::new();
    if blank.is_empty() {
        muted(ui, tl!("No blank pages found."));
    } else {
        muted(ui, tl!("These pages are blank. Click a page to keep it."));
        page_chips(ui, &blank, &mut app.page_tools.spared);
        chosen = blank.iter().copied().filter(|p| !app.page_tools.spared.contains(p)).collect();
    }
    let all = !chosen.is_empty() && chosen.len() >= n;
    if all {
        muted(ui, tl!("Every page is blank: a document must keep at least one page."));
    }
    let label = crate::i18n::fmt(tl!("Delete {n} pages"), &[("n", &chosen.len().to_string())]);
    let (go, cancel) = buttons(ui, &label, !chosen.is_empty() && !all);
    if go {
        app.apply_edit(Edit::DeletePages { pages: chosen });
    }
    go || cancel
}

fn duplicates(ui: &mut egui::Ui, app: &mut PdfCraftApp, id: DocId) -> bool {
    let n = app.session.get(id).map_or(0, |d| d.info.pages.len());
    let Some(looks) = scanned(ui, app, id, (0..n).collect()) else {
        return buttons(ui, tl!("Delete"), false).1;
    };
    let groups = page_scan::duplicate_groups(&looks, page_scan::BLANK_TOLERANCE);
    let mut extra: Vec<usize> = Vec::new();
    if groups.is_empty() {
        muted(ui, tl!("No two pages look the same."));
    } else {
        muted(ui, tl!("These pages look the same. The first of each stays; click a copy to keep it too."));
        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
            for g in &groups {
                ui.horizontal_wrapped(|ui| {
                    ui.label(crate::i18n::fmt(tl!("Page {n}:"), &[("n", &(g[0] + 1).to_string())]));
                    let copies: Vec<usize> = g[1..].to_vec();
                    page_chips(ui, &copies, &mut app.page_tools.spared);
                });
            }
        });
        extra = groups.iter().flat_map(|g| g[1..].iter().copied()).filter(|p| !app.page_tools.spared.contains(p)).collect();
        if !extra.is_empty() {
            muted(ui, crate::i18n::fmt(tl!("Pages to delete: {pages}"), &[("pages", &page_list(&extra))]));
        }
    }
    let label = crate::i18n::fmt(tl!("Delete {n} pages"), &[("n", &extra.len().to_string())]);
    let (go, cancel) = buttons(ui, &label, !extra.is_empty());
    if go {
        app.apply_edit(Edit::DeletePages { pages: extra });
    }
    go || cancel
}

/// Split one file's bytes into named parts with `rule`, in a session of its own.
fn split_one(name: &str, bytes: Arc<Vec<u8>>, rule: FilesRule, every: usize, cancel: &AtomicBool) -> Result<Named, String> {
    let mut session = pdfcraft_engine::Session::new();
    let id = session.open(name, None, bytes, None).map_err(|e| format!("{name}: {e}"))?;
    let stem = crate::files::strip_pdf(name).to_string();
    let n = session.get(id).map_or(0, |d| d.info.pages.len());
    let mut titles: Vec<(usize, String)> = Vec::new();
    let parts: Vec<(usize, usize, Arc<Vec<u8>>)> = match rule {
        FilesRule::Pages => session.split(id, &pdfcraft_engine::SplitBy::PageCount(every.max(1))).map_err(|e| format!("{name}: {e}"))?,
        FilesRule::Bookmarks => {
            titles = session.bookmark_splits(id);
            if titles.is_empty() {
                return Err(format!("{name}: {}", tl!("it has no top-level bookmarks")));
            }
            let cuts = titles.iter().map(|t| t.0).collect();
            session.split(id, &pdfcraft_engine::SplitBy::Before(cuts)).map_err(|e| format!("{name}: {e}"))?
        }
        FilesRule::Blank => {
            let mut scanner = Scanner::new(session.get(id).ok_or_else(|| name.to_string())?);
            let mut looks = Vec::with_capacity(n);
            for p in 0..n {
                if cancel.load(Ordering::Relaxed) {
                    return Err(String::new());
                }
                looks.push(scanner.look(p).map_err(|e| format!("{name}: {e}"))?);
            }
            let (starts, blank) = page_scan::blank_page_splits(&looks, page_scan::BLANK_TOLERANCE);
            let mut parts = Vec::new();
            for range in pdfcraft_engine::split_ranges(n, &pdfcraft_engine::SplitBy::Before(starts)) {
                let pages: Vec<usize> = range.filter(|p| !blank.contains(p)).collect();
                if let (Some(first), Some(last)) = (pages.first(), pages.last()) {
                    parts.push((first + 1, last + 1, session.extract(id, &pages).map_err(|e| format!("{name}: {e}"))?));
                }
            }
            parts
        }
    };
    let safe = |t: &str| t.chars().map(|c| if c.is_alphanumeric() || " -_.,()".contains(c) { c } else { '_' }).collect::<String>();
    Ok(parts
        .into_iter()
        .map(|(a, b, bytes)| {
            let name = match titles.iter().find(|(p, _)| *p + 1 == a) {
                Some((_, t)) => format!("{stem} - {}.pdf", safe(t)),
                None if a == b => format!("{stem} (page {a}).pdf"),
                None => format!("{stem} (pages {a}-{b}).pdf"),
            };
            (name, bytes)
        })
        .collect())
}

fn split_files(ui: &mut egui::Ui, app: &mut PdfCraftApp) -> bool {
    // A finished run writes its files and closes the dialog.
    if let Some(job) = &app.page_tools.split_files_job {
        match job.receiver.try_recv() {
            Ok(Ok(named)) => {
                app.page_tools.split_files_job = None;
                app.write_files_unique(named, "Choose a folder for the split files");
                app.page_tools.files.clear();
                return true;
            }
            Ok(Err(e)) => {
                app.page_tools.split_files_job = None;
                app.notify_fmt("Couldn't split: {e}", &[("e", &e)]);
            }
            Err(mpsc::TryRecvError::Empty) => {
                ui.add(egui::ProgressBar::new(0.0).animate(true));
                muted(ui, tl!("Splitting…"));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                return buttons(ui, tl!("Split"), false).1;
            }
            Err(mpsc::TryRecvError::Disconnected) => app.page_tools.split_files_job = None,
        }
    }
    let s = &mut app.page_tools;
    let mut remove = None;
    egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
        for (i, (name, _)) in s.files.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(name.as_str());
                if ui.small_button("×").on_hover_text(tl!("Remove")).clicked() {
                    remove = Some(i);
                }
            });
        }
    });
    if let Some(i) = remove {
        s.files.remove(i);
    }
    let add = ui.button(tl!("Add files…")).clicked();
    ui.add_space(6.0);
    widgets::radio_value(ui, &mut s.files_rule, FilesRule::Pages, tl!("Number of pages"));
    ui.add_enabled_ui(s.files_rule == FilesRule::Pages, |ui| {
        ui.horizontal(|ui| {
            ui.add_space(24.0);
            let label = ui.label(tl!("Pages per file"));
            ui.add(egui::DragValue::new(&mut s.files_every).range(1..=100_000)).labelled_by(label.id);
        });
    });
    widgets::radio_value(ui, &mut s.files_rule, FilesRule::Bookmarks, tl!("Top-level bookmarks (parts named after them)"));
    widgets::radio_value(ui, &mut s.files_rule, FilesRule::Blank, tl!("At blank pages (the blank pages are left out)"));
    muted(ui, tl!("A file already in the folder is never replaced: the part gets a number instead."));
    let (go, cancel) = buttons(ui, tl!("Split"), !s.files.is_empty());
    if add {
        app.pick_files(crate::FilePurpose::SplitFiles, true);
    }
    if go {
        let files = app.page_tools.files.clone();
        let (rule, every) = (app.page_tools.files_rule, app.page_tools.files_every);
        let (sender, receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let ctx = ui.ctx().clone();
        std::thread::spawn(move || {
            let mut named = Vec::new();
            for (name, bytes) in files {
                match split_one(&name, bytes, rule, every, &stop) {
                    Ok(parts) => named.extend(parts),
                    Err(e) => {
                        let _ = sender.send(Err(e));
                        ctx.request_repaint();
                        return;
                    }
                }
            }
            let _ = sender.send(Ok(named));
            ctx.request_repaint();
        });
        app.page_tools.split_files_job = Some(SplitFilesJob { receiver, cancel });
        return false;
    }
    if cancel {
        app.page_tools.close();
        app.page_tools.files.clear();
    }
    cancel
}
