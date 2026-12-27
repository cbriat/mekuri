//! What the presenter shows the audience from the console's slide: a laser pointer (L) that
//! follows the pointer over it, a pen (D) that draws on the slide (E erases the slide's drawing),
//! and a zoom (Z) into a region dragged out on it. Positions are kept as fractions of the slide,
//! so the console's small slide and the audience's large one agree.

use std::collections::HashMap;

use egui::{Color32, CornerRadius, Pos2, Rect, Sense, Stroke, pos2, vec2};

/// The aid the console's slide works with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Aid {
    #[default]
    None,
    Laser,
    Pen,
    Zoom,
}

/// The aids' state while presenting.
#[derive(Default)]
pub struct Aids {
    pub aid: Aid,
    /// Where the laser points on the current slide (fractions of the slide), while over it.
    pub laser: Option<Pos2>,
    /// Pen strokes on each page, kept until the presentation ends.
    pub ink: HashMap<usize, Vec<Vec<Pos2>>>,
    /// The region the audience sees enlarged: its page and the region in fractions of the slide.
    pub zoom: Option<(usize, Rect)>,
    /// Where a zoom region's drag started.
    drag_from: Option<Pos2>,
}

const LASER: Color32 = Color32::from_rgb(235, 30, 35);
const INK: Color32 = Color32::from_rgb(220, 40, 40);
/// The smallest zoom region, as a fraction of the slide on each side.
const MIN_ZOOM: f32 = 0.04;

impl Aids {
    /// Picks `aid`, or puts it down when it is the one in hand.
    pub fn toggle(&mut self, aid: Aid) {
        self.aid = if self.aid == aid { Aid::None } else { aid };
        self.laser = None;
        self.drag_from = None;
    }

    /// Erases the drawing on `page`.
    pub fn erase(&mut self, page: usize) {
        self.ink.remove(&page);
    }

    /// Something the audience sees on `page` besides the slide.
    pub fn shows_on(&self, page: usize) -> bool {
        self.laser.is_some() || self.ink.get(&page).is_some_and(|s| !s.is_empty()) || self.zoom.is_some_and(|(p, _)| p == page)
    }
}

fn to_frac(at: Pos2, slide: Rect) -> Pos2 {
    pos2(((at.x - slide.min.x) / slide.width().max(1.0)).clamp(0.0, 1.0), ((at.y - slide.min.y) / slide.height().max(1.0)).clamp(0.0, 1.0))
}

fn to_screen(f: Pos2, slide: Rect) -> Pos2 {
    pos2(slide.min.x + f.x * slide.width(), slide.min.y + f.y * slide.height())
}

/// The console's slide at `slide` on screen, showing `page`: the pointer works the aid in hand,
/// and what the audience sees of it is drawn over the slide.
pub(crate) fn console(ui: &mut egui::Ui, aids: &mut Aids, page: usize, slide: Rect) {
    let sense = match aids.aid {
        Aid::None => Sense::hover(),
        Aid::Laser => Sense::hover(),
        Aid::Pen | Aid::Zoom => Sense::drag(),
    };
    let resp = ui.interact(slide, egui::Id::unique("presenter-aids"), sense);
    let at = resp.hover_pos().or(resp.interact_pointer_pos());
    match aids.aid {
        Aid::None => aids.laser = None,
        Aid::Laser => {
            // Where the pointer is, over the slide and nothing drawn above it (a menu, a dialog);
            // gone when it leaves the window.
            let layer = ui.layer_id();
            let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|p| slide.contains(*p) && ui.ctx().layer_id_at(*p).is_none_or(|l| l == layer));
            aids.laser = pointer.map(|p| to_frac(p, slide));
            if aids.laser.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            }
        }
        Aid::Pen => {
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
            if let Some(p) = at.filter(|_| resp.dragged() || resp.drag_started()) {
                let f = to_frac(p, slide);
                let strokes = aids.ink.entry(page).or_default();
                if resp.drag_started() || strokes.is_empty() {
                    strokes.push(vec![f]);
                } else if let Some(stroke) = strokes.last_mut()
                    && stroke.last().is_none_or(|last| last.distance(f) > 0.002)
                {
                    stroke.push(f);
                }
            }
        }
        Aid::Zoom => {
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
            if resp.drag_started() {
                aids.drag_from = at.map(|p| to_frac(p, slide));
            }
            if resp.drag_stopped()
                && let (Some(from), Some(to)) = (aids.drag_from.take(), at.map(|p| to_frac(p, slide)))
            {
                let region = Rect::from_two_pos(from, to);
                if region.width() >= MIN_ZOOM && region.height() >= MIN_ZOOM {
                    aids.zoom = Some((page, region));
                }
            }
            if let (Some(from), Some(p)) = (aids.drag_from, at) {
                let r = Rect::from_two_pos(to_screen(from, slide), p);
                ui.painter().rect_stroke(r, CornerRadius::ZERO, Stroke::new(2.0, LASER), egui::StrokeKind::Outside);
            }
        }
    }
    // What the audience sees, on the console's slide too: the zoom's region outlined.
    if let Some((p, region)) = aids.zoom
        && p == page
    {
        let r = Rect::from_min_max(to_screen(region.min, slide), to_screen(region.max, slide));
        ui.painter().rect_stroke(r, CornerRadius::ZERO, Stroke::new(2.0, LASER), egui::StrokeKind::Outside);
    }
    paint_ink(ui.painter(), aids, page, slide, None);
    if let Some(f) = aids.laser {
        ui.painter().circle_filled(to_screen(f, slide), 5.0, LASER);
    }
}

/// Where fraction `f` of the slide is shown, the slide at `slide` on screen, or the zoom's
/// `(region, shown)` enlarged.
fn place(f: Pos2, slide: Rect, zoom: Option<(Rect, Rect)>) -> Pos2 {
    match zoom {
        Some((region, shown)) => {
            let g = pos2((f.x - region.min.x) / region.width().max(1e-6), (f.y - region.min.y) / region.height().max(1e-6));
            to_screen(g, shown)
        }
        None => to_screen(f, slide),
    }
}

fn paint_ink(painter: &egui::Painter, aids: &Aids, page: usize, slide: Rect, zoom: Option<(Rect, Rect)>) {
    let Some(strokes) = aids.ink.get(&page) else { return };
    let scale = zoom.map_or(1.0, |(region, _)| 1.0 / region.width().max(0.05));
    let width = (slide.width() / 300.0).clamp(1.5, 6.0) * scale.min(4.0);
    for stroke in strokes {
        let points: Vec<Pos2> = stroke.iter().map(|f| place(*f, slide, zoom)).collect();
        match points.as_slice() {
            [one] => {
                painter.circle_filled(*one, width / 2.0, INK);
            }
            _ => {
                painter.add(egui::Shape::line(points, Stroke::new(width, INK)));
            }
        }
    }
}

/// The audience's screen at `screen`, the slide drawn at `slide` from `texture` (`uv` its slide
/// part): the zoom's region enlarged in place of the slide, then the drawing and the laser.
pub(crate) fn audience(painter: &egui::Painter, aids: &Aids, page: usize, screen: Rect, slide: Rect, texture: Option<(egui::TextureId, Rect)>) {
    let zoom = aids.zoom.filter(|(p, _)| *p == page).map(|(_, region)| region);
    let zoom = zoom.map(|region| {
        let (w, h) = (region.width() * slide.width(), region.height() * slide.height());
        let k = (screen.width() / w.max(1.0)).min(screen.height() / h.max(1.0));
        let shown = Rect::from_center_size(screen.center(), vec2(w * k, h * k));
        painter.rect_filled(screen, CornerRadius::ZERO, Color32::BLACK);
        painter.rect_filled(shown, CornerRadius::ZERO, Color32::WHITE);
        if let Some((tex, uv)) = texture {
            let part = Rect::from_min_max(
                pos2(uv.min.x + region.min.x * uv.width(), uv.min.y + region.min.y * uv.height()),
                pos2(uv.min.x + region.max.x * uv.width(), uv.min.y + region.max.y * uv.height()),
            );
            painter.image(tex, shown, part, Color32::WHITE);
        }
        (region, shown)
    });
    paint_ink(painter, aids, page, slide, zoom);
    if let Some(f) = aids.laser {
        let at = place(f, slide, zoom);
        let r = (screen.height() / 110.0).clamp(5.0, 14.0);
        painter.circle_filled(at, r * 1.8, LASER.gamma_multiply(0.25));
        painter.circle_filled(at, r, LASER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_of_the_slide_lands_on_the_same_place_enlarged() {
        let slide = Rect::from_min_size(pos2(100.0, 50.0), vec2(400.0, 300.0));
        let region = Rect::from_min_max(pos2(0.5, 0.5), pos2(1.0, 1.0));
        let shown = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        // The region's corners go to the enlarged region's corners, its middle to its middle.
        assert_eq!(place(pos2(0.5, 0.5), slide, Some((region, shown))), shown.min);
        assert_eq!(place(pos2(1.0, 1.0), slide, Some((region, shown))), shown.max);
        assert_eq!(place(pos2(0.75, 0.75), slide, Some((region, shown))), shown.center());
        assert_eq!(place(pos2(0.5, 0.5), slide, None), slide.center());
    }
}
