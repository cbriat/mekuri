//! View ▸ Presenter screen (⇧⌘L): the slides full screen in a window of their own, on the display
//! the app's window isn't on when there is one, and in the app's window the presenter's console:
//! the current slide, the next one, the speaker notes and the timers.
//!
//! The slides window draws the document as full screen does ([`canvas::document_area`] on a view in
//! its presentation display), so page transitions, display times and links play there as they do
//! in full screen. The console draws the rasters that view already has: the current page's, and
//! the next one's, which single-page display renders ahead. A page twice as wide as a slide, with
//! notes on one half (LaTeX Beamer's notes on a second screen), shows its slide half to the
//! audience and its notes half in the console.
//!
//! Speaker notes are plain text kept beside the PDF ([`crate::persist::notes`]), and so are a
//! rehearsal's timings ([`rehearsal`]). The presenter points, draws and zooms on the slides from
//! the console ([`aids`]).

pub mod aids;
pub mod rehearsal;

use std::path::Path;

use egui::{Color32, CornerRadius, Key, Modifiers, Pos2, Rect, Sense, UiBuilder, pos2, vec2};

use crate::canvas::{self, PageLayout};
use crate::persist::notes::{SpeakerNotes, notes_path};
use crate::theme::{self, Tokens};
use crate::{DocId, PdfCraftApp, QuickTool};
use aids::{Aid, Aids};
use rehearsal::{Recording, Rehearsal, rehearsal_path};

/// A page at least this many times as wide as it is tall holds a slide and its notes side by side:
/// wider than any slide format (16:9 is 1.78), narrower than two 4:3 slides side by side (2.67).
const NOTES_PAGE_ASPECT: f32 = 2.2;

/// The slides window's size where the app can't open windows of its own (tests).
const EMBEDDED: [f32; 2] = [480.0, 270.0];

/// Typed notes are written this many seconds after the last key.
const SAVE_AFTER: f64 = 1.0;

/// What the audience sees in place of the slide.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cover {
    #[default]
    None,
    Black,
    White,
}

/// Which half of each page holds notes rather than the slide.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NotesHalf {
    /// The right half of pages wider than any slide ([`NOTES_PAGE_ASPECT`]).
    #[default]
    Auto,
    Neither,
    Right,
    Left,
}

/// A half of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl NotesHalf {
    /// The half that holds notes on a page this wide and tall, if one does.
    pub fn resolve(self, width: f32, height: f32) -> Option<Side> {
        match self {
            Self::Auto => (width >= NOTES_PAGE_ASPECT * height.max(1.0)).then_some(Side::Right),
            Self::Neither => None,
            Self::Right => Some(Side::Right),
            Self::Left => Some(Side::Left),
        }
    }
}

/// The presenter screen's settings, kept from one talk to the next while the app runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// The notes' text size, in points.
    pub notes_size: f32,
    /// The talk's length, for the time left; 0 for none.
    pub talk_minutes: u32,
    /// The time left shows a warning from this many minutes before the end; 0 for none.
    pub warn_minutes: u32,
    pub notes_half: NotesHalf,
}

impl Default for Settings {
    fn default() -> Self {
        Self { notes_size: 20.0, talk_minutes: 0, warn_minutes: 2, notes_half: NotesHalf::Auto }
    }
}

/// The presenter screen while it is on.
pub struct Presenter {
    /// The document presented.
    pub doc: DocId,
    /// Seconds the talk ran before `running_since`.
    run_before: f64,
    /// When the timer last started (egui's time), `None` while it is paused.
    running_since: Option<f64>,
    /// The page shown, and since when.
    slide: usize,
    slide_since: f64,
    pub cover: Cover,
    pub notes: SpeakerNotes,
    /// The grid of every slide, to go to one, is open.
    pub grid: bool,
    /// Digits typed to go to a slide (Enter goes).
    pub typed: String,
    /// The display the slides fill (`with_monitor`), where the displays are known.
    pub display: Option<usize>,
    /// The display Swap displays moved this window to, until it is moved again.
    pub console_display: Option<usize>,
    /// Where the console drew the slides last frame, and the notes within: the wheel turns the
    /// slides over the one and scrolls the other.
    wheel_areas: Option<(Rect, Option<Rect>)>,
    /// The slides window fills its display. Where the displays aren't known it opens as a window,
    /// to be moved to the projector, and the presenter makes it fill that display.
    pub full_screen: bool,
    /// The tool and the full-screen fill preference from before, given back at the end.
    tool: QuickTool,
    fill: bool,
    /// When notes were last typed, while they wait to be written.
    edited_at: Option<f64>,
    /// When the notes file was last looked at for changes made in an editor.
    checked_at: f64,
    /// This frame's time.
    now: f64,
    /// Last frame's time, for counting a rehearsal.
    last_tick: f64,
    /// Asked to end this frame.
    end: bool,
    /// The laser pointer, pen and zoom.
    pub aids: Aids,
    /// The timings of the last rehearsal of this talk.
    pub rehearsed: Rehearsal,
    /// The time counted on each slide while rehearsing.
    pub recording: Option<Recording>,
}

impl Presenter {
    /// Seconds since the talk started, without the pauses.
    pub fn elapsed(&self) -> f64 {
        self.run_before + self.running_since.map_or(0.0, |since| (self.now - since).max(0.0))
    }

    /// Seconds on the current slide.
    pub fn slide_elapsed(&self) -> f64 {
        (self.now - self.slide_since).max(0.0)
    }

    pub fn paused(&self) -> bool {
        self.running_since.is_none()
    }

    /// Pause the talk's timer, or start it again.
    pub fn toggle_pause(&mut self) {
        match self.running_since.take() {
            Some(since) => self.run_before += (self.now - since).max(0.0),
            None => self.running_since = Some(self.now),
        }
    }

    /// Start the talk's timer again from zero (running, unless it was paused).
    pub fn reset_timer(&mut self) {
        self.run_before = 0.0;
        if self.running_since.is_some() {
            self.running_since = Some(self.now);
        }
        self.slide_since = self.now;
    }

    fn toggle_cover(&mut self, cover: Cover) {
        self.cover = if self.cover == cover { Cover::None } else { cover };
    }

    /// Starts rehearsing (the timer from zero, each slide's time counted), or stops and keeps
    /// the timings. Returns what to tell the presenter when it stopped.
    pub fn toggle_rehearsal(&mut self) -> Option<Result<f64, String>> {
        match self.recording.take() {
            Some(rec) => {
                let total: f64 = rec.seconds.values().sum();
                Some(self.rehearsed.replace(rec.seconds).map(|()| total))
            }
            None => {
                self.recording = Some(Recording::default());
                self.reset_timer();
                if self.paused() {
                    self.toggle_pause();
                }
                None
            }
        }
    }
}

/// The display to show the slides on: the first one that isn't where the console's window is
/// (`console`, its centre in the displays' points). `None` with one display, or with mirrored
/// displays only (each the same area).
pub fn audience_display(displays: &[Rect], console: Pos2) -> Option<usize> {
    let own = displays.iter().position(|d| d.contains(console)).unwrap_or(0);
    let own_rect = *displays.get(own)?;
    displays.iter().enumerate().position(|(i, d)| i != own && *d != own_rect && !d.contains(console))
}

/// `h:mm:ss` from an hour, else `mm:ss`.
fn clock_text(seconds: f64) -> String {
    let s = seconds.max(0.0).floor() as u64;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
}

impl PdfCraftApp {
    /// View ▸ Presenter screen: on, from the current page of the active document, or off.
    pub fn toggle_presenter(&mut self) {
        if self.presenter.is_some() {
            self.stop_presenter();
        } else {
            self.start_presenter();
        }
    }

    /// Start presenting the active document: its view goes to full screen's one page at a time,
    /// the slides window opens on the other display, and the timer starts.
    pub fn start_presenter(&mut self) {
        if self.presenter.is_some() {
            return;
        }
        let Some((index, id)) = self.active_ids() else { return };
        if self.full_screen {
            match self.ctx.clone() {
                Some(ctx) => self.set_full_screen(&ctx, false),
                None => self.apply_full_screen(false),
            }
        }
        let path = self.session.get(id).and_then(|d| d.path.clone());
        let notes = path.as_ref().map_or_else(SpeakerNotes::default, |p| SpeakerNotes::open(notes_path(Path::new(p))));
        let rehearsed = path.as_ref().map_or_else(Rehearsal::default, |p| Rehearsal::open(rehearsal_path(Path::new(p))));
        let now = self.ctx.as_ref().map_or(0.0, |c| c.input(|i| i.time));
        let display = self.audience_display_now();
        let Some(view) = self.views.get_mut(index) else { return };
        let fill = view.full_screen_fill;
        view.full_screen_fill = true;
        view.enter_presentation();
        view.set_layout(PageLayout::Single);
        let slide = view.current;
        let tool = std::mem::replace(&mut self.quick_tool, QuickTool::Select);
        self.presenter = Some(Box::new(Presenter {
            doc: id,
            run_before: 0.0,
            running_since: Some(now),
            slide,
            slide_since: now,
            cover: Cover::None,
            notes,
            grid: false,
            typed: String::new(),
            display,
            console_display: None,
            wheel_areas: None,
            full_screen: display.is_some(),
            tool,
            fill,
            edited_at: None,
            checked_at: now,
            now,
            last_tick: now,
            end: false,
            aids: Aids::default(),
            rehearsed,
            recording: None,
        }));
    }

    /// End the presentation: the notes are written, the slides window closes and the document's
    /// display comes back, at the page reached.
    pub fn stop_presenter(&mut self) {
        let Some(mut p) = self.presenter.take() else { return };
        if p.recording.is_some() {
            let done = p.toggle_rehearsal();
            self.rehearsal_done(done);
        }
        if let Err(e) = p.notes.save() {
            self.notify_fmt("Couldn't save the speaker notes: {e}", &[("e", &e)]);
        }
        self.quick_tool = p.tool;
        if let Some(view) = self.views.iter_mut().find(|v| v.id == p.doc) {
            view.leave_presentation();
            view.full_screen_fill = p.fill;
        }
    }

    /// Tells the presenter a rehearsal's timings were kept, or why they couldn't be.
    fn rehearsal_done(&mut self, done: Option<Result<f64, String>>) {
        match done {
            Some(Ok(total)) => self.notify_fmt("Rehearsal timings kept: {total} in all", &[("total", &clock_text(total))]),
            Some(Err(e)) => self.notify_fmt("Couldn't save the rehearsal timings: {e}", &[("e", &e)]),
            None => {}
        }
    }

    /// The display for the slides, from the displays the desktop app reports and where this
    /// window is ([`audience_display`]).
    fn audience_display_now(&self) -> Option<usize> {
        let displays = (self.displays.as_ref()?)();
        audience_display(&displays, self.window_centre(&displays)?)
    }

    /// The centre of this window in the desktop's points; where it isn't known, the first
    /// display's.
    fn window_centre(&self, displays: &[Rect]) -> Option<Pos2> {
        let ctx = self.ctx.as_ref()?;
        let rect = ctx.input(|i| i.viewport().outer_rect.or(i.viewport().inner_rect));
        // egui's points times its zoom are the desktop's points.
        let zoom = ctx.zoom_factor();
        rect.map(|r| pos2(r.center().x * zoom, r.center().y * zoom)).or_else(|| displays.first().map(|d| d.center()))
    }

    /// Swap displays: the slides go to the display this window is on, and this window to the one
    /// they were on, filling it. For when the slides went to the laptop's screen and the console to
    /// the projector.
    pub fn swap_presenter_displays(&mut self) {
        let Some(displays) = self.displays.as_ref().map(|d| d()) else { return };
        if displays.len() < 2 {
            return;
        }
        let console = match self.presenter.as_ref().and_then(|p| p.console_display) {
            Some(d) => d,
            None => self.window_centre(&displays).and_then(|c| displays.iter().position(|d| d.contains(c))).unwrap_or(0),
        };
        let Some(p) = self.presenter.as_mut() else { return };
        let slides = p.display.filter(|&d| d != console && d < displays.len()).unwrap_or(if console == 0 { 1 } else { 0 });
        p.display = Some(console);
        p.console_display = Some(slides);
        p.full_screen = true;
        // This window, on the slides' former display: out of full screen first (a full-screen
        // window can't be moved), to its corner, then filling it.
        if let Some(ctx) = &self.ctx {
            let zoom = ctx.zoom_factor().max(0.1);
            let target = displays[slides];
            let corner = pos2((target.min.x + 40.0) / zoom, (target.min.y + 40.0) / zoom);
            let root = egui::ViewportId::ROOT;
            if ctx.input(|i| i.viewport().fullscreen == Some(true)) {
                ctx.send_viewport_cmd_to(root, egui::ViewportCommand::Fullscreen(false));
            }
            ctx.send_viewport_cmd_to(root, egui::ViewportCommand::Maximized(false));
            ctx.send_viewport_cmd_to(root, egui::ViewportCommand::OuterPosition(corner));
            ctx.send_viewport_cmd_to(root, egui::ViewportCommand::Maximized(true));
        }
    }
}

/// The presenter's keys, read in whichever window has the keyboard: → ↓ Space Page Down N go
/// forward, ← ↑ Page Up P Backspace back, Home and End to the ends, digits then Enter to a slide,
/// B and W black or white out the slides, G shows every slide, Esc closes one thing at a time and
/// then ends the presentation.
pub(crate) fn keys(app: &mut PdfCraftApp, ctx: &egui::Context) {
    if app.modal_open() || ctx.egui_wants_keyboard_input() {
        return;
    }
    let Some(p) = app.presenter.as_mut() else { return };
    let Some(view) = app.views.iter_mut().find(|v| v.id == p.doc) else { return };
    let take = |key: Key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    let digits = [Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
    for (n, key) in digits.into_iter().enumerate() {
        if take(key) {
            p.typed.push(char::from(b'0' + n as u8));
        }
    }
    if !p.typed.is_empty() {
        if take(Key::Enter) {
            let typed = std::mem::take(&mut p.typed);
            if let Some(doc) = app.session.get(p.doc) {
                let labels: Vec<String> = doc.info.pages.iter().map(|pg| pg.label.clone()).collect();
                view.go_to_typed(&typed, &labels);
            }
            p.grid = false;
        }
        if take(Key::Backspace) {
            p.typed.pop();
        }
    }
    if take(Key::ArrowRight) | take(Key::ArrowDown) | take(Key::Space) | take(Key::PageDown) | take(Key::N) | take(Key::Enter) {
        view.step_page(true);
    }
    if take(Key::ArrowLeft) | take(Key::ArrowUp) | take(Key::PageUp) | take(Key::P) | take(Key::Backspace) {
        view.step_page(false);
    }
    if take(Key::Home) {
        view.go_to_page(0);
    }
    if take(Key::End) {
        view.go_to_end();
    }
    if take(Key::B) | take(Key::Period) {
        p.toggle_cover(Cover::Black);
    }
    if take(Key::W) | take(Key::Comma) {
        p.toggle_cover(Cover::White);
    }
    if take(Key::G) {
        p.grid = !p.grid;
    }
    if take(Key::L) {
        p.aids.toggle(Aid::Laser);
    }
    if take(Key::D) {
        p.aids.toggle(Aid::Pen);
    }
    if take(Key::Z) {
        if p.aids.zoom.is_some() {
            p.aids.zoom = None;
        }
        p.aids.toggle(Aid::Zoom);
    }
    if take(Key::E) {
        p.aids.erase(view.current);
    }
    let mut rehearsal = None;
    if take(Key::R) {
        rehearsal = Some(p.toggle_rehearsal());
    }
    if take(Key::Escape) {
        if p.grid {
            p.grid = false;
        } else if !p.typed.is_empty() {
            p.typed.clear();
        } else if p.aids.zoom.is_some() {
            p.aids.zoom = None;
        } else if p.aids.aid != Aid::None {
            p.aids.toggle(p.aids.aid);
        } else if p.cover != Cover::None {
            p.cover = Cover::None;
        } else {
            p.end = true;
        }
    }
    if let Some(done) = rehearsal {
        app.rehearsal_done(done);
    }
}

/// Draw the presenter screen this frame: the slides window and the console in `ui`. `false` when
/// it isn't on (or its document has closed), so the usual window is drawn instead.
pub(crate) fn frame(app: &mut PdfCraftApp, ui: &mut egui::Ui) -> bool {
    let Some(doc) = app.presenter.as_ref().map(|p| p.doc) else { return false };
    let Some(index) = app.views.iter().position(|v| v.id == doc) else {
        app.stop_presenter();
        return false;
    };
    app.active = Some(index);
    let ctx = ui.ctx().clone();
    tick(app, index, ctx.input(|i| i.time));
    console_wheel(app, index, &ctx);
    slides_window(app, index, &ctx);
    // The slides window may have closed its tab (a close asked for on the page).
    if app.views.get(index).is_none_or(|v| v.id != doc) {
        app.stop_presenter();
        return false;
    }
    console(app, index, ui);
    if app.presenter.as_ref().is_some_and(|p| p.end) {
        app.stop_presenter();
    }
    // The clocks move without input.
    ctx.request_repaint_after(std::time::Duration::from_millis(250));
    true
}

/// The timers, the slide's start, and the notes: written once typing stops, read again when an
/// editor changed them.
fn tick(app: &mut PdfCraftApp, index: usize, now: f64) {
    let current = app.views[index].current;
    let Some(p) = app.presenter.as_mut() else { return };
    p.now = now;
    // A rehearsal counts the time on the slide that was shown, while the timer runs.
    let dt = now - p.last_tick;
    p.last_tick = now;
    if !p.paused()
        && let Some(rec) = p.recording.as_mut()
    {
        rec.add(p.slide, dt.min(5.0));
    }
    if p.slide != current {
        p.slide = current;
        p.slide_since = now;
        p.aids.laser = None;
    }
    if p.edited_at.is_some_and(|t| now - t >= SAVE_AFTER) {
        p.edited_at = None;
        if let Err(e) = p.notes.save() {
            log::warn!("speaker notes: {e}");
        }
    }
    if now - p.checked_at >= 1.0 {
        p.checked_at = now;
        p.notes.refresh();
    }
}

/// The slides window: the page as full screen shows it, its slide half for a page with notes on
/// the other half, or black or white while the slides are covered.
fn slides_window(app: &mut PdfCraftApp, index: usize, ctx: &egui::Context) {
    let Some(p) = app.presenter.as_ref() else { return };
    let title = app.session.get(p.doc).map_or_else(String::new, |d| crate::i18n::fmt(tl!("{name} — Slides"), &[("name", &d.name)]));
    let mut builder = egui::ViewportBuilder::default().with_title(title).with_inner_size([960.0, 540.0]).with_min_inner_size([320.0, 180.0]);
    builder = match p.display {
        Some(display) => builder.with_monitor(display),
        None => builder.with_fullscreen(p.full_screen),
    };
    // Without windows of its own (tests), the slides show in a small window over the console's
    // current slide, of a fixed size: laid out to its content, a window would grow with the page.
    let embedded = ctx.embed_viewports();
    if embedded {
        builder = builder.with_inner_size(EMBEDDED).with_position([24.0, 560.0]);
    }
    let id = egui::ViewportId::from_hash_of("pdfcraft-presenter-slides");
    ctx.show_viewport_immediate(id, builder, |ui, class| {
        if ui.input(|i| i.viewport().close_requested()) {
            if let Some(p) = app.presenter.as_mut() {
                p.end = true;
            }
            return;
        }
        let (cover, half) = {
            let Some(p) = app.presenter.as_ref() else { return };
            let page = app.session.get(p.doc).and_then(|d| d.info.pages.get(app.views[index].current).map(|pg| (pg.width, pg.height)));
            (p.cover, page.and_then(|(w, h)| app.presenter_settings.notes_half.resolve(w, h).map(|side| (side, w, h))))
        };
        let screen =
            if class == egui::ViewportClass::EmbeddedWindow { Rect::from_min_size(ui.max_rect().min, EMBEDDED.into()) } else { ui.max_rect() };
        ui.painter().rect_filled(screen, CornerRadius::ZERO, Color32::BLACK);
        ui.scope_builder(UiBuilder::new().max_rect(screen), |ui| {
            ui.set_clip_rect(screen);
            match half {
                // Laid out twice the slide's width with the slide half centred on the screen, and
                // cut to the screen: the notes half falls outside it.
                Some((side, w, h)) => {
                    let zoom = (screen.width() / (w / 2.0).max(1.0)).min(screen.height() / h.max(1.0));
                    let slide_w = w / 2.0 * zoom;
                    let left = match side {
                        Side::Right => screen.center().x - slide_w / 2.0,
                        Side::Left => screen.center().x - slide_w * 1.5,
                    };
                    let area = Rect::from_min_size(pos2(left, screen.top()), vec2(slide_w * 2.0, screen.height()));
                    ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
                        ui.set_clip_rect(screen);
                        canvas::document_area(app, index, ui);
                    });
                }
                None => canvas::document_area(app, index, ui),
            }
            // The laser, the drawing and the zoom, over the slide.
            if cover == Cover::None
                && let Some(p) = app.presenter.as_ref()
                && let Some(view) = app.views.get(index)
                && p.aids.shows_on(view.current)
                && let Some(page_rect) = view.page_screen_rect(view.current)
            {
                let (slide, uv) = match half.map(|(side, ..)| side) {
                    Some(Side::Right) => (page_rect.split_left_right_at_fraction(0.5).0, Rect::from_min_max(pos2(0.0, 0.0), pos2(0.5, 1.0))),
                    Some(Side::Left) => (page_rect.split_left_right_at_fraction(0.5).1, Rect::from_min_max(pos2(0.5, 0.0), pos2(1.0, 1.0))),
                    None => (page_rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))),
                };
                let texture = view.page_raster(view.current).map(|t| (t, uv));
                aids::audience(ui.painter(), &p.aids, view.current, screen, slide, texture);
            }
            // Covered, the page is still drawn underneath, so the console can turn pages meanwhile.
            let fill = match cover {
                Cover::None => None,
                Cover::Black => Some(Color32::BLACK),
                Cover::White => Some(Color32::WHITE),
            };
            if let Some(fill) = fill {
                ui.painter().rect_filled(screen, CornerRadius::ZERO, fill);
            }
        });
        ui.advance_cursor_after_rect(screen);
        keys(app, ui.ctx());
    });
}

/// The pages' labels.
fn labels(app: &PdfCraftApp, doc: DocId) -> Vec<String> {
    app.session.get(doc).map(|d| d.info.pages.iter().map(|p| p.label.clone()).collect()).unwrap_or_default()
}

/// The console: the timers along the top, the current slide large, the next one and the notes
/// beside it, and the controls along the bottom.
fn console(app: &mut PdfCraftApp, index: usize, ui: &mut egui::Ui) {
    let t = Tokens::get(ui.ctx());
    egui::CentralPanel::default().frame(egui::Frame::NONE.fill(t.pasteboard).inner_margin(16.0)).show(ui, |ui| {
        top_bar(app, ui, &t);
        ui.add_space(12.0);
        let bottom_h = 40.0;
        let body = ui.available_rect_before_wrap();
        let body = Rect::from_min_max(body.min, pos2(body.max.x, (body.max.y - bottom_h - 12.0).max(body.min.y)));
        let open_grid = app.presenter.as_ref().is_some_and(|p| p.grid);
        if open_grid {
            ui.scope_builder(UiBuilder::new().max_rect(body), |ui| grid(app, index, ui, &t));
        } else {
            let notes = slides_and_notes(app, index, ui, body, &t);
            if let Some(p) = app.presenter.as_mut() {
                p.wheel_areas = Some((body, notes));
            }
        }
        if open_grid && let Some(p) = app.presenter.as_mut() {
            p.wheel_areas = None;
        }
        let bar = Rect::from_min_max(pos2(body.min.x, body.max.y + 12.0), pos2(body.max.x, body.max.y + 12.0 + bottom_h));
        ui.scope_builder(UiBuilder::new().max_rect(bar).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| bottom_bar(app, index, ui));
        ui.advance_cursor_after_rect(bar);
    });
}

/// The wheel over the console's slides turns them as it turns single pages (a notch a page, a
/// trackpad swipe one), before anything else reads it: the wheel is then the console's alone.
/// Over the notes, or the grid of slides, it scrolls them instead.
fn console_wheel(app: &mut PdfCraftApp, index: usize, ctx: &egui::Context) {
    let Some((slides, notes)) = app.presenter.as_ref().and_then(|p| p.wheel_areas) else { return };
    let over = ctx.pointer_hover_pos().is_some_and(|at| slides.contains(at) && !notes.is_some_and(|n| n.contains(at)));
    if !over || app.modal_open() {
        return;
    }
    let now = ctx.input(|i| i.time);
    let Some(view) = app.views.get_mut(index) else { return };
    for e in crate::motion::gesture_wheel_events(ctx) {
        if let egui::Event::MouseWheel { unit, delta, phase, modifiers, .. } = e {
            // Zooming (⌘ or Ctrl) and sideways scrolling (Shift) never turn slides.
            let dy = if modifiers.command || modifiers.ctrl || modifiers.shift { 0.0 } else { delta.y };
            view.single_page_wheel(unit, dy, phase, now, true);
        }
    }
    ctx.input_mut(|i| {
        i.events.retain(|e| !matches!(e, egui::Event::MouseWheel { .. }));
        i.smooth_scroll_delta = egui::Vec2::ZERO;
    });
}

/// A timer's caption and value.
fn timer(ui: &mut egui::Ui, t: &Tokens, caption: &str, value: &str, color: Color32) {
    ui.vertical(|ui| {
        ui.label(egui::RichText::new(caption).font(theme::medium(12.0)).color(t.text_muted));
        ui.label(egui::RichText::new(value).font(egui::FontId::monospace(30.0)).color(color));
    });
    ui.add_space(24.0);
}

fn top_bar(app: &mut PdfCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let settings = &mut app.presenter_settings;
    let Some(p) = app.presenter.as_mut() else { return };
    ui.horizontal(|ui| {
        timer(ui, t, tl!("Elapsed"), &clock_text(p.elapsed()), if p.paused() { t.text_muted } else { t.text });
        ui.vertical(|ui| {
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if ui.button(if p.paused() { tl!("Resume") } else { tl!("Pause") }).clicked() {
                    p.toggle_pause();
                }
                if ui.button(tl!("Reset")).clicked() {
                    p.reset_timer();
                }
            });
        });
        ui.add_space(24.0);
        // This slide's time, against the time rehearsed on it.
        let planned = p.rehearsed.on(p.slide).filter(|_| p.recording.is_none());
        let over_slide = planned.is_some_and(|s| p.slide_elapsed() > s * 1.25 + 5.0);
        let this = match planned {
            Some(s) => format!("{} / {}", clock_text(p.slide_elapsed()), clock_text(s)),
            None => clock_text(p.slide_elapsed()),
        };
        timer(ui, t, tl!("This slide"), &this, if over_slide { ui.visuals().warn_fg_color } else { t.text });
        // Ahead or behind the rehearsal: where the talk should be by the end of this slide.
        if p.recording.is_none() && !p.rehearsed.is_empty() {
            let due = p.rehearsed.before(p.slide) + p.rehearsed.on(p.slide).unwrap_or(0.0).min(p.slide_elapsed());
            let lag = p.elapsed() - due;
            if lag >= 0.0 {
                timer(ui, t, tl!("Behind rehearsal"), &clock_text(lag), if lag > 30.0 { ui.visuals().warn_fg_color } else { t.text });
            } else {
                timer(ui, t, tl!("Ahead of rehearsal"), &clock_text(-lag), t.text);
            }
        }
        if p.recording.is_some() {
            timer(ui, t, tl!("Rehearsing"), &clock_text(p.elapsed()), ui.visuals().error_fg_color);
        }
        if settings.talk_minutes > 0 {
            let left = f64::from(settings.talk_minutes) * 60.0 - p.elapsed();
            let warn = settings.warn_minutes > 0 && left <= f64::from(settings.warn_minutes) * 60.0;
            if left >= 0.0 {
                // Near the end the time left turns to a warning, and says so in words too.
                let caption = if warn { tl!("Time left — wrap up") } else { tl!("Time left") };
                timer(ui, t, caption, &clock_text(left), if warn { ui.visuals().warn_fg_color } else { t.text });
            } else {
                timer(ui, t, tl!("Over by"), &clock_text(-left), ui.visuals().error_fg_color);
            }
        }
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(tl!("Talk length")).font(theme::medium(12.0)).color(t.text_muted));
            ui.add_space(6.0);
            let field = egui::DragValue::new(&mut settings.talk_minutes).range(0..=600).custom_formatter(|n, _| {
                if n < 0.5 { tl!("off").to_string() } else { crate::i18n::fmt(tl!("{n} min"), &[("n", &format!("{n:.0}"))]) }
            });
            ui.add(field).on_hover_text(tl!("The talk's length, for the time left (0 for none)"));
        });
        if settings.talk_minutes > 0 {
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(tl!("Warn before the end")).font(theme::medium(12.0)).color(t.text_muted));
                ui.add_space(6.0);
                let field = egui::DragValue::new(&mut settings.warn_minutes).range(0..=60).custom_formatter(|n, _| {
                    if n < 0.5 { tl!("off").to_string() } else { crate::i18n::fmt(tl!("{n} min"), &[("n", &format!("{n:.0}"))]) }
                });
                ui.add(field).on_hover_text(tl!("The time left turns to a warning this long before the end (0 for none)"));
            });
        }
        // The clock at the right edge.
        ui.add_space((ui.available_width() - 110.0).max(24.0));
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(tl!("Clock")).font(theme::medium(12.0)).color(t.text_muted));
            ui.label(egui::RichText::new(chrono::Local::now().format("%H:%M").to_string()).font(egui::FontId::monospace(30.0)).color(t.text));
        });
    });
}

/// Paint `page` fitted in `area` (its slide or notes half when `half` says which), from the view's
/// rasters: the page's as drawn in the slides window, else its thumbnail. Returns where it went.
fn paint_page(
    ui: &mut egui::Ui,
    view: &crate::DocView,
    info: &pdfcraft_render::PageInfo,
    page: usize,
    area: Rect,
    half: Option<Side>,
    name: &str,
) -> Rect {
    let (w, h) = (if half.is_some() { info.width / 2.0 } else { info.width }, info.height);
    let zoom = (area.width() / w.max(1.0)).min(area.height() / h.max(1.0)).max(0.0);
    let rect = Rect::from_center_size(area.center(), vec2(w * zoom, h * zoom));
    let resp = ui.allocate_rect(rect, Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, name));
    ui.painter().rect_filled(rect, CornerRadius::ZERO, Color32::WHITE);
    let uv = match half {
        None => Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Some(Side::Left) => Rect::from_min_max(pos2(0.0, 0.0), pos2(0.5, 1.0)),
        Some(Side::Right) => Rect::from_min_max(pos2(0.5, 0.0), pos2(1.0, 1.0)),
    };
    if let Some(tex) = view.page_raster(page).or_else(|| view.thumb_id(page)) {
        ui.painter().image(tex, rect, uv, Color32::WHITE);
    }
    rect
}

/// The other half from the notes: the slide's.
fn slide_half(notes: Option<Side>) -> Option<Side> {
    notes.map(|s| if s == Side::Right { Side::Left } else { Side::Right })
}

/// Returns where the notes are: the wheel scrolls them there, and turns the slides elsewhere.
fn slides_and_notes(app: &mut PdfCraftApp, index: usize, ui: &mut egui::Ui, body: Rect, t: &Tokens) -> Option<Rect> {
    let doc = app.presenter.as_ref().map(|p| p.doc)?;
    let labels = labels(app, doc);
    let document = app.session.get(doc)?;
    let pages = &document.info.pages;
    let view = &mut app.views[index];
    let current = view.current;
    let count = pages.len();
    // The thumbnails stand in until the full rasters arrive.
    view.need_thumbnail(current, true);
    if current + 1 < count {
        view.need_thumbnail(current + 1, true);
    }
    let gap = 16.0;
    let left = Rect::from_min_max(body.min, pos2(body.min.x + (body.width() - gap) * 0.6, body.max.y));
    let right = Rect::from_min_max(pos2(left.max.x + gap, body.min.y), body.max);
    let caption_h = 28.0;
    let settings = app.presenter_settings;
    let page = pages.get(current)?;
    let notes_side = settings.notes_half.resolve(page.width, page.height);
    // The current slide, with its number under it.
    let current_area = Rect::from_min_max(left.min, pos2(left.max.x, left.max.y - caption_h));
    let label = pages.get(current).map_or_else(String::new, |p| p.label.clone());
    let name = crate::i18n::fmt(tl!("Current slide, {label}"), &[("label", &label)]);
    let drawn = paint_page(ui, view, page, current, current_area, slide_half(notes_side), &name);
    if let Some(p) = app.presenter.as_mut()
        && p.cover == Cover::None
    {
        aids::console(ui, &mut p.aids, current, drawn);
    }
    if app.presenter.as_ref().is_some_and(|p| p.cover != Cover::None) {
        let text = if app.presenter.as_ref().is_some_and(|p| p.cover == Cover::Black) {
            tl!("The audience sees a black screen (B to show the slide)")
        } else {
            tl!("The audience sees a white screen (W to show the slide)")
        };
        ui.painter().rect_filled(drawn, CornerRadius::ZERO, t.pasteboard.gamma_multiply(0.85));
        ui.put(drawn, egui::Label::new(egui::RichText::new(text).font(theme::medium(18.0)).color(t.text)));
    }
    let of = crate::i18n::fmt(
        tl!("Slide {label} (page {n} of {count})"),
        &[("label", &label), ("n", &(current + 1).to_string()), ("count", &count.to_string())],
    );
    let caption = Rect::from_min_max(pos2(left.min.x, left.max.y - caption_h), left.max);
    ui.scope_builder(UiBuilder::new().max_rect(caption).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
        ui.label(egui::RichText::new(of).font(theme::medium(15.0)).color(t.text_muted));
    });
    // The next slide, a third of the column's height.
    let next_h = (right.height() * 0.38).max(80.0);
    ui.put(
        Rect::from_min_size(right.min, vec2(right.width(), 18.0)),
        egui::Label::new(egui::RichText::new(tl!("Next slide")).font(theme::medium(13.0)).color(t.text_muted)).halign(egui::Align::Min),
    );
    let next_area = Rect::from_min_max(pos2(right.min.x, right.min.y + 20.0), pos2(right.max.x, right.min.y + next_h));
    match pages.get(current + 1) {
        Some(next) => {
            let side = settings.notes_half.resolve(next.width, next.height);
            let name = crate::i18n::fmt(tl!("Next slide, {label}"), &[("label", &next.label)]);
            paint_page(ui, view, next, current + 1, next_area, slide_half(side), &name);
        }
        None => {
            ui.painter().rect_filled(next_area, CornerRadius::same(t.radius), t.card);
            ui.put(next_area, egui::Label::new(egui::RichText::new(tl!("End of the slides")).font(theme::medium(16.0)).color(t.text_muted)));
        }
    }
    // The notes: the page's notes half, then the notes typed for its slide.
    let mut notes_rect = Rect::from_min_max(pos2(right.min.x, next_area.max.y + 16.0), right.max);
    if let Some(side) = notes_side {
        let half_h = (notes_rect.height() * 0.55).max(60.0);
        let area = Rect::from_min_max(notes_rect.min, pos2(notes_rect.max.x, notes_rect.min.y + half_h));
        paint_page(ui, view, page, current, area, Some(side), tl!("Notes on the page"));
        notes_rect.min.y += half_h + 12.0;
    }
    ui.scope_builder(UiBuilder::new().max_rect(notes_rect), |ui| notes_editor(app, ui, &labels, current, t));
    Some(notes_rect)
}

/// The notes typed for the current slide, editable; and their text size.
fn notes_editor(app: &mut PdfCraftApp, ui: &mut egui::Ui, labels: &[String], page: usize, t: &Tokens) {
    let settings = &mut app.presenter_settings;
    let Some(p) = app.presenter.as_mut() else { return };
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(tl!("Notes")).font(theme::medium(13.0)).color(t.text_muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add_enabled(settings.notes_size < 64.0, egui::Button::new("A+")).on_hover_text(tl!("Larger notes")).clicked() {
                settings.notes_size = (settings.notes_size + 2.0).min(64.0);
            }
            if ui.add_enabled(settings.notes_size > 10.0, egui::Button::new("A−")).on_hover_text(tl!("Smaller notes")).clicked() {
                settings.notes_size = (settings.notes_size - 2.0).max(10.0);
            }
            if let Some(seconds) = p.rehearsed.on(page) {
                let text = crate::i18n::fmt(tl!("Rehearsed: {time}"), &[("time", &clock_text(seconds))]);
                ui.label(egui::RichText::new(text).color(t.text_muted))
                    .on_hover_text(tl!("The time this slide took when the talk was last rehearsed"));
            }
            if let Some(e) = &p.notes.error {
                ui.label(egui::RichText::new(crate::i18n::fmt(tl!("Notes not saved: {e}"), &[("e", e)])).color(ui.visuals().warn_fg_color));
            } else if p.notes.file().is_none() {
                ui.label(egui::RichText::new(tl!("Save the document to keep its notes")).color(t.text_muted));
            }
        });
    });
    let owner = p.notes.owner(page, labels);
    let mut text = p.notes.get(owner).to_string();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let edit = crate::widgets::block(&mut text)
            .id(ui.make_persistent_id("presenter-notes"))
            .font(egui::FontId::proportional(settings.notes_size))
            .desired_width(f32::INFINITY)
            .desired_rows(6)
            .hint_text(tl!("Notes for this slide, seen only here"));
        let resp = ui.add(edit);
        if resp.changed() {
            p.notes.set(owner, text);
            p.edited_at = Some(p.now);
        }
    });
}

/// Every slide, to go to one.
fn grid(app: &mut PdfCraftApp, index: usize, ui: &mut egui::Ui, t: &Tokens) {
    let Some(doc) = app.presenter.as_ref().map(|p| p.doc) else { return };
    let Some(document) = app.session.get(doc) else { return };
    let pages = &document.info.pages;
    let notes_half = app.presenter_settings.notes_half;
    let rehearsed = app.presenter.as_ref().map(|p| p.rehearsed.clone()).unwrap_or_default();
    let view = &mut app.views[index];
    let mut picked = None;
    ui.label(egui::RichText::new(tl!("Go to a slide (Esc to close)")).font(theme::medium(14.0)).color(t.text_muted));
    ui.add_space(8.0);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let cell = vec2(220.0, 150.0);
        ui.horizontal_wrapped(|ui| {
            for (i, page) in pages.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(cell, Sense::click());
                view.need_thumbnail(i, ui.is_rect_visible(rect));
                let name = crate::i18n::fmt(tl!("Slide {label}"), &[("label", &page.label)]);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i == view.current, name.clone()));
                let selected = i == view.current;
                if resp.hovered() || selected {
                    ui.painter().rect_filled(rect, CornerRadius::same(t.radius), if selected { t.accent_soft } else { t.hover });
                }
                let area = Rect::from_min_max(rect.min + vec2(8.0, 8.0), rect.max - vec2(8.0, 26.0));
                let half = slide_half(notes_half.resolve(page.width, page.height));
                let (w, h) = (if half.is_some() { page.width / 2.0 } else { page.width }, page.height);
                let zoom = (area.width() / w.max(1.0)).min(area.height() / h.max(1.0));
                let r = Rect::from_center_size(area.center(), vec2(w * zoom, h * zoom));
                ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::WHITE);
                if let Some(tex) = view.thumb_id(i) {
                    let uv = match half {
                        None => Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Some(Side::Left) => Rect::from_min_max(pos2(0.0, 0.0), pos2(0.5, 1.0)),
                        Some(Side::Right) => Rect::from_min_max(pos2(0.5, 0.0), pos2(1.0, 1.0)),
                    };
                    ui.painter().image(tex, r, uv, Color32::WHITE);
                }
                // The slide's label, and the time it took when rehearsed.
                let caption = match rehearsed.on(i) {
                    Some(seconds) => format!("{}  ·  {}", page.label, clock_text(seconds)),
                    None => page.label.clone(),
                };
                ui.painter().text(pos2(rect.center().x, rect.max.y - 13.0), egui::Align2::CENTER_CENTER, caption, theme::medium(12.0), t.text_muted);
                if theme::hand(resp).clicked() {
                    picked = Some(i);
                }
            }
        });
    });
    if let Some(i) = picked {
        view.go_to_page(i);
        if let Some(p) = app.presenter.as_mut() {
            p.grid = false;
        }
    }
}

fn bottom_bar(app: &mut PdfCraftApp, index: usize, ui: &mut egui::Ui) {
    let can_switch = app.displays.as_ref().map(|d| d().len()).unwrap_or(0);
    // A projector connected since the start: the display away from the console first.
    let suggested = app.audience_display_now();
    let settings = &mut app.presenter_settings;
    let Some(p) = app.presenter.as_mut() else { return };
    let view = &mut app.views[index];
    if ui.button(format!("◀  {}", tl!("Previous"))).clicked() {
        view.step_page(false);
    }
    if ui.button(format!("{}  ▶", tl!("Next"))).clicked() {
        view.step_page(true);
    }
    if !p.typed.is_empty() {
        ui.label(crate::i18n::fmt(tl!("Go to slide {n}…"), &[("n", &p.typed)]));
    }
    ui.separator();
    if ui.selectable_label(p.grid, tl!("All slides")).on_hover_text(tl!("Every slide, to go to one (G)")).clicked() {
        p.grid = !p.grid;
    }
    if ui.selectable_label(p.cover == Cover::Black, tl!("Black screen")).on_hover_text(tl!("Hide the slide from the audience (B)")).clicked() {
        p.toggle_cover(Cover::Black);
    }
    if ui.selectable_label(p.cover == Cover::White, tl!("White screen")).on_hover_text(tl!("Hide the slide from the audience (W)")).clicked() {
        p.toggle_cover(Cover::White);
    }
    ui.separator();
    if ui
        .selectable_label(p.aids.aid == Aid::Laser, tl!("Laser"))
        .on_hover_text(tl!("Point at the slide with a red dot the audience sees (L)"))
        .clicked()
    {
        p.aids.toggle(Aid::Laser);
    }
    if ui.selectable_label(p.aids.aid == Aid::Pen, tl!("Pen")).on_hover_text(tl!("Draw on the slide; the audience sees it (D)")).clicked() {
        p.aids.toggle(Aid::Pen);
    }
    if p.aids.ink.get(&view.current).is_some_and(|s| !s.is_empty())
        && ui.button(tl!("Erase")).on_hover_text(tl!("Erase the drawing on this slide (E)")).clicked()
    {
        p.aids.erase(view.current);
    }
    let zoomed = p.aids.zoom.is_some();
    if ui
        .selectable_label(p.aids.aid == Aid::Zoom || zoomed, tl!("Zoom"))
        .on_hover_text(tl!("Drag over the slide to show the audience that part enlarged (Z; Esc goes back)"))
        .clicked()
    {
        if zoomed {
            p.aids.zoom = None;
            if p.aids.aid == Aid::Zoom {
                p.aids.toggle(Aid::Zoom);
            }
        } else {
            p.aids.toggle(Aid::Zoom);
        }
    }
    ui.separator();
    let mut rehearsal = None;
    if ui
        .selectable_label(p.recording.is_some(), tl!("Rehearse"))
        .on_hover_text(tl!("Time each slide from the start; stop to keep the timings beside the PDF (R)"))
        .clicked()
    {
        rehearsal = Some(p.toggle_rehearsal());
    }
    ui.separator();
    let mut swap = false;
    if can_switch >= 2 {
        swap = ui.button(tl!("Swap displays")).on_hover_text(tl!("Show the slides on this display and move this window to the other one")).clicked();
        if can_switch > 2 && ui.button(tl!("Next display")).on_hover_text(tl!("Show the slides on the next display")).clicked() {
            p.display = Some(p.display.map_or(suggested.unwrap_or(0), |d| (d + 1) % can_switch));
        }
    } else if ui
        .selectable_label(p.full_screen, tl!("Fill the screen"))
        .on_hover_text(tl!("Make the slides window fill the display it is on"))
        .clicked()
    {
        p.full_screen = !p.full_screen;
    }
    let half_label = match settings.notes_half {
        NotesHalf::Auto => tl!("Notes on the page: automatic"),
        NotesHalf::Neither => tl!("Notes on the page: none"),
        NotesHalf::Right => tl!("Notes on the page: right half"),
        NotesHalf::Left => tl!("Notes on the page: left half"),
    };
    let menu = ui
        .button(half_label)
        .on_hover_text(tl!("Pages with the slide on one half and notes on the other, as LaTeX Beamer makes for a second screen"));
    egui::Popup::menu(&menu).show(|ui| {
        for (half, label) in [
            (NotesHalf::Auto, tl!("Automatic (pages twice as wide)")),
            (NotesHalf::Neither, tl!("None")),
            (NotesHalf::Right, tl!("Right half")),
            (NotesHalf::Left, tl!("Left half")),
        ] {
            if ui.add(crate::widgets::radio(settings.notes_half == half, label)).clicked() {
                settings.notes_half = half;
                ui.close();
            }
        }
    });
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if ui.button(tl!("End presentation")).on_hover_text(tl!("Esc")).clicked() {
            p.end = true;
        }
    });
    if swap {
        app.swap_presenter_displays();
    }
    if let Some(done) = rehearsal {
        app.rehearsal_done(done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slides_go_to_a_display_the_console_is_not_on() {
        let laptop = Rect::from_min_size(pos2(0.0, 0.0), vec2(1512.0, 982.0));
        let projector = Rect::from_min_size(pos2(1512.0, 0.0), vec2(1920.0, 1080.0));
        assert_eq!(audience_display(&[laptop, projector], laptop.center()), Some(1));
        assert_eq!(audience_display(&[laptop, projector], projector.center()), Some(0), "the console moved to the projector");
        assert_eq!(audience_display(&[laptop], laptop.center()), None, "one display: a window instead");
        assert_eq!(audience_display(&[laptop, laptop], laptop.center()), None, "mirrored displays show the same");
        assert_eq!(audience_display(&[], laptop.center()), None);
    }

    #[test]
    fn only_pages_wider_than_any_slide_hold_notes_on_a_half() {
        assert_eq!(NotesHalf::Auto.resolve(160.0, 90.0), None, "16:9");
        assert_eq!(NotesHalf::Auto.resolve(256.0, 96.0), Some(Side::Right), "two 4:3 halves");
        assert_eq!(NotesHalf::Neither.resolve(256.0, 96.0), None);
        assert_eq!(NotesHalf::Left.resolve(160.0, 90.0), Some(Side::Left), "the presenter's choice wins");
    }
}
