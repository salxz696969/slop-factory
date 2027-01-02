//! The pet that walks on the message box or below the list of agents. The Pets pack has the drawings, all of them
//! made for our own apps. Each animal is one drawing, and a hat is the piece that differs from the one without it.

use crate::motion;
use crate::theme::{self, rgb, tint};
use eframe::egui::{self, Color32, Id, Painter, Pos2, Rect, Ui, Vec2, pos2, vec2};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::Duration;

const FRAME: &str = "-6 -14 112 112";

#[derive(Clone)]
struct Kind {
    id: String,
    name: String,
    /// It hangs in the air instead of walking.
    flies: bool,
    base: String,
    /// A hat takes the place of this part of the drawing.
    hats: BTreeMap<String, (usize, usize, String)>,
}

pub const HATS: [(&str, &str); 14] = [
    ("", "None"),
    ("cap", "Graduate"),
    ("crown", "Crown"),
    ("bow", "Bow"),
    ("glasses", "Glasses"),
    ("party", "Party"),
    ("flower", "Flower"),
    ("scarf", "Scarf"),
    ("space", "Astronaut"),
    ("wizard", "Wizard"),
    ("chef", "Chef"),
    ("beanie", "Beanie"),
    ("shades", "Sunglasses"),
    ("krama", "Krama"),
];

/// The one that is there until the person chooses another.
pub const USUAL: &str = "sat";

thread_local! {
    static CATALOG: RefCell<Option<(u64, Vec<Kind>)>> = const { RefCell::new(None) };
}

fn read(text: &str) -> Vec<Kind> {
    let mut kinds: Vec<Kind> = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if let Some(head) = line.strip_prefix("= ") {
            let mut parts = head.split('|');
            let (Some(id), Some(name), Some(base)) = (parts.next(), parts.next(), lines.next()) else { break };
            let flies = parts.next() == Some("flies");
            kinds.push(Kind {
                id: id.to_owned(),
                name: name.to_owned(),
                flies,
                base: base.to_owned(),
                hats: BTreeMap::new(),
            });
        } else if let (Some(hat), Some(kind)) = (line.strip_prefix("- "), kinds.last_mut()) {
            let mut parts = hat.splitn(4, '|');
            let (Some(id), Some(from), Some(to), Some(piece)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                break;
            };
            if let (Ok(from), Ok(to)) = (from.parse(), to.parse()) {
                kind.hats.insert(id.to_owned(), (from, to, piece.to_owned()));
            }
        }
    }
    kinds
}

fn with_kinds<T>(use_it: impl FnOnce(&[Kind]) -> T) -> T {
    CATALOG.with(|catalog| {
        let generation = crate::packs::generation();
        let mut catalog = catalog.borrow_mut();
        if catalog.as_ref().is_none_or(|cached| cached.0 != generation) {
            *catalog = Some((generation, read(&crate::packs::text("pets", "pets.txt"))));
        }
        use_it(&catalog.as_ref().unwrap().1)
    })
}

/// The id and the name of each animal that is installed.
pub fn list() -> Vec<(String, String)> {
    with_kinds(|kinds| kinds.iter().map(|kind| (kind.id.clone(), kind.name.clone())).collect())
}

fn facts(id: &str) -> (bool, String) {
    with_kinds(|kinds| {
        let kind = kinds.iter().find(|kind| kind.id == id).or(kinds.first());
        kind.map(|kind| (kind.flies, kind.name.clone())).unwrap_or((false, String::new()))
    })
}

fn drawing_for(id: &str, hat: &str, awake: bool) -> String {
    with_kinds(|kinds| {
        let kind = kinds.iter().find(|kind| kind.id == id).or(kinds.first());
        kind.map(|kind| kind.drawing(hat, awake)).unwrap_or_default()
    })
}

impl Kind {
    fn drawing(&self, hat: &str, awake: bool) -> String {
        let whole = match self.hats.get(hat) {
            Some((from, to, piece)) => format!("{}{piece}{}", &self.base[..*from], &self.base[*to..]),
            None => self.base.to_owned(),
        };
        // `ey` are the open eyes and `ez` the shut ones.
        whole.replace(if awake { "class=\"ez\"" } else { "class=\"ey\"" }, "display=\"none\"")
    }
}

/// How the pet feels, by how the work of the agents goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mood {
    #[default]
    Awake,
    /// An agent works on something.
    Busy,
    /// An agent wants something from the person.
    Asks,
    /// The work is done, and it wears its hat for that.
    Proud,
    Worried,
    /// Nobody needed it for a while.
    Asleep,
}

/// A number between 0 and 1 that looks like chance.
fn chance(seed: f64) -> f32 {
    let sum = (seed.to_bits() ^ (seed.to_bits() >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
    ((sum ^ (sum >> 33)).wrapping_mul(0xc4ce_b9fe_1a85_ec53) >> 40) as f32 / (1u32 << 24) as f32
}

/// How the drawing stands: leaning around its feet, and looking to the other side.
#[derive(Clone, Copy, Default)]
struct Pose {
    leans: f32,
    turned: bool,
}

/// Draws the pet with its feet at the lower edge of a square around `center`.
pub fn paint(painter: &Painter, center: Pos2, side: f32, kind: &str, hat: &str) {
    pose(painter, center, side, (kind, hat, true), Pose::default());
}

fn pose(painter: &Painter, center: Pos2, side: f32, (kind, hat, awake): (&str, &str, bool), pose: Pose) {
    let ctx = painter.ctx();
    let dots = ctx.pixels_per_point();
    let pixels = (side * dots).round().max(1.0) as u32;
    let id = Id::unique(("pet", kind, hat, awake, pixels, crate::packs::generation()));
    let known: Option<Option<egui::TextureHandle>> = ctx.data(|data| data.get_temp(id));
    let texture = known.unwrap_or_else(|| {
        let drawing = drawing_for(kind, hat, awake);
        let image = crate::file_icons::render_svg(FRAME, &drawing, pixels);
        let made = image.map(|image| ctx.load_texture("pet", image, egui::TextureOptions::LINEAR));
        ctx.data_mut(|data| data.insert_temp(id, made.clone()));
        made
    });
    let Some(texture) = texture else { return };
    let corner = center - Vec2::splat(side / 2.0);
    let corner = ((corner.to_vec2() * dots).round() / dots).to_pos2();
    let place = Rect::from_min_size(corner, Vec2::splat(side));
    let (left, right) = if pose.turned { (1.0, 0.0) } else { (0.0, 1.0) };
    let mut mesh = egui::Mesh::with_texture(texture.id());
    mesh.add_rect_with_uv(place, Rect { min: pos2(left, 0.0), max: pos2(right, 1.0) }, Color32::WHITE);
    mesh.rotate(egui::emath::Rot2::from_angle(pose.leans), place.center_bottom());
    painter.add(mesh);
}

/// The pet in its mood. It hops for a moment when the mood changes.
fn paint_in(ui: &Ui, center: Pos2, side: f32, kind: &str, hat: &str, mood: Mood, stands: Pose) {
    let painter = ui.painter();
    let hat = if mood == Mood::Proud { hat } else { "" };
    let id = ui.scope_id().with("mood of the pet");
    let time = ui.input(|input| input.time);
    let (before, since) = ui.data(|data| data.get_temp::<(Mood, f64)>(id)).unwrap_or((mood, -10.0));
    let since = if before == mood { since } else { time };
    ui.data_mut(|data| data.insert_temp(id, (mood, since)));
    let age = (time - since) as f32;
    let mut hop = 0.0;
    if age < 0.9 && !motion::still(ui.ctx()) {
        ui.ctx().request_repaint();
        let high = if mood == Mood::Proud { 0.22 } else { 0.1 };
        hop = (age * std::f32::consts::PI / 0.3).sin().abs() * (1.0 - age / 0.9) * side * high;
    }
    let center = center - vec2(0.0, hop);
    pose(painter, center, side, (kind, hat, mood != Mood::Asleep), stands);
    let corner = center + vec2(side * 0.34, -side * 0.36);
    match mood {
        Mood::Worried => {
            let drop = |at: Pos2, size: f32| {
                let tip = at - vec2(0.0, size * 1.5);
                let sides = [tip, at + vec2(size * 0.9, 0.0), at - vec2(size * 0.9, 0.0)];
                let blue = rgb(0x4cb3ff);
                painter.add(egui::Shape::convex_polygon(sides.to_vec(), blue, egui::Stroke::NONE));
                painter.circle_filled(at + vec2(0.0, size * 0.2), size, blue);
            };
            drop(corner + vec2(0.0, side * 0.08), side * 0.06);
        }
        Mood::Busy => book(painter, center + vec2(0.0, side * 0.3), side * 0.42),
        Mood::Asleep => {
            let look = theme::xs(theme::muted()).size((side * 0.22).max(8.0), side * 0.24).weight(700.0);
            look.at(painter, corner - vec2(side * 0.04, side * 0.06), "z");
        }
        _ => {}
    }
}

/// The book that a pet reads while its agent works.
fn book(painter: &Painter, center: Pos2, wide: f32) {
    let high = wide * 0.55;
    for turn in [-1.0, 1.0] {
        let page = |out: f32| {
            vec![
                center + vec2(0.0, high * 0.12),
                center + vec2(turn * wide * (0.5 + out), -high * 0.12),
                center + vec2(turn * wide * (0.5 + out), high * (0.5 + out)),
                center + vec2(0.0, high * (0.72 + out)),
            ]
        };
        painter.add(egui::Shape::convex_polygon(page(0.06), rgb(0x8a4b2f), egui::Stroke::NONE));
        painter.add(egui::Shape::convex_polygon(page(0.0), rgb(0xfdf7ea), egui::Stroke::NONE));
        for line in [0.28, 0.45] {
            let at = |along: f32| center + vec2(turn * wide * along, high * (line - along * 0.35));
            painter.line_segment([at(0.12), at(0.4)], egui::Stroke::new(1.0, rgb(0xb9ad98)));
        }
    }
}

/// Where the pet stands on its floor, from 0 at the left to 1 at the right.
#[derive(Clone, Copy, Default)]
struct Spot {
    steps: usize,
    from: f32,
    to: f32,
    since: f64,
    /// When it goes for its next walk.
    next: f64,
    /// It fell from this high.
    fell: f32,
    held: bool,
}

/// How fast a pet walks, in points of the window for each second.
const WALK: f32 = 48.0;
/// The room that it needs over its floor.
pub const SIDE: f32 = 44.0;

/// The pet on a floor, such as the upper edge of the message box. Now and then it goes for a walk, also when `steps`
/// changes, as with each new message. The person can pat it, and carry it to another place. Between its walks it rests,
/// and so does the window; without the person there it stays where it is.
pub fn on_floor(ui: &Ui, floor: Rect, kind: &str, hat: &str, mood: Mood, steps: usize) {
    if with_kinds(|kinds| kinds.is_empty()) {
        return;
    }
    let (flies, name) = facts(kind);
    let id = ui.scope_id().with("pet");
    let time = ui.input(|input| input.time);
    let known = ui.data(|data| data.get_temp::<Spot>(id));
    let mut spot = known.unwrap_or(Spot { steps, from: 0.12, to: 0.12, next: time + 2.0, ..Spot::default() });
    let room = (floor.width() - SIDE).max(1.0);
    let far = (spot.to - spot.from).abs() * room;
    let takes = (far / WALK).clamp(0.01, 7.0);
    let age = (time - spot.since) as f32;
    let walks = !spot.held && age < takes && far > 1.0;
    let now = if walks { spot.from + (spot.to - spot.from) * age / takes } else { spot.to };
    let rests = crate::motion::is_off() || motion::still(ui.ctx()) || mood == Mood::Asleep;
    let there = ui.input(|input| input.focused);
    if !walks && !spot.held && !rests && there {
        if spot.steps != steps || time >= spot.next {
            // Far enough that it is a walk, and to the side with more room when it stands near an end.
            let by = 0.16 + 0.4 * chance(time);
            let to = if now + by > 1.0 || (now - by >= 0.0 && chance(time + 1.0) < 0.5) { now - by } else { now + by };
            let to = to.clamp(0.0, 1.0);
            let lasts = f64::from((to - now).abs() * room / WALK).min(7.0);
            let next = time + lasts + 4.0 + 9.0 * f64::from(chance(time + 2.0));
            spot = Spot { steps, from: now, to, since: time, next, ..Spot::default() };
            ui.ctx().request_repaint();
        } else {
            ui.ctx().request_repaint_after(Duration::from_secs_f64((spot.next - time).max(0.02)));
        }
    }
    let falls = (1.0 - age / 0.22).max(0.0);
    let (mut up, mut stands) = (spot.fell * falls * falls, Pose { leans: 0.0, turned: spot.to < spot.from });
    if walks {
        // It begins and ends its walk with both feet on the floor.
        let part = (age.min(takes - age) / 0.3).clamp(0.0, 1.0);
        let step = (age * 9.0).sin();
        (up, stands.leans) = if flies {
            ((6.0 + 2.0 * (age * 3.0).sin()) * part, if stands.turned { -0.1 } else { 0.1 } * part)
        } else {
            (step.abs() * 3.5 * part, step * 0.075 * part)
        };
    }
    if walks || (spot.fell > 0.0 && falls > 0.0) {
        ui.ctx().request_repaint_after(Duration::from_millis(if walks { 30 } else { 16 }));
    }
    // The drawing has a little room below its feet.
    let feet = pos2(floor.left() + SIDE / 2.0 + now * room, floor.top() + 3.0 - up);
    let mut center = feet - vec2(0.0, SIDE / 2.0);
    let hit = Rect::from_center_size(center, Vec2::splat(SIDE - 6.0));
    let response = ui.interact(hit, id, egui::Sense::CLICK | egui::Sense::DRAG).on_hover_cursor(egui::CursorIcon::Grab);
    let called = name.to_lowercase();
    let called = if called.is_empty() { "pet".to_owned() } else { called };
    crate::keyboard::named(ui, &response, &format!("Pat the {called}"));
    if let Some(pointer) = response.interact_pointer_pos().filter(|_| response.dragged()) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        center = pointer + vec2(0.0, SIDE * 0.2);
        stands.leans = 0.0;
        let to = ((pointer.x - floor.left() - SIDE / 2.0) / room).clamp(0.0, 1.0);
        let fell = (floor.top() - pointer.y - SIDE * 0.7).max(0.0);
        spot = Spot { steps, from: to, to, since: time, next: time + 6.0, fell, held: true };
    } else if spot.held {
        spot = Spot { held: false, since: time, ..spot };
        ui.ctx().request_repaint();
    } else if response.clicked() && !rests {
        spot = Spot { from: now, to: now, since: time, next: time + 4.0, fell: 14.0, ..spot };
    }
    ui.data_mut(|data| data.insert_temp(id, spot));
    paint_in(ui, center, SIDE, kind, hat, mood, stands);
    hearts(ui, &response, hit);
}

/// The heart that goes up from a pet after a click on it.
fn hearts(ui: &Ui, response: &egui::Response, rect: Rect) {
    let id = response.id.with("heart");
    let time = ui.input(|input| input.time);
    if response.clicked() {
        ui.data_mut(|data| data.insert_temp(id, time));
    }
    let age = ui.data(|data| data.get_temp::<f64>(id)).map_or(9.0, |since| (time - since) as f32);
    if age < 1.1 {
        ui.ctx().request_repaint_after(Duration::from_millis(16));
        let at = rect.center_top() + vec2((age * 7.0).sin() * 3.0, 4.0 - age * 16.0);
        let color = tint(rgb(0xff5d8f), 1.0 - age / 1.1);
        for side in [-1.0, 1.0] {
            ui.painter().circle_filled(at + vec2(side * 2.4, 0.0), 2.9, color);
        }
        let low = [at + vec2(-5.0, 1.2), at + vec2(5.0, 1.2), at + vec2(0.0, 7.0)];
        ui.painter().add(egui::Shape::convex_polygon(low.to_vec(), color, egui::Stroke::NONE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pet_can_be_drawn_with_every_hat_awake_and_asleep() {
        let kinds = with_kinds(|kinds| {
            kinds
                .iter()
                .map(|kind| Kind {
                    id: kind.id.clone(),
                    name: kind.name.clone(),
                    flies: kind.flies,
                    base: kind.base.clone(),
                    hats: kind.hats.clone(),
                })
                .collect::<Vec<_>>()
        });
        assert_eq!(kinds.len(), 23);
        for kind in kinds.iter() {
            assert_eq!(kind.hats.len(), HATS.len() - 1, "{}", kind.id);
            for (hat, _) in HATS {
                for awake in [true, false] {
                    let picture = crate::file_icons::render_svg(FRAME, &kind.drawing(hat, awake), 24);
                    let filled = picture.unwrap_or_else(|| panic!("{} {hat}", kind.id));
                    assert!(filled.pixels().iter().filter(|it| it.a() > 200).count() > 80, "{} {hat}", kind.id);
                }
            }
        }
    }

    #[test]
    fn a_pet_goes_for_walks_and_rests_between_them() {
        let ctx = egui::Context::default();
        let floor = Rect::from_min_size(pos2(0.0, 100.0), vec2(500.0, 40.0));
        let at = |time: f64, mood: Mood| {
            let input = egui::RawInput { time: Some(time), focused: true, ..Default::default() };
            let mut spot = None;
            ctx.run_ui(input, |ui| {
                on_floor(ui, floor, USUAL, "cap", mood, 0);
                let id = ui.scope_id().with("pet");
                spot = ui.data(|data| data.get_temp::<Spot>(id));
            })
            .textures_delta
            .clear();
            spot.unwrap()
        };
        let first = at(0.0, Mood::Awake);
        assert_eq!(at(1.0, Mood::Awake).to, first.to);
        let walk = at(3.0, Mood::Awake);
        assert!(walk.to != first.to && (0.0..=1.0).contains(&walk.to) && walk.next > 7.0);
        let end = at(walk.next - 0.1, Mood::Awake);
        assert_eq!(end.to, walk.to);
        // It does not walk in its sleep.
        assert_eq!(at(walk.next + 60.0, Mood::Asleep).to, walk.to);
        assert!(at(walk.next + 61.0, Mood::Awake).to != walk.to);
    }
}
