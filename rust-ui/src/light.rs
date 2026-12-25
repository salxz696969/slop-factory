//! The light that moves over the words of what an agent does right now, as in the web app.

use crate::theme::tint;
use eframe::egui::{Color32, Galley, Painter, Pos2, Rect, Ui, pos2, vec2};
use std::sync::Arc;
use std::time::Duration;

const WIDTH: f32 = 72.0;
const TIME: f64 = 2.2;
/// So many pictures for one way over the words: enough to look smooth, and few enough to cost little.
const STEPS: f64 = 30.0;
const SLICES: usize = 12;

/// How bright the light is at a part of its width.
fn strength(at: f32) -> f32 {
    const POINTS: [(f32, f32); 7] =
        [(0.0, 0.0), (0.15, 0.12), (0.35, 0.55), (0.5, 1.0), (0.65, 0.55), (0.85, 0.12), (1.0, 0.0)];
    let next = POINTS.iter().position(|(place, _)| *place >= at).unwrap_or(POINTS.len() - 1).max(1);
    let ((from, low), (to, high)) = (POINTS[next - 1], POINTS[next]);
    low + (high - low) * ((at - from) / (to - from)).clamp(0.0, 1.0)
}

/// Where the light begins at this time, over something that is `width` wide.
fn place(time: f64, width: f32) -> f32 {
    let step = (time.rem_euclid(TIME) / TIME * STEPS).floor() / STEPS;
    step as f32 * (width + WIDTH) - WIDTH
}

/// Draws the light over words that are there already, and asks for the next picture of it.
pub fn over(ui: &Ui, at: Pos2, words: &Arc<Galley>, color: Color32) {
    let hidden = ui.input(|input| {
        let window = input.viewport();
        window.minimized == Some(true) || window.occluded == Some(true)
    });
    if hidden {
        return;
    }
    let left = at.x + place(ui.input(|input| input.time), words.size().x);
    for slice in 0..SLICES {
        let from = left + slice as f32 * WIDTH / SLICES as f32;
        let part = Rect::from_min_size(pos2(from, at.y - 4.0), vec2(WIDTH / SLICES as f32, words.size().y + 8.0));
        let painter: Painter = ui.painter().with_clip_rect(part.intersect(ui.clip_rect()));
        let bright = strength((slice as f32 + 0.5) / SLICES as f32);
        painter.galley_with_override_text_color(at, words.clone(), tint(color, bright));
    }
    ui.ctx().request_repaint_after(Duration::from_secs_f64(TIME / STEPS));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_goes_from_before_the_words_to_their_end() {
        assert_eq!(place(0.0, 100.0), -WIDTH);
        assert!(place(TIME - 0.01, 100.0) > 90.0);
        assert_eq!(place(TIME, 100.0), -WIDTH);
        assert_eq!((strength(0.0), strength(0.5), strength(1.0)), (0.0, 1.0, 0.0));
        assert!((strength(0.25) - 0.335).abs() < 0.001);
    }
}
