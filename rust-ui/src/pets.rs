//! The pets: each agent has one, so that a list of agents is a list of faces. `assets/pets.txt` has the drawings, all of
//! them made for our own apps. Each animal is one drawing, and a hat is the piece that differs from the one without it.

use crate::motion;
use crate::theme::{self, rgb, tint};
use eframe::egui::{self, Color32, Id, Painter, Pos2, Rect, Ui, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::Duration;

const FRAME: &str = "-6 -14 112 112";

pub struct Kind {
    pub id: &'static str,
    pub name: &'static str,
    base: &'static str,
    /// A hat takes the place of this part of the drawing.
    hats: BTreeMap<&'static str, (usize, usize, &'static str)>,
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

/// What `Choice::pet` has when each agent has one of its own.
pub const EACH: &str = "each";

pub static KINDS: LazyLock<Vec<Kind>> = LazyLock::new(|| read(include_str!("../assets/pets.txt")));

/// What an agent is called until the person gives its thread a title one can tell apart.
const NAMES: [&str; 48] = [
    "Comet", "Maple", "Quill", "Pip", "Miso", "Bolt", "Dot", "Inky", "Mochi", "Pixel", "Waffle", "Juno", "Biscuit",
    "Ziggy", "Olive", "Tofu", "Nova", "Pickle", "Hazel", "Sprout", "Echo", "Peanut", "Luna", "Gizmo", "Clover",
    "Rusty", "Pepper", "Orbit", "Noodle", "Sunny", "Pebble", "Fig", "Marlo", "Suki", "Basil", "Tango", "Cleo", "Moss",
    "Rocket", "Honey", "Domino", "Willow", "Ravi", "Poppy", "Sesame", "Indigo", "Tilly", "Yuzu",
];

fn read(text: &'static str) -> Vec<Kind> {
    let mut kinds: Vec<Kind> = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if let Some(head) = line.strip_prefix("= ") {
            let mut parts = head.split('|');
            let (Some(id), Some(name), Some(base)) = (parts.next(), parts.next(), lines.next()) else { break };
            kinds.push(Kind { id, name, base, hats: BTreeMap::new() });
        } else if let (Some(hat), Some(kind)) = (line.strip_prefix("- "), kinds.last_mut()) {
            let mut parts = hat.splitn(4, '|');
            let (Some(id), Some(from), Some(to), Some(piece)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                break;
            };
            if let (Ok(from), Ok(to)) = (from.parse(), to.parse()) {
                kind.hats.insert(id, (from, to, piece));
            }
        }
    }
    kinds
}

pub fn kind(id: &str) -> &'static Kind {
    KINDS.iter().find(|kind| kind.id == id).unwrap_or(&KINDS[0])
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

/// How an agent feels, by how its work goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mood {
    #[default]
    Awake,
    /// It works on something.
    Busy,
    /// It wants something from the person.
    Asks,
    /// Its work is done, and it wears its hat for that.
    Proud,
    Worried,
    /// Nobody needed it for a while.
    Asleep,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pet {
    pub kind: String,
    pub name: String,
}

fn seed(id: &str) -> u64 {
    // FNV-1a, because an agent has to keep its pet in every later version of Rust too.
    let sum =
        id.bytes().fold(0xcbf2_9ce4_8422_2325, |sum, byte| (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
    // Short ids that differ by a letter would get the same pet without this.
    let sum: u64 = (sum ^ (sum >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
    (sum ^ (sum >> 33)).wrapping_mul(0xc4ce_b9fe_1a85_ec53)
}

/// The pet that an agent has when nobody chose another one.
pub fn of(thread: &str) -> Pet {
    let seed = seed(thread);
    Pet {
        kind: KINDS[(seed >> 40) as usize % KINDS.len()].id.into(),
        name: NAMES[(seed >> 20) as usize % NAMES.len()].into(),
    }
}

/// Draws the pet with its feet at the lower edge of a square around `center`.
pub fn paint(painter: &Painter, center: Pos2, side: f32, kind: &str, hat: &str, awake: bool, shown: f32) {
    let ctx = painter.ctx();
    let dots = ctx.pixels_per_point();
    let pixels = (side * dots).round().max(1.0) as u32;
    let id = Id::unique(("pet", kind, hat, awake, pixels));
    let known: Option<Option<egui::TextureHandle>> = ctx.data(|data| data.get_temp(id));
    let texture = known.unwrap_or_else(|| {
        let drawing = self::kind(kind).drawing(hat, awake);
        let image = crate::file_icons::render_svg(FRAME, &drawing, pixels);
        let made = image.map(|image| ctx.load_texture("pet", image, egui::TextureOptions::LINEAR));
        ctx.data_mut(|data| data.insert_temp(id, made.clone()));
        made
    });
    let Some(texture) = texture else { return };
    let corner = center - Vec2::splat(side / 2.0);
    let corner = ((corner.to_vec2() * dots).round() / dots).to_pos2();
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    painter.image(texture.id(), Rect::from_min_size(corner, Vec2::splat(side)), whole, tint(Color32::WHITE, shown));
}

/// The pet in its mood. It moves for a moment when the mood changes and rests after that, because the window draws only
/// when something happens.
pub fn paint_in(ui: &Ui, center: Pos2, side: f32, kind: &str, hat: &str, mood: Mood) {
    let painter = ui.painter();
    let hat = if mood == Mood::Proud { hat } else { "" };
    let id = ui.scope_id().with(("mood", center.x.round() as i32, kind));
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
    paint(painter, center - vec2(0.0, hop), side, kind, hat, mood != Mood::Asleep, 1.0);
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

/// Where a pet stands on the edge of the message box, from 0 at the left to 1 at the right.
#[derive(Clone, Copy, Default)]
struct Spot {
    steps: usize,
    from: f32,
    to: f32,
    since: f64,
    /// It fell from this high.
    fell: f32,
    held: bool,
}

/// How fast a pet walks, in points of the window for each second.
const WALK: f32 = 110.0;

/// The pet on the upper edge of the message box. It walks to another place when `steps` changes, as with each new
/// message, and stays where the person puts it down. Between them it rests, and so does the window.
pub fn on_edge(ui: &Ui, edge: Rect, pet: &Pet, hat: &str, mood: Mood, steps: usize) {
    const SIDE: f32 = 44.0;
    let id = ui.scope_id().with("pet on the edge");
    let time = ui.input(|input| input.time);
    let place = |spot: u64| 0.06 + (spot % 1000) as f32 / 1000.0 * 0.5;
    let first = place(seed(&pet.name));
    let known = ui.data(|data| data.get_temp::<Spot>(id));
    let mut spot = known.unwrap_or(Spot { steps, from: first, to: first, ..Spot::default() });
    // "Scroll to end" has its place at the right end.
    let room = (edge.width() - SIDE - 120.0).max(1.0);
    let far = (spot.to - spot.from).abs() * room;
    let takes = (far / WALK).clamp(0.01, 3.0);
    let age = (time - spot.since) as f32;
    let walks = !spot.held && age < takes && far > 1.0;
    let now = if walks { spot.from + (spot.to - spot.from) * age / takes } else { spot.to };
    if spot.steps != steps {
        let to = if crate::motion::is_off() { now } else { place(seed(&format!("{steps}{}", pet.name))) };
        spot = Spot { steps, from: now, to, since: time, fell: 0.0, held: false };
    }
    let falls = (1.0 - age / 0.22).max(0.0);
    let up = if walks { (age * 11.0).sin().abs() * 4.0 } else { spot.fell * falls * falls };
    if walks || (spot.fell > 0.0 && falls > 0.0) {
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }
    // The drawing has a little room below its feet.
    let feet = pos2(edge.left() + SIDE / 2.0 + now * room, edge.top() + 3.0 - up);
    let mut center = feet - vec2(0.0, SIDE / 2.0);
    let hit = Rect::from_center_size(center, Vec2::splat(SIDE - 6.0));
    let response = ui.interact(hit, id, egui::Sense::CLICK | egui::Sense::DRAG).on_hover_cursor(egui::CursorIcon::Grab);
    crate::keyboard::named(ui, &response, &format!("{} on the message box", pet.name));
    if let Some(pointer) = response.interact_pointer_pos().filter(|_| response.dragged()) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        center = pointer + vec2(0.0, SIDE * 0.2);
        let to = ((pointer.x - edge.left() - SIDE / 2.0) / room).clamp(0.0, 1.0);
        let fell = (edge.top() - pointer.y - SIDE * 0.7).max(0.0);
        spot = Spot { steps, from: to, to, since: time, fell, held: true };
    } else if spot.held {
        spot = Spot { held: false, since: time, ..spot };
        ui.ctx().request_repaint();
    }
    ui.data_mut(|data| data.insert_temp(id, spot));
    paint_in(ui, center, SIDE, &pet.kind, hat, mood);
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

/// A click on a pet: it says something nice.
pub fn pat(ui: &Ui, rect: Rect, name: &str) -> bool {
    let id = ui.scope_id().with(("pat", rect.min.x.round() as i32));
    let response = ui.interact(rect, id, egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    crate::keyboard::named(ui, &response, &format!("Pat {name}"));
    hearts(ui, &response, rect);
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pet_can_be_drawn_with_every_hat_awake_and_asleep() {
        assert_eq!(KINDS.len(), 23);
        for kind in KINDS.iter() {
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
    fn an_agent_keeps_its_pet_and_they_differ() {
        assert_eq!(of("a-thread"), of("a-thread"));
        let kinds: std::collections::HashSet<_> = (0..200).map(|n| of(&format!("thread {n}")).kind).collect();
        assert!(kinds.len() > 18, "{}", kinds.len());
    }
}
