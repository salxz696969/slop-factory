//! Buttons. Each is a piece of glass in its color, with light on its edge.

use crate::theme::{self, mix};
use crate::{glass, look, motion};
use eframe::egui::{Color32, Painter, Rect, Response, Ui};

/// A button in the color `cap`. What stands on it is painted after it, in the middle of `rect`.
pub fn key(ui: &Ui, response: &Response, rect: Rect, radius: f32, cap: Color32) {
    let near = motion::lit(ui, response, response.hovered() && ui.is_enabled());
    let towards = if theme::luminance(cap) > 0.55 && !look::is_dark() { Color32::BLACK } else { Color32::WHITE };
    theme::fill(ui.painter(), rect, radius, mix(towards, 0.09 * near, cap));
    glass::button(ui.painter(), rect, radius, near);
    crate::keyboard::ring(ui.painter(), response, radius);
}

/// The same without a mouse: labels of keys, the chosen one of a few.
pub fn still(painter: &Painter, rect: Rect, radius: f32, cap: Color32) {
    theme::fill(painter, rect, radius, cap);
    glass::edge(painter, rect, radius);
}

/// The main button of a place, with its words or icon in `theme::on_primary`.
pub fn main(ui: &Ui, response: &Response, rect: Rect, radius: f32) {
    key(ui, response, rect, radius, theme::primary());
}

/// A button in the usual gray of where it stands.
pub fn plain(ui: &Ui, response: &Response, rect: Rect, radius: f32) {
    key(ui, response, rect, radius, theme::controls(ui.painter()).0);
}
