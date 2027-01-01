//! Glass: an edge that catches light at the upper left and once more at the lower right, a little shine from above, and
//! for what opens over the window, a blurred picture of what lies behind it.

use crate::theme::{self, tint};
use crate::{look, scene};
use eframe::egui::epaint::{self, RectShape, Vertex, WHITE_UV};
use eframe::egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, Vec2, lerp, pos2, vec2};
use eframe::egui_glow::blur;

/// The least that a menu or a dialog covers of what is behind it.
const OPENED: f32 = 0.56;

/// How bright the light is at a place of the edge. `up` is 1 where the edge looks up and -1 where it looks down.
fn light(rect: Rect, at: Pos2, up: f32) -> f32 {
    let along = ((at.x - rect.left()) / rect.width() + (at.y - rect.top()) / rect.height()) / 2.0;
    let first = (1.0 - along / 0.62).clamp(0.0, 1.0).powf(1.4) * (0.7 + 0.3 * up.max(0.0));
    let second = ((along - 0.66) / 0.34).clamp(0.0, 1.0).powi(2) * 0.55;
    (first + second + 0.16 * up.max(0.0)).min(1.0)
}

/// A line inside the edge whose color is asked for at each place. egui only knows lines of one color.
fn ring(rect: Rect, radius: f32, width: f32, soft: f32, color: impl Fn(Pos2, f32) -> Color32) -> Mesh {
    let radius = radius.clamp(0.0, rect.width().min(rect.height()) / 2.0);
    let inner = rect.shrink(radius);
    let corners = [inner.left_top(), inner.right_top(), inner.right_bottom(), inner.left_bottom()];
    let mut around: Vec<(Pos2, Vec2)> = Vec::new();
    for (number, middle) in corners.into_iter().enumerate() {
        let steps = if radius > 0.0 { 8 } else { 1 };
        for step in 0..=steps {
            let turn = (number as f32 + step as f32 / steps as f32) * std::f32::consts::FRAC_PI_2;
            let out = vec2(-turn.cos(), -turn.sin());
            around.push((middle + radius * out, out));
        }
        // The light changes along the straight parts too.
        let next = corners[(number + 1) % 4];
        let out = [vec2(0.0, -1.0), vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(-1.0, 0.0)][number];
        around.extend((1..12).map(|step| (middle.lerp(next, step as f32 / 12.0) + radius * out, out)));
    }
    let mut mesh = Mesh::default();
    let count = around.len() as u32;
    for (place, out) in &around {
        let lit = color(*place, -out.y);
        for (inside, color) in
            [(-soft, Color32::TRANSPARENT), (0.0, lit), (width, lit), (width + soft, Color32::TRANSPARENT)]
        {
            mesh.vertices.push(Vertex { pos: *place - *out * (inside + soft * 0.5), uv: WHITE_UV, color });
        }
    }
    for one in 0..count {
        let next = (one + 1) % count;
        for part in 0..3 {
            let (a, b) = (one * 4 + part, next * 4 + part);
            mesh.add_triangle(a, a + 1, b);
            mesh.add_triangle(a + 1, b, b + 1);
        }
    }
    mesh
}

/// The lit edge. `strength` is 1 for a panel. It is no bare mesh, since those hide words from the mouse.
pub fn edge_of(rect: Rect, radius: f32, strength: f32, pixels: f32) -> Shape {
    let soft = 0.5 / pixels;
    if look::is_dark() {
        let color = |at, up| tint(Color32::WHITE, (0.075 + 0.5 * light(rect, at, up)) * strength.min(1.8));
        return Shape::Vec(vec![Shape::mesh(ring(rect, radius, 1.0 - soft, soft, color))]);
    }
    // On white nobody sees white light, so a thin dark line goes around it and is weakest where the light falls.
    let dark = |at, up| tint(theme::text(), (0.2 - 0.12 * light(rect, at, up)) * strength.min(1.4));
    let bright = |at, up| tint(Color32::WHITE, (0.15 + 0.8 * light(rect, at, up)).min(1.0));
    Shape::Vec(vec![
        Shape::mesh(ring(rect.shrink(1.0 - soft), radius - 1.0, 1.0 - soft, soft, bright)),
        Shape::mesh(ring(rect, radius, 1.0 - soft, soft, dark)),
    ])
}

/// Light from above that is gone at the lower edge.
fn shine(rect: Rect, radius: f32, color: Color32, from: f32, to: f32) -> Shape {
    let rect = rect.shrink(0.5);
    let round = epaint::CornerRadiusF32::same(radius.clamp(0.0, rect.width().min(rect.height()) / 2.0));
    let mut points = Vec::new();
    epaint::tessellator::path::rounded_rectangle(&mut points, epaint::RoundedRect::new(rect, round));
    let mut mesh = Mesh::default();
    let lit = |at: Pos2| tint(color, lerp(from..=to, ((at.y - rect.top()) / rect.height()).clamp(0.0, 1.0)));
    let count = points.len() as u32;
    for at in points.into_iter().chain([rect.center()]) {
        mesh.colored_vertex(at, lit(at));
    }
    (0..count).for_each(|one| mesh.add_triangle(one, (one + 1) % count, count));
    Shape::Vec(vec![Shape::mesh(mesh)])
}

pub fn edge(painter: &Painter, rect: Rect, radius: f32) {
    if !look::current().glass {
        return;
    }
    painter.add(edge_of(rect, theme::bend(rect, radius), 1.0, painter.pixels_per_point()));
}

/// What makes a button of its color a piece of glass. `near` is how far the mouse has lit it.
pub fn button(painter: &Painter, rect: Rect, radius: f32, near: f32) {
    if !look::current().glass {
        return;
    }
    let (round, dark) = (theme::bend(rect, radius), look::is_dark());
    painter.add(shine(rect, round, Color32::WHITE, if dark { 0.13 } else { 0.3 } + 0.05 * near, 0.0));
    painter.add(edge_of(rect, round, if dark { 1.25 } else { 1.0 } + 0.4 * near, painter.pixels_per_point()));
}

/// A pane that stands on the picture of the window: the message box, a card.
pub fn pane(painter: &Painter, rect: Rect, radius: f32, ground: Color32) {
    let round = theme::bend(rect, radius);
    if !look::current().glass || !scene::behind(painter, rect, round, ground) {
        theme::fill(painter, rect, radius, ground);
    }
    if look::current().glass {
        painter.add(shine(rect, round, Color32::WHITE, if look::is_dark() { 0.045 } else { 0.25 }, 0.0));
    }
}

/// A line between two parts of the window that is lit at its upper end.
pub fn seam(painter: &Painter, x: f32, from: f32, to: f32) {
    if !look::current().glass {
        painter.line_segment([pos2(x + 0.5, from), pos2(x + 0.5, to)], Stroke::new(1.0, theme::border()));
        return;
    }
    let mut mesh = Mesh::default();
    let color = if look::is_dark() { Color32::WHITE } else { theme::text() };
    let ends = if look::is_dark() { [0.26, 0.07, 0.13] } else { [0.08, 0.14, 0.1] };
    for (number, share) in ends.into_iter().enumerate() {
        let y = lerp(from..=to, [0.0, 0.6, 1.0][number]);
        mesh.colored_vertex(pos2(x, y), tint(color, share));
        mesh.colored_vertex(pos2(x + 1.0, y), tint(color, share));
        if number > 0 {
            let last = number as u32 * 2;
            mesh.add_triangle(last - 2, last - 1, last);
            mesh.add_triangle(last - 1, last, last + 1);
        }
    }
    painter.add(mesh);
}

/// How the layers over the window become glass in this picture.
#[derive(Clone, Copy)]
pub struct Over {
    pixels: f32,
    /// How much of the color of a popup lies over what is behind it. Nothing where it has to hide that.
    cover: Option<f32>,
}

impl Over {
    pub fn now(pixels: f32) -> Self {
        let shows = look::current().glass && blur::works();
        let extreme = if look::is_dark() { blur::BRIGHTEST } else { blur::DARKEST };
        Over { pixels, cover: shows.then(|| scene::cover_of(theme::popup(), OPENED, theme::popup_row(), extreme)) }
    }

    /// The same over a web page, which no picture of the window shows.
    pub fn solid(self) -> Self {
        Over { cover: None, ..self }
    }

    /// Asks for the picture of what is behind before anything of the layer is painted.
    pub fn first(self, shape: &mut Shape, key: u64) {
        if self.cover.is_some() {
            let mut asks = Mesh::with_texture(blur::glass(key, look::is_dark()));
            let nowhere = Rect::from_min_size(Pos2::ZERO, Vec2::splat(1.0));
            asks.add_rect_with_uv(nowhere, nowhere, Color32::TRANSPARENT);
            let rest = std::mem::replace(shape, Shape::Noop);
            *shape = Shape::Vec(vec![Shape::mesh(asks), rest]);
        }
    }

    /// Makes glass of each ground of a popup in it. Gives whether there was one.
    pub fn glaze(self, shape: &mut Shape, key: u64) -> bool {
        match shape {
            Shape::Vec(all) => {
                let mut any = false;
                all.iter_mut().for_each(|one| any |= self.glaze(one, key));
                return any;
            }
            Shape::Rect(it) if it.blur_width == 0.0 && it.brush.is_none() => {
                if it.fill == theme::popup() {
                    let it = it.clone();
                    *shape = Shape::Vec(self.pane(it, key));
                    return true;
                } else if it.fill == theme::popup_card() && self.cover.is_some() {
                    it.fill = tint(it.fill, 0.55);
                }
            }
            _ => {}
        }
        false
    }

    fn pane(self, it: RectShape, key: u64) -> Vec<Shape> {
        let RectShape { rect, corner_radius, fill, stroke, .. } = it;
        let round = corner_radius.average();
        let mut all = Vec::new();
        match self.cover {
            Some(cover) => {
                let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                let behind = RectShape::filled(rect, corner_radius, Color32::WHITE);
                all.push(behind.with_texture(blur::glass(key, look::is_dark()), whole).into());
                all.push(RectShape::filled(rect, corner_radius, tint(fill, cover)).into());
            }
            None => all.push(RectShape::filled(rect, corner_radius, fill).into()),
        }
        // Small tiles in a dialog have the same color and are no panes.
        let glass = look::current().glass;
        if glass && rect.height() > 48.0 {
            all.push(shine(rect, round, Color32::WHITE, if look::is_dark() { 0.06 } else { 0.3 }, 0.0));
        }
        if glass && stroke.width > 0.0 && stroke.color == theme::popup_line() {
            all.push(edge_of(rect, round, 1.0, self.pixels));
        } else if stroke != Stroke::NONE {
            all.push(RectShape::stroke(rect, corner_radius, stroke, epaint::StrokeKind::Inside).into());
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edge_is_brightest_at_the_upper_left_and_lit_again_at_the_lower_right() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 80.0));
        let start = light(rect, rect.left_top(), 1.0);
        let middle = light(rect, rect.right_top(), 0.0);
        let end = light(rect, rect.right_bottom(), 0.0);
        assert!(start > 0.9 && middle < 0.3 && end > middle && end < start, "{start} {middle} {end}");
    }

    #[test]
    fn the_ring_stays_at_its_edge() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(120.0, 40.0));
        for radius in [0.0, 9.0, 99.0] {
            let mesh = ring(rect, radius, 1.0, 0.5, |_, _| Color32::WHITE);
            assert!(mesh.is_valid());
            assert!(rect.expand(0.5).contains_rect(mesh.calc_bounds()), "{radius}: {:?}", mesh.calc_bounds());
        }
    }

    #[test]
    fn only_the_ground_of_a_popup_becomes_glass() {
        let over = Over { pixels: 2.0, cover: Some(0.6) };
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 80.0));
        let mut other = Shape::rect_filled(rect, 8.0, theme::primary());
        over.glaze(&mut other, 1);
        assert!(matches!(&other, Shape::Rect(it) if it.fill == theme::primary()));
        let mut ground = Shape::Vec(vec![Shape::rect_filled(rect, 8.0, theme::popup())]);
        over.glaze(&mut ground, 1);
        let Shape::Vec(all) = ground else { panic!() };
        let Shape::Vec(parts) = &all[0] else { panic!("still flat") };
        assert!(matches!(&parts[0], Shape::Rect(it) if it.brush.is_some()));
        // Over a web page it hides what is behind it.
        let mut hides = Shape::rect_filled(rect, 8.0, theme::popup());
        over.solid().glaze(&mut hides, 1);
        let Shape::Vec(parts) = hides else { panic!() };
        assert!(matches!(&parts[0], Shape::Rect(it) if it.fill == theme::popup() && it.brush.is_none()));
    }
}
