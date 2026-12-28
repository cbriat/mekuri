//! View ▸ Rulers and guides, and View ▸ Loupe, drawn over the page view.
//!
//! The rulers run along the top and left of the view and measure the page under the pointer (or
//! the current one) from its top-left corner, in the unit Preferences chooses. Dragging out of a
//! ruler makes a guide: a line across every page at that distance from its edge, for lining
//! things up. Dragging a guide moves it, and dragging it back onto its ruler removes it. The loupe
//! shows the page around the pointer three times larger, drawn sharp for that size.

use egui::{Align2, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, pos2, vec2};
use pdfcraft_render::{PageRenderer, RenderRequest, Tile};

use crate::PdfCraftApp;
use crate::theme::{self, Tokens};

/// The rulers' width.
const BAND: f32 = 18.0;
/// How much larger the loupe shows the page than the view does.
const LOUPE_ZOOM: f32 = 3.0;
const LOUPE_SIZE: egui::Vec2 = egui::Vec2::new(240.0, 170.0);

/// A guide: a line across the pages at `at` points from their left (vertical) or top edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    pub vertical: bool,
    pub at: f32,
}

/// The loupe's last render: what it shows and the texture it shows it with.
pub(crate) struct LoupeCache {
    doc: pdfcraft_engine::DocId,
    generation: u64,
    renderer: PageRenderer,
    key: (usize, i64, i64, i64),
    texture: Option<egui::TextureHandle>,
}

impl LoupeCache {
    /// Whether the loupe has something to show.
    pub(crate) fn shown(&self) -> bool {
        self.texture.is_some()
    }
}

/// A step between labelled ticks, in the ruler's unit, that puts them at least 50 points of
/// screen apart.
fn major_step(per_unit_px: f32) -> f32 {
    let mut step = 1e-3_f32;
    for _ in 0..40 {
        for m in [1.0, 2.0, 5.0] {
            if step * m * per_unit_px >= 50.0 {
                return step * m;
            }
        }
        step *= 10.0;
    }
    step
}

fn number(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The page the rulers measure: the one under the pointer, else the current one, else the first shown.
fn reference_page(view: &crate::DocView, pointer: Option<Pos2>) -> Option<(usize, crate::canvas::PageXform)> {
    let xforms = view.page_xforms();
    pointer
        .and_then(|p| xforms.iter().find(|(_, xf)| xf.rect.contains(p)).copied())
        .or_else(|| xforms.iter().find(|(p, _)| *p == view.current).copied())
        .or_else(|| xforms.first().copied())
}

/// Draw the rulers, guides and loupe for view `index`, after its pages.
pub(crate) fn overlay(app: &mut PdfCraftApp, index: usize, ui: &mut egui::Ui) {
    let (rulers, loupe) = (app.rulers, app.loupe);
    if !rulers && !loupe {
        return;
    }
    let Some(view) = app.views.get(index) else { return };
    if view.organize || view.presentation.is_some() {
        return;
    }
    let pointer = ui.ctx().pointer_hover_pos().filter(|p| view.viewport_rect().contains(*p));
    if rulers {
        rulers_and_guides(app, index, pointer, ui);
    }
    if loupe {
        show_loupe(app, index, pointer, ui);
    }
}

fn rulers_and_guides(app: &mut PdfCraftApp, index: usize, pointer: Option<Pos2>, ui: &mut egui::Ui) {
    let t = Tokens::get(ui.ctx());
    let units = app.units;
    let view = &mut app.views[index];
    let viewport = view.viewport_rect();
    let Some((_, xf)) = reference_page(view, pointer) else { return };
    // The view turned a quarter or half: distances along the screen aren't along the page's sides.
    if xf.rot != 0 {
        return;
    }
    let px_per_pt = xf.rect.width() / xf.pw.max(1e-3);
    let per_point = units.per_point() as f32;
    let px_per_unit = px_per_pt / per_point;
    let top = Rect::from_min_max(viewport.min, pos2(viewport.right(), viewport.top() + BAND));
    let left = Rect::from_min_max(pos2(viewport.left(), viewport.top() + BAND), pos2(viewport.left() + BAND, viewport.bottom()));
    let painter = ui.painter().with_clip_rect(viewport);
    painter.rect_filled(top, 0.0, t.chrome);
    painter.rect_filled(left, 0.0, t.chrome);
    painter.rect_filled(Rect::from_min_size(viewport.min, vec2(BAND, BAND)), 0.0, t.chrome);
    painter.line_segment([top.left_bottom(), top.right_bottom()], Stroke::new(1.0, t.border));
    painter.line_segment([left.right_top(), left.right_bottom()], Stroke::new(1.0, t.border));
    let major = major_step(px_per_unit);
    let minor = if major * px_per_unit / 5.0 >= 6.0 { major / 5.0 } else { major / 2.0 };
    let font = theme::regular(9.0);
    // Along the top: distances from the page's left edge.
    let first = ((top.left() - xf.rect.left()) / px_per_unit / minor).floor() as i64;
    let last = ((top.right() - xf.rect.left()) / px_per_unit / minor).ceil() as i64;
    for k in first.max(-100_000)..=last.min(100_000) {
        let v = k as f32 * minor;
        let x = xf.rect.left() + v * px_per_unit;
        if x < top.left() + BAND {
            continue;
        }
        let is_major = ((v / major) - (v / major).round()).abs() < 1e-3;
        let h = if is_major { BAND * 0.6 } else { BAND * 0.3 };
        painter.line_segment([pos2(x, top.bottom()), pos2(x, top.bottom() - h)], Stroke::new(1.0, t.text_muted));
        if is_major {
            painter.text(pos2(x + 2.0, top.top() + 1.0), Align2::LEFT_TOP, number(v), font.clone(), t.text_muted);
        }
    }
    // Down the left: distances from the page's top edge.
    let first = ((left.top() - xf.rect.top()) / px_per_unit / minor).floor() as i64;
    let last = ((left.bottom() - xf.rect.top()) / px_per_unit / minor).ceil() as i64;
    for k in first.max(-100_000)..=last.min(100_000) {
        let v = k as f32 * minor;
        let y = xf.rect.top() + v * px_per_unit;
        if y < left.top() {
            continue;
        }
        let is_major = ((v / major) - (v / major).round()).abs() < 1e-3;
        let w = if is_major { BAND * 0.6 } else { BAND * 0.3 };
        painter.line_segment([pos2(left.right(), y), pos2(left.right() - w, y)], Stroke::new(1.0, t.text_muted));
        if is_major {
            painter.text(pos2(left.left() + 1.0, y + 2.0), Align2::LEFT_TOP, number(v), font.clone(), t.text_muted);
        }
    }
    // Where the pointer is, on both rulers.
    if let Some(p) = pointer {
        painter.line_segment([pos2(p.x, top.top()), pos2(p.x, top.bottom())], Stroke::new(1.0, t.accent));
        painter.line_segment([pos2(left.left(), p.y), pos2(left.right(), p.y)], Stroke::new(1.0, t.accent));
    }
    // The guides, across every page shown.
    let xforms = view.page_xforms();
    let guide_stroke = Stroke::new(1.0, t.accent);
    for g in &view.guides {
        for (_, pxf) in xforms.iter().filter(|(_, x)| x.rot == 0) {
            let s = pxf.rect.width() / pxf.pw.max(1e-3);
            if g.vertical {
                let x = pxf.rect.left() + g.at * s;
                painter.line_segment([pos2(x, pxf.rect.top()), pos2(x, pxf.rect.bottom())], guide_stroke);
            } else {
                let y = pxf.rect.top() + g.at * s;
                painter.line_segment([pos2(pxf.rect.left(), y), pos2(pxf.rect.right(), y)], guide_stroke);
            }
        }
    }
    // Drag out of a ruler for a new guide; drag a guide (on the reference page) to move it.
    let to_page = |p: Pos2, vertical: bool| if vertical { (p.x - xf.rect.left()) / px_per_pt } else { (p.y - xf.rect.top()) / px_per_pt };
    let id = egui::Id::unique("rulers").with(index);
    for (band, vertical) in [(top, false), (left, true)] {
        let resp = ui.interact(band, id.with(vertical), Sense::drag());
        let resp = resp.on_hover_cursor(if vertical { CursorIcon::ResizeHorizontal } else { CursorIcon::ResizeVertical });
        if resp.drag_started()
            && let Some(p) = resp.interact_pointer_pos()
        {
            view.guides.push(Guide { vertical, at: to_page(p, vertical) });
            view.guide_drag = Some(view.guides.len() - 1);
        }
    }
    for (i, g) in view.guides.iter().enumerate() {
        let strip = if g.vertical {
            let x = xf.rect.left() + g.at * px_per_pt;
            Rect::from_min_max(pos2(x - 3.0, xf.rect.top()), pos2(x + 3.0, xf.rect.bottom()))
        } else {
            let y = xf.rect.top() + g.at * px_per_pt;
            Rect::from_min_max(pos2(xf.rect.left(), y - 3.0), pos2(xf.rect.right(), y + 3.0))
        };
        let resp = ui.interact(strip.intersect(viewport), id.with(("guide", i)), Sense::drag());
        let resp = resp.on_hover_cursor(if g.vertical { CursorIcon::ResizeHorizontal } else { CursorIcon::ResizeVertical });
        if resp.drag_started() {
            view.guide_drag = Some(i);
        }
    }
    if let Some(i) = view.guide_drag {
        let (down, at) = ui.input(|input| (input.pointer.primary_down(), input.pointer.interact_pos()));
        if let (Some(g), Some(p)) = (view.guides.get_mut(i), at) {
            g.at = to_page(p, g.vertical);
            if !down {
                // Let go over its ruler: the guide goes.
                let over_ruler =
                    if g.vertical { left.contains(p) || p.x < viewport.left() + BAND } else { top.contains(p) || p.y < viewport.top() + BAND };
                if over_ruler {
                    view.guides.remove(i);
                }
                view.guide_drag = None;
            }
        } else if !down {
            view.guide_drag = None;
        }
        ui.ctx().request_repaint();
    }
}

fn show_loupe(app: &mut PdfCraftApp, index: usize, pointer: Option<Pos2>, ui: &mut egui::Ui) {
    let t = Tokens::get(ui.ctx());
    let Some(p) = pointer else { return };
    let view = &app.views[index];
    let Some((page, xf)) = view.page_xforms().into_iter().find(|(_, xf)| xf.rect.contains(p)) else { return };
    let Some(doc) = app.session.get(view.id) else { return };
    let Some(info) = doc.info.pages.get(page) else { return };
    let ppp = ui.ctx().pixels_per_point();
    let px_per_pt = xf.rect.width().max(xf.rect.height()) / xf.pw.max(xf.ph).max(1e-3);
    let scale = px_per_pt * ppp * LOUPE_ZOOM;
    // The view rotation turns the page on screen; the loupe shows it as the document has it.
    let (vx, vy) = xf.screen_to_view(p);
    let (w, h) = ((LOUPE_SIZE.x * ppp) as u32, (LOUPE_SIZE.y * ppp) as u32);
    let (cx, cy) = ((vx * scale) as i64, (vy * scale) as i64);
    // The tile stays on the page: near an edge the loupe shows the page's edge, not past it.
    let (page_w, page_h) = ((info.width * scale) as i64, (info.height * scale) as i64);
    let (w, h) = (w.min(page_w.max(1) as u32), h.min(page_h.max(1) as u32));
    let x = (cx - i64::from(w) / 2).clamp(0, (page_w - i64::from(w)).max(0));
    let y = (cy - i64::from(h) / 2).clamp(0, (page_h - i64::from(h)).max(0));
    let key = (page, x, y, (scale * 100.0) as i64);
    let generation = doc.edit_generation();
    let stale = app.loupe_cache.as_ref().is_none_or(|c| c.doc != doc.id || c.generation != generation);
    if stale {
        app.loupe_cache = Some(LoupeCache {
            doc: doc.id,
            generation,
            renderer: PageRenderer::new(doc.display.clone(), app.session.render_config(doc.id).unwrap_or_default()),
            key: (usize::MAX, 0, 0, 0),
            texture: None,
        });
    }
    let Some(cache) = app.loupe_cache.as_mut() else { return };
    if cache.key != key {
        cache.key = key;
        let out = cache.renderer.render(RenderRequest { page, scale, tile: Some(Tile { x: x as u32, y: y as u32, w, h }), ..Default::default() });
        cache.texture = (out.error.is_none() && out.width > 0 && out.height > 0).then(|| {
            let image = egui::ColorImage::from_rgba_premultiplied([out.width as usize, out.height as usize], &out.rgba);
            ui.ctx().load_texture("loupe", image, egui::TextureOptions::LINEAR)
        });
    }
    let Some(texture) = cache.texture.as_ref() else { return };
    let viewport = app.views[index].viewport_rect();
    // In the corner away from the pointer.
    let right = p.x < viewport.center().x;
    let at = if right {
        pos2(viewport.right() - LOUPE_SIZE.x - 16.0, viewport.bottom() - LOUPE_SIZE.y - 16.0)
    } else {
        viewport.left_bottom() + vec2(16.0 + BAND, -LOUPE_SIZE.y - 16.0)
    };
    let frame = Rect::from_min_size(at, LOUPE_SIZE);
    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("loupe")));
    painter.rect_filled(frame.expand(1.0), 4.0, t.border);
    let shown = vec2(texture.size()[0] as f32, texture.size()[1] as f32) / ppp;
    painter.rect_filled(frame, 3.0, Color32::WHITE);
    painter.image(
        texture.id(),
        Rect::from_min_size(frame.min, shown.min(LOUPE_SIZE)),
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    painter.text(frame.left_top() + vec2(6.0, 4.0), Align2::LEFT_TOP, format!("{}×", LOUPE_ZOOM as u32), theme::medium(11.0), t.accent_text);
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
}

impl PdfCraftApp {
    /// Whether the loupe shows a part of a page now (tests, automation).
    pub fn loupe_shown(&self) -> bool {
        self.loupe_cache.as_ref().is_some_and(LoupeCache::shown)
    }
}
