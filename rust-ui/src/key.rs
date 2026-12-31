//! Buttons as keys: a cap that stands in its case and goes down when it is pressed. The person chooses under
//! "Look" how high they are.

use crate::look::{self, Keys};
use crate::motion;
use crate::theme::{self, mix, tint};
use eframe::egui::{Color32, CornerRadius, Painter, Rect, Response, Stroke, StrokeKind, Ui, pos2, vec2};

/// How far a cap stands above the foot of its case.
fn height(rect: Rect) -> f32 {
    match look::current().keys {
        Keys::Caps if rect.height() < 22.0 => 2.0,
        Keys::Caps if rect.height() < 40.0 => 3.0,
        Keys::Caps => 4.0,
        Keys::Low => 1.5,
        Keys::Flat => 0.0,
    }
}

fn mark_of(response: &Response) -> eframe::egui::Id {
    response.id.with("key height")
}

/// How far `motion::press` moves a button down. Nothing for one that is no key.
pub fn travel(ui: &Ui, response: &Response) -> Option<f32> {
    ui.ctx().data(|data| data.get_temp::<f32>(mark_of(response))).filter(|height| *height > 0.0)
}

/// A button in the color `cap`. What stands on it is painted after it, in the middle of `rect`, and then
/// `motion::press` moves all of it down.
pub fn key(ui: &Ui, response: &Response, rect: Rect, radius: f32, cap: Color32) {
    let near = motion::lit(ui, response, response.hovered() && ui.is_enabled());
    let up = height(rect);
    ui.ctx().data_mut(|data| data.insert_temp(mark_of(response), up));
    let held = motion::shows(ui.ctx(), response.id.with("held"), motion::is_held(response), motion::COLORS);
    let cap = if look::current().keys == Keys::Flat { cap } else { cap_of(cap) };
    let towards = if theme::luminance(cap) > 0.55 && !look::is_dark() { Color32::BLACK } else { Color32::WHITE };
    let cap = mix(towards, 0.09 * near, cap);
    stand(ui.painter(), rect, radius, cap, up * (1.0 - held));
    crate::keyboard::ring(ui.painter(), response, radius);
}

/// The same without a mouse: labels of keys, the chosen one of a few.
pub fn still(painter: &Painter, rect: Rect, radius: f32, cap: Color32) {
    let cap = if look::current().keys == Keys::Flat { cap } else { cap_of(cap) };
    stand(painter, rect, radius, cap, height(rect).min(2.0));
}

/// A key as it looks with this choice, for the page where the choice is made.
pub fn sample(painter: &Painter, rect: Rect, radius: f32, cap: Color32, keys: Keys) {
    let up = match keys {
        Keys::Caps => 4.0,
        Keys::Low => 1.5,
        Keys::Flat => return theme::fill(painter, rect, radius, cap),
    };
    build(painter, rect, radius, cap, up);
}

fn stand(painter: &Painter, rect: Rect, radius: f32, cap: Color32, up: f32) {
    if look::current().keys == Keys::Flat {
        return theme::fill(painter, rect, radius, cap);
    }
    build(painter, rect, radius, cap, up);
}

/// On a light window a gray key is nearly white: its case and its line already say that it can be pressed.
fn cap_of(cap: Color32) -> Color32 {
    let gray = [theme::control_rest(), theme::popup_control(), theme::popup_active(), theme::control_hover()];
    if !look::is_dark() && gray.contains(&cap) { mix(Color32::WHITE, 0.72, cap) } else { cap }
}

fn build(painter: &Painter, rect: Rect, radius: f32, cap: Color32, up: f32) {
    let dark = look::is_dark();
    let round = CornerRadius::same(theme::bend(rect, radius) as u8);
    let wall = mix(cap, if dark { 0.55 } else { 0.72 }, if dark { Color32::BLACK } else { theme::ink() });
    let case = rect.with_max_y(rect.bottom() + up);
    painter.rect(case, round, wall, Stroke::new(1.0, rim(cap)), StrokeKind::Outside);
    painter.rect_filled(rect, round, cap);
    // The light from above on the edge of the cap.
    let inset = f32::from(round.nw).min(rect.width() / 2.0).max(3.0) * 0.8;
    let shine = Rect::from_min_max(rect.min + vec2(inset, 1.0), pos2(rect.right() - inset, rect.top() + 2.0));
    painter.rect_filled(shine, 0.5, tint(Color32::WHITE, if dark { 0.2 } else { 0.55 }));
}

/// The line around a key. On a dark window it is darker than all of it, on a light one it is the ink of the theme.
fn rim(cap: Color32) -> Color32 {
    if look::is_dark() { theme::ink() } else { mix(theme::ink(), 0.62, cap) }
}

/// A round or square button of the main color, with its words or icon in `theme::on_primary`.
pub fn main(ui: &Ui, response: &Response, rect: Rect, radius: f32) {
    key(ui, response, rect, radius, theme::primary());
}

/// A button in the usual gray of where it stands.
pub fn plain(ui: &Ui, response: &Response, rect: Rect, radius: f32) {
    key(ui, response, rect, radius, theme::controls(ui.painter()).0);
}
