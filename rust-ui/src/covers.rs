//! What the app draws over a web page. A page is a window above everything that is drawn here, so where a
//! menu, a dialog or a hint lies over it, the page gets a hole.

use crate::webview::{Area, Hole};
use eframe::egui::{self, Color32, Id, LayerId, Order, Rect, Shape, emath::TSTransform, epaint::ClippedShape};

/// Layers that are painted on without egui knowing them as windows. Menus, dialogs and hints of egui are
/// found by themselves, and so is the floating chat, which is an `Area` in `floating.rs`; a new `layer_painter` that can lie over the views belongs in here.
const LOOSE: [(Order, &str); 14] = [
    (Order::Middle, "find"),
    (Order::Middle, "over the page"),
    (Order::Foreground, "notice"),
    (Order::Foreground, crate::screen_card::LAYER),
    (Order::Foreground, crate::screen_card::BAR),
    (Order::Tooltip, crate::screen_card::LAYER),
    (Order::Foreground, crate::zoom::LAYER),
    (Order::Foreground, "clones"),
    (Order::Foreground, "menu"),
    (Order::Tooltip, "drop"),
    (Order::Tooltip, crate::copied::CARD),
    (Order::Tooltip, crate::copied::NOTE),
    (Order::Tooltip, "thread card"),
    (Order::Tooltip, "turn preview"),
];

/// The layer for what belongs to the browser and lies over its page.
pub fn layer() -> LayerId {
    LayerId::new(Order::Middle, Id::unique("over the page"))
}

#[derive(Debug, Default, PartialEq)]
pub struct Covers {
    /// The places, with the radius of their corners.
    pub holes: Vec<(Rect, f32)>,
    /// Something half transparent lies over the whole page, as behind a dialog.
    pub dimmed: bool,
}

impl Covers {
    fn add(&mut self, page: Rect, place: Rect, radius: f32) {
        let seen = place.intersect(page);
        if seen.width() < 0.5 || seen.height() < 0.5 {
            return;
        }
        if self.holes.iter().any(|(hole, _)| hole.expand(1.0).contains_rect(seen)) {
            return;
        }
        self.holes.retain(|(hole, _)| !place.contains_rect(*hole));
        self.holes.push((place, radius));
    }

    fn look(&mut self, page: Rect, clip: Rect, moved: TSTransform, shape: &Shape) {
        match shape {
            Shape::Noop => {}
            Shape::Vec(shapes) => shapes.iter().for_each(|shape| self.look(page, clip, moved, shape)),
            Shape::Rect(it) => {
                let line = it.stroke.width > 0.0 && it.stroke.color.a() > 0;
                let is_picture = it.brush.is_some();
                // Shadows are cut off: a hole for them would show the empty panel around a menu.
                if it.blur_width > 0.0 || !(it.fill.a() > 0 || line || is_picture) {
                    return;
                }
                let whole = moved * it.rect;
                let place = whole.intersect(clip);
                if it.fill != Color32::TRANSPARENT && it.fill.a() < 255 && !line && place.contains_rect(page) {
                    self.dimmed = true;
                    return;
                }
                let radius = if place == whole { it.corner_radius.average() * moved.scaling } else { 0.0 };
                self.add(page, place, radius);
            }
            other => {
                // Empty text has a place without numbers in it, which would count as everywhere.
                let place = other.visual_bounding_rect();
                if place.is_finite() && place.is_positive() {
                    self.add(page, (moved * place).intersect(clip), 0.0);
                }
            }
        }
    }
}

/// What is drawn over `page` by these shapes, which all lie above it.
pub fn over<'a>(page: Rect, shapes: impl IntoIterator<Item = &'a ClippedShape>) -> Covers {
    let mut covers = Covers::default();
    for shape in shapes {
        covers.look(page, shape.clip_rect, shape.transform_after_tessellation, &shape.shape);
    }
    covers
}

/// What the picture that is being made has over `page`.
pub fn find(ctx: &egui::Context, page: Rect) -> Covers {
    let mut layers: Vec<LayerId> = ctx.memory(|memory| memory.layer_ids().collect());
    layers.extend(LOOSE.map(|(order, name)| LayerId::new(order, Id::unique(name))));
    layers.retain(|layer| layer.order != Order::Background);
    layers.sort_by_key(|layer| (layer.order, layer.id.value()));
    layers.dedup();
    ctx.graphics(|graphics| {
        over(page, layers.iter().filter_map(|layer| graphics.get(*layer)).flat_map(|it| it.all_entries()))
    })
}

/// A place in points as one in pixels. Edges that touch in points also touch in pixels.
pub fn in_pixels(rect: Rect, scale: f32) -> Area {
    let at = |value: f32| (value * scale).round() as i32;
    let (x, y) = (at(rect.left()), at(rect.top()));
    Area { x, y, width: at(rect.right()) - x, height: at(rect.bottom()) - y }
}

pub fn holes(covers: &Covers, scale: f32) -> Vec<Hole> {
    let hole = |(place, radius): &(Rect, f32)| Hole {
        area: in_pixels(*place, scale),
        radius: (radius * scale).round() as i32,
    };
    covers.holes.iter().map(hole).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Stroke, StrokeKind, pos2, vec2};

    fn at(left: f32, top: f32, width: f32, height: f32) -> Rect {
        Rect::from_min_size(pos2(left, top), vec2(width, height))
    }

    fn shape(shape: impl Into<Shape>) -> ClippedShape {
        ClippedShape::new(Rect::EVERYTHING, shape)
    }

    fn filled(rect: Rect, radius: f32, color: Color32) -> ClippedShape {
        shape(egui::epaint::RectShape::filled(rect, radius, color))
    }

    const PAGE: Rect = Rect::from_min_max(pos2(100.0, 100.0), pos2(500.0, 400.0));

    #[test]
    fn a_menu_is_one_hole_with_round_corners() {
        let menu = at(420.0, 80.0, 160.0, 120.0);
        let shapes = [
            shape(egui::epaint::RectShape::filled(menu.expand(8.0), 8.0, Color32::BLACK).with_blur_width(16.0)),
            filled(menu, 8.0, Color32::BLACK),
            shape(egui::epaint::RectShape::stroke(menu, 8.0, Stroke::new(1.0, Color32::WHITE), StrokeKind::Inside)),
            filled(at(424.0, 90.0, 150.0, 28.0), 4.0, Color32::GRAY),
            // Beside the page.
            filled(at(0.0, 0.0, 90.0, 90.0), 0.0, Color32::GRAY),
            filled(at(200.0, 200.0, 50.0, 50.0), 0.0, Color32::TRANSPARENT),
        ];
        assert_eq!(over(PAGE, &shapes), Covers { holes: vec![(menu, 8.0)], dimmed: false });
    }

    #[test]
    fn a_dialog_dims_the_page_and_has_a_hole() {
        let dialog = at(200.0, 200.0, 100.0, 100.0);
        let everything = at(0.0, 0.0, 1000.0, 1000.0);
        let shapes = [filled(everything, 0.0, Color32::from_black_alpha(160)), filled(dialog, 16.0, Color32::BLACK)];
        assert_eq!(over(PAGE, &shapes), Covers { holes: vec![(dialog, 16.0)], dimmed: true });
    }

    #[test]
    fn a_larger_part_takes_the_place_of_a_smaller_one() {
        let (small, large) = (at(210.0, 210.0, 10.0, 10.0), at(200.0, 200.0, 100.0, 100.0));
        let shapes = [filled(small, 0.0, Color32::WHITE), filled(large, 0.0, Color32::BLACK)];
        assert_eq!(over(PAGE, &shapes).holes, [(large, 0.0)]);
        // Only what is not cut off counts.
        let cut = ClippedShape { clip_rect: at(200.0, 200.0, 20.0, 100.0), ..shapes[1].clone() };
        assert_eq!(over(PAGE, [&cut]).holes, [(at(200.0, 200.0, 20.0, 100.0), 0.0)]);
    }

    #[test]
    fn pixels_have_no_gaps_with_any_text_size() {
        for scale in [1.0, 1.2, 1.25, 1.5, 1.8] {
            let (left, right) = (at(0.0, 0.0, 333.3, 10.0), at(333.3, 0.0, 100.0, 10.0));
            assert_eq!(in_pixels(left, scale).right(), in_pixels(right, scale).x);
        }
        assert_eq!(in_pixels(at(10.0, 20.0, 100.0, 50.0), 1.2), Area { x: 12, y: 24, width: 120, height: 60 });
    }

    /// Menus, dialogs and hints are found in a real picture, wherever egui puts them.
    #[test]
    fn what_egui_draws_over_the_page_is_found() {
        let ctx = egui::Context::default();
        let input = || egui::RawInput { screen_rect: Some(at(0.0, 0.0, 800.0, 600.0)), ..Default::default() };
        let mut found = Vec::new();
        for open in ["nothing", "dialog", "notice", "thread card", "area"] {
            for _ in 0..3 {
                let mut output = ctx.run_ui(input(), |ui| {
                    ui.painter().rect_filled(PAGE, 0.0, Color32::BLACK);
                    match open {
                        "dialog" => drop(egui::Modal::new(Id::unique("dialog")).show(ui.ctx(), |ui| {
                            ui.allocate_space(vec2(200.0, 100.0));
                        })),
                        "notice" => {
                            let layer = LayerId::new(Order::Foreground, Id::unique("notice"));
                            ui.ctx().layer_painter(layer).rect_filled(
                                at(300.0, 110.0, 100.0, 40.0),
                                12.0,
                                Color32::GRAY,
                            );
                        }
                        "thread card" => {
                            let layer = LayerId::new(Order::Tooltip, Id::unique("thread card"));
                            ui.ctx().layer_painter(layer).rect_filled(
                                at(80.0, 130.0, 240.0, 130.0),
                                12.0,
                                Color32::GRAY,
                            );
                        }
                        "area" => drop(egui::Area::new(Id::unique("hint")).fixed_pos(pos2(150.0, 150.0)).show(
                            ui.ctx(),
                            |ui| {
                                egui::Frame::popup(ui.style()).show(ui, |ui| ui.allocate_space(vec2(50.0, 20.0)));
                            },
                        )),
                        _ => {}
                    }
                    found.push((open, find(ui.ctx(), PAGE)));
                });
                output.textures_delta.clear();
            }
        }
        let last = |name: &str| &found.iter().rev().find(|(open, _)| *open == name).unwrap().1;
        assert_eq!(last("nothing"), &Covers::default());
        assert!(last("dialog").dimmed && !last("dialog").holes.is_empty());
        assert_eq!(last("notice").holes, [(at(300.0, 110.0, 100.0, 40.0), 12.0)]);
        assert_eq!(last("thread card").holes, [(at(80.0, 130.0, 240.0, 130.0), 12.0)]);
        assert_eq!((last("area").holes.len(), last("area").dimmed), (1, false));
    }
}
