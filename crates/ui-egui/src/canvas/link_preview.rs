//! Link previews: resting the pointer on a link to another place in the document (a citation, an
//! equation, a figure, a footnote) shows that place in a small window beside it, without going
//! there. The strip of the target page from the link's destination down is drawn on a thread of
//! its own, so a large document never holds up the frame.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use egui::{Pos2, Vec2};
use pdfcraft_render::{DestView, DocInfo, PageRenderer, RenderConfig, RenderRequest, Tile};

/// How long the pointer rests on a link before its preview shows, seconds.
const DELAY: f64 = 0.35;
/// The strip of the target page shown, points.
const STRIP: f32 = 190.0;
/// Pixels per point it is drawn at.
const SCALE: f32 = 2.0;
/// The preview's width on screen, points.
const WIDTH: f32 = 420.0;

#[derive(Default)]
pub(crate) struct LinkPreview {
    /// The page and the strip's top (view space) being shown, and since when the pointer rests.
    target: Option<(usize, i32, f64)>,
    state: State,
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Drawing(Receiver<Option<egui::ColorImage>>),
    Ready(egui::TextureHandle),
    Failed,
}

/// The top of the strip a destination shows on its page, in view space (points from the top).
fn strip_top(info: &DocInfo, page: usize, dest: DestView) -> f32 {
    let Some(p) = info.pages.get(page) else { return 0.0 };
    let user_top = match dest {
        DestView::Xyz { top: Some(t), .. } | DestView::FitH { top: Some(t) } => Some(t),
        DestView::FitR { rect } => Some(rect[3]),
        _ => None,
    };
    // A little above the destination, as a reader's eye lands just above a target.
    user_top.map_or(0.0, |t| (p.user_to_view(0.0, t)[1] - 12.0).clamp(0.0, (p.height - STRIP).max(0.0)))
}

impl LinkPreview {
    /// Show the preview of `hovered` (the pointer, and the link's target page and destination),
    /// or nothing when the pointer isn't on such a link.
    pub(crate) fn show(
        &mut self,
        ui: &egui::Ui,
        bytes: &Arc<Vec<u8>>,
        password: Option<&str>,
        info: &DocInfo,
        hovered: Option<(Pos2, usize, DestView)>,
    ) {
        let Some((at, page, dest)) = hovered.filter(|(_, page, _)| *page < info.pages.len()) else {
            *self = Self::default();
            return;
        };
        let now = ui.input(|i| i.time);
        let top = strip_top(info, page, dest);
        let key = (page, (top / 4.0).round() as i32);
        if self.target.map(|(p, t, _)| (p, t)) != Some(key) {
            *self = Self { target: Some((key.0, key.1, now)), state: State::Idle };
        }
        let since = self.target.map_or(now, |(_, _, s)| s);
        if now - since < DELAY {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(DELAY - (now - since)));
            return;
        }
        if matches!(self.state, State::Idle) {
            let (sender, receiver) = std::sync::mpsc::channel();
            let (bytes, password) = (bytes.clone(), password.map(Arc::<str>::from));
            let (width, height) = info.pages.get(page).map_or((0.0, 0.0), |p| (p.width, p.height));
            let ctx = ui.ctx().clone();
            let draw = move || {
                let mut renderer = PageRenderer::new(bytes, RenderConfig { password, ..Default::default() });
                let strip = STRIP.min(height - top).max(1.0);
                let tile = Tile { x: 0, y: (top * SCALE) as u32, w: (width * SCALE).max(1.0) as u32, h: (strip * SCALE) as u32 };
                let shown = renderer.render(RenderRequest { page, scale: SCALE, tile: Some(tile), ..Default::default() });
                let image = shown
                    .error
                    .is_none()
                    .then(|| egui::ColorImage::from_rgba_premultiplied([shown.width as usize, shown.height as usize], &shown.rgba));
                let _ = sender.send(image.filter(|i| i.width() > 0 && i.height() > 0));
                ctx.request_repaint();
            };
            self.state = match std::thread::Builder::new().name("mekuri-link-preview".into()).spawn(draw) {
                Ok(_) => State::Drawing(receiver),
                Err(_) => State::Failed,
            };
        }
        if let State::Drawing(receiver) = &self.state {
            self.state = match receiver.try_recv() {
                Ok(Some(image)) => State::Ready(ui.ctx().load_texture("link-preview", image, egui::TextureOptions::LINEAR)),
                Ok(None) | Err(TryRecvError::Disconnected) => State::Failed,
                Err(TryRecvError::Empty) => return,
            };
        }
        let State::Ready(texture) = &self.state else { return };
        let size = texture.size_vec2();
        let shown = Vec2::new(WIDTH, WIDTH * size.y / size.x.max(1.0));
        // Beside the pointer, kept inside the window.
        let screen = ui.ctx().content_rect();
        let mut pos = at + Vec2::new(16.0, 18.0);
        if pos.x + shown.x + 16.0 > screen.right() {
            pos.x = (at.x - shown.x - 16.0).max(screen.left());
        }
        if pos.y + shown.y + 40.0 > screen.bottom() {
            pos.y = (at.y - shown.y - 50.0).max(screen.top());
        }
        egui::Area::new(egui::Id::unique("link-preview")).order(egui::Order::Tooltip).fixed_pos(pos).interactable(false).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.label(egui::RichText::new(crate::i18n::fmt(tl!("Page {page}"), &[("page", &(page + 1).to_string())])).small().weak());
                let image = egui::Image::new((texture.id(), shown)).bg_fill(egui::Color32::WHITE);
                ui.add(image).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, tl!("Link preview")));
            });
        });
    }
}
