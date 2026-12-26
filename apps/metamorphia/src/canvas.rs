//! The view of a source image with its control points.

use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, PointerButton, Pos2, Rect, Role, Sense, Stroke, TextureId, Ui, Vec2,
    WidgetInfo, pos2, vec2,
};
use metamorphia_core::{DVec2, MorphSpec, Side};

/// How close the pointer has to be to grab a point.
const GRAB_RADIUS: f32 = 10.0;

/// Zoom and position of a view. The default shows the whole image.
#[derive(Clone, Copy)]
pub struct View {
    /// Relative to the size at which the image fits.
    zoom: f32,
    /// Image position at the centre of the view, as a fraction of the image.
    centre: Vec2,
    dragged: Option<u32>,
}

impl Default for View {
    fn default() -> Self {
        Self { zoom: 1.0, centre: vec2(0.5, 0.5), dragged: None }
    }
}

pub enum Event {
    Add(DVec2),
    Select(u32),
    Move(u32, DVec2),
    Remove(u32),
}

/// Maps between image pixels and the screen.
#[derive(Clone, Copy)]
struct Mapping {
    origin: Pos2,
    scale: f32,
}

impl Mapping {
    fn new(view: &View, rect: Rect, size: Vec2) -> Self {
        let fit = (rect.width() / size.x).min(rect.height() / size.y);
        let scale = fit * view.zoom;
        Self { origin: rect.center() - view.centre * size * scale, scale }
    }

    fn to_screen(self, p: DVec2) -> Pos2 {
        self.origin + vec2(p.x as f32, p.y as f32) * self.scale
    }

    fn to_image(self, p: Pos2) -> DVec2 {
        let q = (p - self.origin) / self.scale;
        DVec2::new(f64::from(q.x), f64::from(q.y))
    }
}

pub fn show(
    ui: &mut Ui,
    rect: Rect,
    side: Side,
    view: &mut View,
    (texture, size): (TextureId, (usize, usize)),
    spec: &MorphSpec,
    selected: Option<u32>,
) -> Vec<Event> {
    let mut events = Vec::new();
    let limits = DVec2::new(size.0 as f64, size.1 as f64);
    let size = vec2(size.0 as f32, size.1 as f32);
    let response = ui.interact(rect, ui.scope_id().with(("canvas", side)), Sense::click_and_drag());
    let name = if side == Side::A { "Canvas A" } else { "Canvas B" };
    response.widget_info(|| WidgetInfo::labeled(Role::Canvas, true, name));

    // Zoom around the pointer.
    if let Some(pointer) = response.hover_pos() {
        let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
        let factor = (scroll * 0.005).exp() * pinch;
        if factor != 1.0 {
            let before = Mapping::new(view, rect, size).to_image(pointer);
            view.zoom = (view.zoom * factor).clamp(1.0, 64.0);
            let after = Mapping::new(view, rect, size).to_image(pointer);
            let shift = before - after;
            view.centre += vec2(shift.x as f32, shift.y as f32) / size;
        }
    }

    let mapping = Mapping::new(view, rect, size);
    let position = |p: &metamorphia_core::PointPair| if side == Side::A { p.a } else { p.b };
    let hit = |at: Pos2| {
        spec.pairs
            .iter()
            .map(|p| (p.id, mapping.to_screen(position(p)).distance(at)))
            .filter(|(_, d)| *d <= GRAB_RADIUS)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    };

    if response.drag_started_by(PointerButton::Primary) {
        view.dragged = ui.input(|i| i.pointer.press_origin()).and_then(hit);
        events.extend(view.dragged.map(Event::Select));
    }
    if response.dragged() {
        match view.dragged {
            Some(id) => {
                if let Some(p) = response.interact_pointer_pos() {
                    events.push(Event::Move(id, mapping.to_image(p).clamp(DVec2::ZERO, limits)));
                }
            }
            None => view.centre -= response.drag_delta() / (size * mapping.scale),
        }
    }
    if response.drag_stopped() {
        view.dragged = None;
    }
    // Keep the image in sight; at the smallest zoom it stays centred.
    let slack = 0.5 - 0.5 / view.zoom;
    view.centre = view.centre.clamp(Vec2::splat(0.5 - slack), Vec2::splat(0.5 + slack));

    if let Some(p) = response.interact_pointer_pos() {
        if response.clicked() {
            let at = mapping.to_image(p);
            match hit(p) {
                Some(id) => events.push(Event::Select(id)),
                None if at.cmpge(DVec2::ZERO).all() && at.cmple(limits).all() => events.push(Event::Add(at)),
                None => {}
            }
        } else if response.secondary_clicked() {
            events.extend(hit(p).map(Event::Remove));
        }
    }

    let mapping = Mapping::new(view, rect, size);
    let painter = ui.painter().with_clip_rect(rect);
    painter.image(
        texture,
        Rect::from_min_max(mapping.to_screen(DVec2::ZERO), mapping.to_screen(limits)),
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    for p in &spec.pairs {
        let at = mapping.to_screen(position(p));
        let colour = match (selected == Some(p.id), p.enabled) {
            (true, _) => Color32::from_rgb(255, 170, 40),
            (false, true) => Color32::WHITE,
            (false, false) => Color32::GRAY,
        };
        // A dark rim under the light ring shows on any image.
        painter.circle_stroke(at, 5.5, Stroke::new(4.0, Color32::from_black_alpha(170)));
        painter.circle_stroke(at, 5.5, Stroke::new(2.0, colour));
        let (corner, label) = (at + vec2(8.0, -8.0), (u64::from(p.id) + 1).to_string());
        painter.text(corner + vec2(1.0, 1.0), Align2::LEFT_BOTTOM, &label, FontId::proportional(13.0), Color32::BLACK);
        painter.text(corner, Align2::LEFT_BOTTOM, label, FontId::proportional(13.0), colour);
    }

    if let Some(p) = response.hover_pos() {
        let over = hit(p).is_some();
        ui.set_cursor_icon(match (view.dragged, over, response.dragged()) {
            (Some(_), ..) => CursorIcon::Grabbing,
            (None, true, _) => CursorIcon::Grab,
            (None, false, true) => CursorIcon::AllScroll,
            (None, false, false) => CursorIcon::Crosshair,
        });
    }
    events
}

/// Paints a texture as large as fits, centred.
pub fn show_fitted(ui: &Ui, rect: Rect, texture: TextureId, size: Vec2) {
    let mapping = Mapping::new(&View::default(), rect, size);
    ui.painter().image(
        texture,
        Rect::from_min_size(mapping.origin, size * mapping.scale),
        egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}
