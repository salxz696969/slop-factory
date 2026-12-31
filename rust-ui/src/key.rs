//! Buttons. The main one is a key: a cap that stands in its case and goes down when it is pressed. The person chooses
//! under "Look" how high it is. All other buttons are flat.

use crate::look::{self, Keys};
use crate::motion;
use crate::theme::{self, mix, tint};
use eframe::egui::{
    self, Color32, CornerRadius, Mesh, Painter, Rect, Response, Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};

/// How far a cap stands above its case.
fn height(keys: Keys, rect: Rect) -> f32 {
    match keys {
        Keys::Caps if rect.height() < 26.0 => 2.0,
        Keys::Caps => 3.0,
        Keys::Low => 1.5,
        Keys::Flat => 0.0,
    }
}

fn mark_of(response: &Response) -> egui::Id {
    response.id.with("key height")
}

/// How far `motion::press` moves a button down. Nothing for one that is no key.
pub fn travel(ui: &Ui, response: &Response) -> Option<f32> {
    ui.ctx().data(|data| data.get_temp::<f32>(mark_of(response))).filter(|height| *height > 0.0)
}

/// The color of a button that the mouse is near to.
fn lit(ui: &Ui, response: &Response, cap: Color32) -> Color32 {
    let near = motion::lit(ui, response, response.hovered() && ui.is_enabled());
    let towards = if theme::luminance(cap) > 0.55 && !look::is_dark() { Color32::BLACK } else { Color32::WHITE };
    mix(towards, 0.09 * near, cap)
}

/// A flat button in the color `cap`. What stands on it is painted after it, in the middle of `rect`.
pub fn key(ui: &Ui, response: &Response, rect: Rect, radius: f32, cap: Color32) {
    theme::fill(ui.painter(), rect, radius, lit(ui, response, cap));
    crate::keyboard::ring(ui.painter(), response, radius);
}

/// The same without a mouse: labels of keys, the chosen one of a few.
pub fn still(painter: &Painter, rect: Rect, radius: f32, cap: Color32) {
    theme::fill(painter, rect, radius, cap);
}

/// A key in the color `cap`. `motion::press` moves what is painted after it down with it.
pub fn cap(ui: &Ui, response: &Response, rect: Rect, radius: f32, cap: Color32) {
    let keys = look::current().keys;
    if keys == Keys::Flat {
        return key(ui, response, rect, radius, cap);
    }
    let up = height(keys, rect);
    ui.ctx().data_mut(|data| data.insert_temp(mark_of(response), up));
    let held = motion::shows(ui.ctx(), response.id.with("held"), motion::is_held(response), motion::COLORS);
    build(ui.painter(), rect, radius, lit(ui, response, cap), up * (1.0 - held));
    crate::keyboard::ring(ui.painter(), response, radius);
}

/// A key as it looks with this choice, for the page where the choice is made.
pub fn sample(painter: &Painter, rect: Rect, radius: f32, cap: Color32, keys: Keys) {
    match keys {
        Keys::Flat => theme::fill(painter, rect, radius, cap),
        _ => build(painter, rect, radius, cap, height(keys, rect)),
    }
}

/// A cap with thick round walls and a top that is hollow like the inside of a ball.
fn build(painter: &Painter, rect: Rect, radius: f32, cap: Color32, up: f32) {
    let dark = look::is_dark();
    let round = theme::bend(rect, radius + 2.0);
    let wall = mix(cap, 0.62, Color32::BLACK);
    let rim = mix(cap, if dark { 0.4 } else { 0.5 }, Color32::BLACK);
    let case = rect.with_max_y(rect.bottom() + up);
    painter.rect(case, CornerRadius::same(round as u8), wall, Stroke::new(1.0, rim), StrokeKind::Outside);
    let top = Rect::from_min_max(rect.min + vec2(2.0, 1.0), rect.max - vec2(2.0, 2.0));
    let inner = (round - 2.0).max(1.0);
    painter.rect_filled(top, CornerRadius::same(inner as u8), cap);
    // The hollow: a little darker above, and light on the lower edge.
    let hollow = top.shrink2(vec2(inner * 0.6, 1.0));
    let mut mesh = Mesh::default();
    let shade = tint(Color32::BLACK, 0.1);
    let light = tint(Color32::WHITE, if dark { 0.14 } else { 0.22 });
    for (corner, color) in [
        (hollow.left_top(), shade),
        (hollow.right_top(), shade),
        (hollow.left_bottom(), light),
        (hollow.right_bottom(), light),
    ] {
        mesh.colored_vertex(corner, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    painter.add(Shape::mesh(mesh));
    let shine = Rect::from_min_max(top.min + vec2(inner * 0.8, 0.0), pos2(top.right() - inner * 0.8, top.top() + 1.0));
    painter.rect_filled(shine, 0.5, tint(Color32::WHITE, if dark { 0.35 } else { 0.55 }));
}

/// The main button of a place, with its words or icon in `theme::on_primary`.
pub fn main(ui: &Ui, response: &Response, rect: Rect, radius: f32) {
    cap(ui, response, rect, radius, theme::primary());
}

/// A button in the usual gray of where it stands.
pub fn plain(ui: &Ui, response: &Response, rect: Rect, radius: f32) {
    key(ui, response, rect, radius, theme::controls(ui.painter()).0);
}
