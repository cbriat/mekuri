//! Full screen as a presentation (ISO 32000-2 §12.4.4): a page's transition (`/Trans`, Table 164)
//! plays when the page comes into view, a page with a display time (`/Dur`) advances by itself,
//! and the pointer hides while it stays still.
//!
//! A page without a transition of its own plays the one chosen for presenting
//! ([`TransitionPrefs`]: fade, slide, page turn…, mirrored for a step back), except between the
//! steps of one slide (LaTeX Beamer's overlays: neighbouring pages with the same page label).
//! The geometry is the `page-transitions` crate's, shared with DeckTeX.
//!
//! Transitions play in single-page view without view rotation, from the outgoing page's raster
//! to the incoming one's once it has rendered; spreads, a rotated view and animations turned off
//! (the Animation effects preference, which by default follows the system's request for no
//! animations) change pages at once. A style the spec doesn't name is its default, Replace, a
//! cut. Display times count from the end of the transition and stop at the last page; the keys
//! and clicks still turn pages meanwhile (§12.4.4.1, NOTE 1), and leaving full screen stops them.
//! The file's numbers are bounded: a transition plays for at most `MAX_TRANSITION` seconds, and a
//! display time waits at most `MAX_DISPLAY`.

use egui::{Painter, Pos2, Rect, TextureHandle};
use page_transitions::paint::Placed;
use page_transitions::{Ease, Effect, PRESETS, Speed};
use pdfcraft_render::{DocInfo, PageTransition};

use super::{DocView, PageLayout};

/// Seconds the pointer stays still before full screen hides it.
pub(crate) const HIDE_POINTER_AFTER: f64 = 3.0;
/// Bounds on a document's numbers, which are untrusted: the longest transition played and the
/// longest display time waited for (a day: a timer can't hold the largest number a file can
/// write).
const MAX_TRANSITION: f64 = 10.0;
const MAX_DISPLAY: f64 = 24.0 * 3600.0;

/// Preferences ▸ Documents and view ▸ Presenting: the transition between pages that set none
/// themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransitionPrefs {
    /// A [`PRESETS`] id; "none" changes pages at once.
    pub effect: &'static str,
    pub speed: Speed,
    /// Play the transitions the document sets (`/Trans`), which then win over `effect`.
    pub document: bool,
    /// Change at once between the steps of one slide: neighbouring pages with the same label.
    pub steps_at_once: bool,
}

impl Default for TransitionPrefs {
    fn default() -> Self {
        Self { effect: "none", speed: Speed::Normal, document: true, steps_at_once: true }
    }
}

impl TransitionPrefs {
    /// The preset `id` names, as the [`PRESETS`] entry's own string; an unknown id is "none".
    pub fn preset_id(id: &str) -> &'static str {
        PRESETS.iter().find(|p| p.id == id).map_or("none", |p| p.id)
    }

    pub fn to_json(self) -> serde_json::Value {
        serde_json::json!({ "effect": self.effect, "speed": self.speed.id(), "document": self.document, "steps_at_once": self.steps_at_once })
    }

    /// Settings written by [`TransitionPrefs::to_json`]; what is missing or malformed keeps its
    /// default.
    pub fn from_json(v: &serde_json::Value) -> Self {
        let d = Self::default();
        Self {
            effect: v["effect"].as_str().map_or(d.effect, Self::preset_id),
            speed: v["speed"].as_str().and_then(Speed::from_id).unwrap_or(d.speed),
            document: v["document"].as_bool().unwrap_or(d.document),
            steps_at_once: v["steps_at_once"].as_bool().unwrap_or(d.steps_at_once),
        }
    }
}

/// How full screen plays transitions now: the Animation effects preference as it applies, and the
/// presenting preferences.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Playback {
    pub animates: bool,
    pub prefs: TransitionPrefs,
}

/// What full screen remembers between frames.
#[derive(Default)]
pub(crate) struct Presenter {
    /// The page wholly in view, and since when (its transition over).
    shown: Option<(usize, f64)>,
    turn: Option<Turn>,
    /// Where the pointer last moved to, and when.
    pointer: Option<(Pos2, f64)>,
}

/// A transition under way, from one page to the next.
struct Turn {
    from_page: usize,
    /// The outgoing page's raster, kept while the transition plays.
    from: TextureHandle,
    to_page: usize,
    effect: Effect,
    seconds: f64,
    ease: Ease,
    /// When the incoming page's raster arrived and the transition began.
    started: Option<f64>,
}

impl Presenter {
    /// Whether a page transition is playing or waiting for its incoming page.
    pub(crate) fn turning(&self) -> bool {
        self.turn.is_some()
    }

    /// Whether `page` is the page wholly in view: not while it comes in or waits for its raster,
    /// nor in the frame that turns to it (this frame's [`frame`] hasn't caught up yet). While a
    /// page turns, `shown` is `None`, so a transition under way needs no check of its own.
    pub(crate) fn settled_on(&self, page: usize) -> bool {
        self.shown.is_some_and(|(p, _)| p == page)
    }

    /// The effect of the transition under way.
    #[cfg(test)]
    pub(crate) fn playing(&self) -> Option<Effect> {
        self.turn.as_ref().map(|t| t.effect)
    }
}

/// The transition and display time of page `page` (0-based), if it has either.
fn entry(info: &DocInfo, page: usize) -> Option<&PageTransition> {
    info.transitions.iter().find(|t| t.page == page)
}

/// The effect a page's transition plays and its length in seconds; `None` for no visible effect.
fn effect_of(t: &PageTransition) -> Option<(Effect, f64)> {
    let style = t.style?;
    let effect = Effect::from_parts(style.name(), t.horizontal, t.inward, t.direction, t.scale);
    let seconds = f64::from(t.duration);
    (effect != Effect::Replace && seconds.is_finite() && seconds > 0.0).then(|| (effect, seconds.min(MAX_TRANSITION)))
}

/// The transition into page `to` from page `from`: the page's own when it sets one and the
/// document's transitions are played, else none between the steps of one slide (when asked),
/// else the one chosen for presenting, mirrored for a step back.
fn chosen(info: &DocInfo, prefs: &TransitionPrefs, from: usize, to: usize) -> Option<(Effect, f64)> {
    if prefs.document
        && let Some(own) = entry(info, to).filter(|t| t.style.is_some())
    {
        return effect_of(own);
    }
    if prefs.steps_at_once && same_slide(info, from, to) {
        return None;
    }
    Effect::preset(prefs.effect, to >= from).map(|e| (e, prefs.speed.seconds()))
}

/// Whether neighbouring pages `a` and `b` are steps of one slide: Beamer gives every overlay of a
/// frame the frame's number as its page label.
fn same_slide(info: &DocInfo, a: usize, b: usize) -> bool {
    let label = |i: usize| info.pages.get(i).map(|p| p.label.as_str()).filter(|l| !l.is_empty());
    a.abs_diff(b) == 1 && label(a).is_some() && label(a) == label(b)
}

/// `rect` with the aspect ratio of a `w` by `h` page, as large as fits in `within` and centred
/// there.
fn fitted(w: f32, h: f32, within: Rect) -> Rect {
    let (w, h) = (w.max(1.0), h.max(1.0));
    let k = (within.width() / w).min(within.height() / h);
    if !k.is_finite() || k <= 0.0 {
        return within;
    }
    Rect::from_center_size(within.center(), egui::vec2(w * k, h * k))
}

/// One frame of full screen for `view`, after its pages were drawn: start, paint or finish the
/// current page's transition, and advance a page whose display time is up. Returns whether the
/// pointer has been still long enough to hide: the caller hides it once the page has chosen its
/// cursor, which would otherwise show it again over a link. `animates` is the Animation effects
/// preference as it applies now, with the presenting preferences.
pub(super) fn frame(
    view: &mut DocView,
    info: &DocInfo,
    painter: &Painter,
    ctx: &egui::Context,
    now: f64,
    play: Playback,
    pointer: Option<Pos2>,
) -> bool {
    let page = view.current;
    let showing = view.presenter.shown.map(|(p, _)| p);
    let arriving = view.presenter.turn.as_ref().map(|t| t.to_page);
    if showing != Some(page) && arriving != Some(page) {
        // A new page: play its transition from the page before, when there is one to play.
        // Not while scrolling: full screen that keeps a continuous display (Fill screen off,
        // #4273) moves between pages by scrolling, with no page to turn from.
        let plays = play.animates && view.layout == PageLayout::Single && !view.continuous && view.rotation == 0;
        let turn = showing.or(arriving).filter(|_| plays).and_then(|from_page| {
            let (effect, seconds) = chosen(info, &play.prefs, from_page, page)?;
            let from = view.pages.get(&from_page)?.tex.clone();
            Some(Turn { from_page, from, to_page: page, effect, seconds, ease: effect.ease(), started: None })
        });
        // Its display time starts once the page is on screen, not while it still says Rendering…
        // (or at once for a page the renderer can't draw, which never will be). In two-page view
        // that is every page of the spread, so the spread isn't turned before both were shown.
        let drawn = |p: &usize| view.pages.contains_key(p) || view.errors.contains_key(p);
        let ready = drawn(&page) && view.screen_rects.iter().all(|(p, _)| drawn(p));
        view.presenter.shown = if turn.is_some() || !ready { None } else { Some((page, now)) };
        view.presenter.turn = turn;
    }

    if let Some(turn) = view.presenter.turn.as_mut() {
        // A page the renderer can't draw ends the turn: waiting for it would hold the page before
        // forever, and its display time would never start.
        let failed = view.errors.contains_key(&turn.to_page);
        let to_rect = view.screen_rects.iter().find(|(i, _)| *i == turn.to_page).map(|&(_, r)| r).filter(|_| !failed);
        let incoming = view.pages.get(&turn.to_page).map(|p| p.tex.clone());
        match to_rect {
            None => {
                view.presenter.turn = None;
                view.presenter.shown = Some((page, now));
            }
            Some(to_rect) => {
                // The outgoing page keeps its own shape, centred where the incoming one is.
                let from_rect = info.pages.get(turn.from_page).map_or(to_rect, |p| fitted(p.width, p.height, to_rect.union(view.viewport_screen)));
                let from_rect = if (from_rect.aspect_ratio() - to_rect.aspect_ratio()).abs() < 0.01 { to_rect } else { from_rect };
                let t = match (&incoming, turn.started) {
                    // Hold the outgoing page until the incoming one has rendered.
                    (None, _) => 0.0,
                    (Some(_), Some(start)) => page_transitions::progress(now - start, turn.seconds, turn.ease),
                    (Some(_), None) => {
                        turn.started = Some(now);
                        0.0
                    }
                };
                if t >= 1.0 {
                    view.presenter.turn = None;
                    view.presenter.shown = Some((page, now));
                } else {
                    let f = page_transitions::frame(&turn.effect, t);
                    let outgoing = Placed { texture: turn.from.id(), rect: from_rect };
                    let arrived = incoming.as_ref().map(|tex| Placed { texture: tex.id(), rect: to_rect });
                    page_transitions::paint::paint(painter, &f, Some(outgoing), arrived);
                    if incoming.is_some() {
                        ctx.request_repaint();
                    } else {
                        // Nothing moves until the page arrives, and the render cache wakes the window
                        // while pages are queued: look again now and then rather than every frame.
                        ctx.request_repaint_after(std::time::Duration::from_millis(50));
                    }
                }
            }
        }
    }

    // A page with a display time advances once it is up (not past the last page).
    if let Some((shown, since)) = view.presenter.shown
        && shown == page
        && page + 1 < info.pages.len()
        && let Some(seconds) = entry(info, page).and_then(|t| t.display).map(f64::from).filter(|d| d.is_finite() && *d >= 0.0)
    {
        let left = since + seconds.min(MAX_DISPLAY) - now;
        if left <= 0.0 {
            // In two-page view the last spread can't advance: then there is nothing to redraw.
            let before = view.current;
            view.step_page(true);
            if view.current != before {
                ctx.request_repaint();
            }
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
    }

    // The pointer hides once it has been still for a while, and comes back when it moves.
    match pointer {
        None => view.presenter.pointer = None,
        Some(p) if view.presenter.pointer.map(|(q, _)| q) != Some(p) => view.presenter.pointer = Some((p, now)),
        Some(_) => {}
    }
    let Some((_, since)) = view.presenter.pointer else { return false };
    let left = since + HIDE_POINTER_AFTER - now;
    if left > 0.0 {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
    }
    left <= 0.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn only_a_visible_effect_with_a_length_plays() {
        use pdfcraft_render::TransitionStyle;
        let t = |style, duration| PageTransition {
            page: 1,
            style,
            duration,
            horizontal: true,
            inward: true,
            direction: Some(0),
            scale: 1.0,
            opaque: false,
            display: None,
        };
        assert_eq!(effect_of(&t(Some(TransitionStyle::Wipe), 1.5)), Some((Effect::Wipe { direction: 0 }, 1.5)));
        assert_eq!(effect_of(&t(Some(TransitionStyle::Fade), 600.0)).map(|e| e.1), Some(MAX_TRANSITION), "capped");
        for (style, duration) in
            [(None, 1.0), (Some(TransitionStyle::Replace), 1.0), (Some(TransitionStyle::Fade), 0.0), (Some(TransitionStyle::Fade), f32::NAN)]
        {
            assert_eq!(effect_of(&t(style, duration)), None, "{style:?} {duration}");
        }
    }

    #[test]
    fn the_outgoing_page_keeps_its_shape() {
        let r = fitted(600.0, 300.0, Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(400.0, 400.0)));
        assert_eq!(r, Rect::from_min_max(pos2(0.0, 100.0), pos2(400.0, 300.0)));
        assert_eq!(fitted(0.0, f32::NAN, Rect::ZERO), Rect::ZERO);
    }
}
