//! The page "Appearance" of the settings. What is chosen there is worn at once, by all windows.
//! Each switch is its own. Pictures, keyboard sounds, file icons, and pets are packs.

use crate::app::App;
use crate::key;
use crate::look::{self, Choice, Corners, Layout, Mode, Palette, THEMES};
use crate::mascot::{self, Scene};
use crate::motion;
use crate::packs::{self, Pack};
use crate::pages::{Sheet, switch};
use crate::reader::Hint;
use crate::theme::{self, Icon, icons, sm, tint, xs};
use crate::{pets, scene, sounds};
use eframe::egui::{self, Color32, CornerRadius, Painter, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::time::Duration;

const GAP: f32 = 12.0;
/// The height of the name below the picture of a theme.
const NAME: f32 = 34.0;

/// A small window in the colors of a theme.
pub fn window(painter: &Painter, rect: Rect, colors: &Palette, bend: f32) {
    let one = |rect: Rect, round: f32, color: Color32| {
        painter.rect_filled(rect, CornerRadius::same((round * bend).round() as u8), color);
    };
    let round = (11.0 * bend).round() as u8;
    painter.rect_filled(rect, CornerRadius { nw: round, ne: round, sw: 0, se: 0 }, colors.ground);
    let at = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(rect.min + vec2(x, y), vec2(w, h));
    for x in [10.0, 17.0, 24.0] {
        painter.circle_filled(rect.min + vec2(x, 10.0), 2.0, theme::mix(colors.text, 0.28, colors.ground));
    }
    let side = (rect.width() * 0.27).round();
    for (line, wide) in [0.75, 0.5, 0.62].into_iter().enumerate() {
        let color = if line == 0 { colors.second } else { theme::mix(colors.text, 0.22, colors.ground) };
        one(at(10.0, 25.0 + line as f32 * 11.0, (side - 20.0) * wide, 4.0), 2.0, color);
    }
    let page = Rect::from_min_max(rect.min + vec2(side, 18.0), rect.max - vec2(8.0, 0.0));
    let top = (8.0 * bend).round() as u8;
    painter.rect_filled(page, CornerRadius { nw: top, ne: top, sw: 0, se: 0 }, colors.canvas);
    let inner = page.width() - 24.0;
    let line = |y: f32, part: f32, color: Color32| {
        one(Rect::from_min_size(page.min + vec2(12.0, y), vec2(inner * part, 5.0)), 2.5, color);
    };
    line(13.0, 0.5, colors.text);
    line(25.0, 0.82, theme::mix(colors.text, 0.3, colors.ground));
    line(35.0, 0.64, theme::mix(colors.text, 0.3, colors.ground));
    let cap = Rect::from_min_size(pos2(page.right() - 46.0, page.bottom() - 23.0), vec2(34.0, 13.0));
    one(cap, 4.0, colors.primary);
}

/// A small window with this layout, in the colors that are worn now.
fn layout(painter: &Painter, rect: Rect, kind: Layout, on: bool) {
    let ink = |part: f32| tint(theme::text(), part);
    let one = |x: f32, y: f32, w: f32, h: f32, round: f32, color: Color32| {
        painter.rect_filled(Rect::from_min_size(rect.min + vec2(x, y), vec2(w, h)), round, color);
    };
    let accent = if on { theme::focus_line() } else { ink(0.45) };
    theme::fill(painter, rect, 8.0, theme::canvas());
    let (wide, high) = (rect.width(), rect.height());
    let chat = match kind {
        Layout::Messages => {
            one(0.0, 0.0, 22.0, high, 0.0, ink(0.07));
            for row in 0..3 {
                one(6.0, 10.0 + row as f32 * 16.0, 10.0, 10.0, 3.0, if row == 0 { accent } else { ink(0.25) });
            }
            for row in 0..3 {
                let y = 10.0 + row as f32 * 24.0;
                one(34.0, y + 1.0, 44.0, 4.0, 2.0, if row == 0 { accent } else { ink(0.5) });
                one(34.0, y + 9.0, 62.0, 3.0, 1.5, ink(0.2));
            }
            108.0
        }
        Layout::Studio => {
            one(0.0, 0.0, wide, 17.0, 0.0, ink(0.07));
            for tab in 0..3 {
                one(8.0 + tab as f32 * 38.0, 4.0, 34.0, 9.0, 3.0, if tab == 0 { accent } else { ink(0.16) });
            }
            for row in 0..4 {
                let y = 26.0 + row as f32 * 14.0;
                painter.circle_filled(rect.min + vec2(12.0, y + 3.0), 2.5, if row == 0 { accent } else { ink(0.3) });
                one(19.0, y, 52.0 - (row % 2) as f32 * 12.0, 4.0, 2.0, ink(0.4));
            }
            84.0
        }
    };
    let top = if kind == Layout::Studio { 17.0 } else { 0.0 };
    painter.vline(rect.left() + chat, rect.top() + top..=rect.bottom(), Stroke::new(1.0, theme::border()));
    let room = wide - chat - 24.0;
    one(chat + 12.0, top + 12.0, room * 0.7, 4.0, 2.0, ink(0.35));
    one(chat + 12.0, top + 21.0, room * 0.5, 4.0, 2.0, ink(0.2));
    one(chat + 12.0, high - 22.0, room, 13.0, 5.0, ink(0.1));
}

/// Something that can be chosen: its ground, its ring, and that it can be pressed.
pub fn tile(ui: &Ui, rect: Rect, name: &str, on: bool) -> Response {
    let response = ui.interact(rect, ui.scope_id().with(("look", name)), Sense::click());
    let near = motion::lit(ui, &response, response.hovered());
    let painter = ui.painter();
    theme::fill(painter, rect, 12.0, motion::blend(theme::popup_card(), theme::popup_control(), near));
    if on {
        theme::outline_of(painter, rect.expand(2.0), 14.0, 2.0, theme::focus_line());
    }
    crate::keyboard::named(ui, &response, name);
    crate::keyboard::ring(painter, &response, 12.0);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The words below a picture, in the middle of the tile.
pub fn name(painter: &Painter, rect: Rect, words: &str, on: bool) {
    let color = if on { theme::text() } else { theme::muted() };
    let words = sm(color).weight(if on { 730.0 } else { 560.0 }).lay(painter, words, rect.width() - 8.0);
    let at = pos2(rect.center().x - words.size().x / 2.0, rect.bottom() - NAME / 2.0 - words.size().y / 2.0);
    painter.galley(at, words, color);
}

fn head(ui: &Ui, left: f32, y: f32, words: &str) -> f32 {
    theme::title(theme::text()).label(ui, pos2(left, y), words);
    y + 36.0
}

/// `count` tiles of the same width beside each other.
fn row(left: f32, y: f32, width: f32, count: usize, height: f32) -> impl Fn(usize) -> Rect {
    let wide = (width - GAP * (count as f32 - 1.0)) / count as f32;
    move |place| {
        let at = vec2((place % count) as f32 * (wide + GAP), (place / count) as f32 * (height + GAP));
        Rect::from_min_size(pos2(left, y) + at, vec2(wide, height))
    }
}

/// A button with an icon and a word. Gives its left end too.
fn action(ui: &Ui, right: f32, top: f32, icon: Icon, words: &str, hint: &str) -> (Response, f32) {
    let galley = sm(theme::text()).weight(580.0).lay(ui.painter(), words, 160.0);
    let rect = Rect::from_min_max(pos2(right - galley.size().x - 42.0, top), pos2(right, top + 30.0));
    let response = ui.interact(rect, ui.scope_id().with(("look action", words)), Sense::click());
    let since = motion::mark(ui);
    key::key(ui, &response, rect, 8.0, theme::popup_control());
    icon.draw(ui.painter(), pos2(rect.left() + 18.0, rect.center().y), 15.0, theme::text());
    ui.painter().galley(pos2(rect.left() + 31.0, rect.center().y - galley.size().y / 2.0), galley, theme::text());
    motion::press(ui, &response, since);
    crate::keyboard::named(ui, &response, words);
    (response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(hint), rect.left())
}

/// What each part of the look can be.
fn options() -> Value {
    let ids = |all: Vec<&str>| json!(all);
    let mut scenes = json!([null]);
    scenes.as_array_mut().into_iter().for_each(|all| all.extend(scene::SCENES.map(|(id, _)| json!(id))));
    let mut typing = json!([null]);
    typing.as_array_mut().into_iter().for_each(|all| all.extend(sounds::SWITCHES.map(|(id, ..)| json!(id))));
    let either = json!([true, false]);
    json!({
        "layout": ["messages", "studio"], "stats": ids(crate::meters::STATS.iter().map(|(id, _)| *id).collect()),
        "theme": ids(look::THEMES.iter().map(|theme| theme.id).collect()),
        "mode": ["dark", "light", "system"],
        "corners": ["theme", "square", "sharp", "round", "soft"],
        "scene": scenes, "glass": either, "mascot": either, "pets": either, "pet_place": ["chat", "sidebar"],
        "pet": ids(pets::list().iter().map(|(id, _)| id.as_str()).collect()),
        "hat": ids(pets::HATS.iter().map(|(id, _)| *id).collect()),
        "typing": typing, "sound_done": either, "sound_asks": either,
        "project_bars": either, "effort_bars": either, "context_ring": either, "old_chrome": either,
    })
}

/// Adds a word to a list or takes it out.
fn flip(all: &mut Vec<String>, id: &str) {
    match all.iter().position(|it| it == id) {
        Some(place) => drop(all.remove(place)),
        None => all.push(id.to_owned()),
    }
}

fn meter(painter: &Painter, rect: Rect, share: f32) {
    theme::fill(painter, rect, 3.0, theme::border());
    let full = rect.with_max_x(rect.left() + rect.width() * share.clamp(0.0, 1.0));
    if full.width() > 1.0 {
        theme::fill(painter, full, 3.0, theme::focus_line());
    }
}

/// How round a small window is, from the corners that are chosen.
fn bend_of(choice: &Choice) -> f32 {
    match choice.bend() {
        Corners::Square => 0.0,
        Corners::Sharp => 0.3,
        Corners::Round | Corners::Theme => 1.0,
        Corners::Soft => 1.35,
    }
}

/// A switch with a picture of what it changes. Gives the bottom of the row, and whether it was pressed.
#[allow(clippy::too_many_arguments)]
fn choice_row(
    ui: &Ui,
    painter: &Painter,
    left: f32,
    y: f32,
    width: f32,
    words: &str,
    on: bool,
    draw: impl FnOnce(&Painter, Rect),
) -> (f32, bool) {
    let sample = if width < 560.0 { vec2(120.0, 64.0) } else { vec2(168.0, 72.0) };
    let strip = Rect::from_min_size(pos2(left, y), vec2(width, sample.y + 20.0));
    theme::fill(painter, strip, 12.0, theme::popup_card());
    let shown = Rect::from_min_size(strip.min + vec2(10.0, 10.0), sample);
    draw(painter, shown);
    painter.rect_stroke(shown, 8.0, Stroke::new(1.0, theme::border()), egui::StrokeKind::Inside);
    let room = (strip.right() - 62.0 - shown.right() - 16.0).max(40.0);
    let galley = sm(theme::text()).weight(580.0).lay(painter, words, room);
    let at = pos2(shown.right() + 16.0, strip.center().y - galley.size().y / 2.0);
    painter.galley(at, galley, theme::text());
    let pressed = switch(ui, pos2(strip.right() - 46.0, strip.center().y - 9.0), words, on).clicked();
    (strip.bottom(), pressed)
}

/// The white arrow on the blue send button.
fn send_arrow(painter: &Painter, center: egui::Pos2, color: Color32) {
    painter.circle_filled(center, 5.5, color);
    let back = center + vec2(-1.6, 0.0);
    let tip = center + vec2(2.6, 0.0);
    painter.add(egui::Shape::convex_polygon(
        vec![back + vec2(0.0, -2.2), tip, back + vec2(0.0, 2.2)],
        Color32::WHITE,
        egui::Stroke::NONE,
    ));
}

/// The heading, the thread list, the send button, and the bar under the chat.
fn bars_preview(painter: &Painter, rect: Rect, colors: &Palette, old: bool) {
    let painter = painter.with_clip_rect(rect);
    let fill = |place: Rect, round: f32, color: Color32| painter.rect_filled(place, round, color);
    let at = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(rect.min + vec2(x, y), vec2(w, h));
    fill(rect, 8.0, colors.canvas);
    let (wide, high) = (rect.width(), rect.height());
    if old {
        fill(at(0.0, 0.0, 48.0, high), 0.0, colors.ground);
        for row in 0..3 {
            let y = 8.0 + row as f32 * ((high - 16.0) / 3.0);
            let color = if row == 0 { colors.control_rest } else { theme::mix(colors.text, 0.14, colors.ground) };
            fill(at(6.0, y, 36.0, 11.0), 3.0, color);
        }
        let foot = 10.0;
        fill(at(48.0, high - foot, wide - 48.0, foot), 0.0, colors.surface);
        painter.hline(at(48.0, 0.0, wide, 1.0).x_range(), rect.bottom() - foot, Stroke::new(1.0, colors.border));
        for (place, color) in [colors.success, colors.warning].into_iter().enumerate() {
            fill(at(56.0 + place as f32 * 18.0, high - foot + 3.0, 10.0, 4.0), 2.0, color);
        }
        let box_top = high - foot - 18.0;
        fill(at(54.0, box_top, wide - 60.0, 14.0), 3.0, colors.composer);
        send_arrow(&painter, rect.min + vec2(wide - 16.0, box_top + 7.0), colors.primary);
    } else {
        fill(at(0.0, 0.0, wide, 16.0), 0.0, colors.ground);
        fill(at(8.0, 4.0, 44.0, 8.0), 3.0, colors.canvas);
        let ink = theme::mix(colors.text, 0.35, colors.canvas);
        fill(at(10.0, 24.0, (wide - 20.0) * 0.55, 4.0), 2.0, ink);
        fill(at(10.0, 32.0, (wide - 20.0) * 0.36, 4.0), 2.0, theme::mix(colors.text, 0.18, colors.canvas));
        fill(at(8.0, high - 20.0, wide - 16.0, 14.0), 7.0, colors.composer);
        send_arrow(&painter, rect.min + vec2(wide - 20.0, high - 13.0), colors.primary);
    }
}

/// A card over a picture: frosted when Glass is on, flat when it is off.
fn glass_preview(painter: &Painter, rect: Rect, colors: &Palette, glass: bool) {
    let painter = painter.with_clip_rect(rect);
    let wash = theme::mix(colors.second, 0.42, colors.canvas);
    painter.rect_filled(rect, 8.0, wash);
    for (y, part) in [(16.0, 0.62), (28.0, 0.4), (40.0, 0.5)] {
        let line = Rect::from_min_size(rect.min + vec2(12.0, y), vec2((rect.width() - 24.0) * part, 5.0));
        painter.rect_filled(line, 2.5, theme::mix(colors.text, 0.22, wash));
    }
    let card = Rect::from_min_max(rect.min + vec2(36.0, 10.0), rect.max - vec2(8.0, 10.0));
    if glass {
        let milk = if colors.dark { 0.22 } else { 0.62 };
        painter.rect_filled(card, 8.0, theme::mix(Color32::WHITE, milk, wash));
        let edge = theme::mix(Color32::WHITE, 0.72, colors.border);
        painter.rect_stroke(card, 8.0, Stroke::new(1.2, edge), egui::StrokeKind::Inside);
    } else {
        painter.rect_filled(card, 8.0, colors.panel);
    }
}

/// Project tabs in the project's color, or the flat gray.
fn project_preview(painter: &Painter, rect: Rect, colors: &Palette, on: bool) {
    let painter = painter.with_clip_rect(rect);
    let ink = theme::PROJECT_COLORS[11].1;
    let page = colors.canvas;
    let (strip, band, front, line) = if on {
        (
            theme::mix(ink, 0.24, page),
            theme::mix(ink, 0.16, page),
            theme::mix(ink, 0.45, page),
            theme::mix(ink, 0.35, page),
        )
    } else {
        (colors.ground, page, colors.control_rest, colors.border)
    };
    painter.rect_filled(rect, 8.0, page);
    let high = rect.height();
    painter.rect_filled(Rect::from_min_size(rect.min, vec2(28.0, high)), 0.0, strip);
    painter.circle_filled(rect.min + vec2(14.0, 18.0), 6.0, ink);
    painter.circle_filled(rect.min + vec2(14.0, 38.0), 6.0, theme::mix(colors.text, 0.22, strip));
    let band_rect = Rect::from_min_max(rect.min + vec2(28.0, 0.0), pos2(rect.right(), rect.top() + 20.0));
    painter.rect_filled(band_rect, 0.0, band);
    painter.hline(band_rect.x_range(), band_rect.bottom(), Stroke::new(1.0, line));
    let open = Rect::from_min_size(band_rect.min + vec2(6.0, 4.0), vec2(52.0, 12.0));
    painter.rect_filled(open, 4.0, front);
    let shut = Rect::from_min_size(pos2(open.right() + 4.0, open.top()), vec2(36.0, 12.0));
    painter.rect_filled(shut, 4.0, theme::mix(colors.text, 0.1, band));
}

/// The effort beside the model name: bars, or the word.
fn effort_preview(painter: &Painter, rect: Rect, colors: &Palette, bars: bool) {
    let painter = painter.with_clip_rect(rect);
    painter.rect_filled(rect, 8.0, colors.canvas);
    let button = Rect::from_center_size(rect.center(), vec2((rect.width() - 16.0).max(40.0), 28.0));
    painter.rect_filled(button, 8.0, colors.composer);
    painter.circle_filled(button.min + vec2(16.0, 14.0), 6.0, colors.second);
    let name = sm(colors.text).weight(500.0).lay(&painter, "Opus", 64.0);
    let after = name.size().x;
    painter.galley(button.min + vec2(28.0, 4.0), name, colors.text);
    if bars {
        for level in 0..4 {
            let high = 4.0 + 8.0 * (level as f32 + 1.0) / 4.0;
            let left = button.left() + 36.0 + after + level as f32 * 7.0;
            let bar = Rect::from_min_max(pos2(left, button.top() + 20.0 - high), pos2(left + 3.0, button.top() + 20.0));
            let color = if level < 3 { colors.text } else { theme::mix(colors.text, 0.24, colors.composer) };
            painter.rect_filled(bar, 1.5, color);
        }
    } else {
        let word = sm(colors.muted).weight(500.0).lay(&painter, "high", 48.0);
        painter.galley(button.min + vec2(34.0 + after, 4.0), word, colors.muted);
    }
}

/// The ring of used context at the end of the model button, or the button without it.
fn ring_preview(painter: &Painter, rect: Rect, colors: &Palette, on: bool) {
    let painter = painter.with_clip_rect(rect);
    painter.rect_filled(rect, 8.0, colors.canvas);
    let wide = if on { rect.width() - 16.0 } else { (rect.width() - 16.0) * 0.72 };
    let button = Rect::from_center_size(rect.center(), vec2(wide.max(40.0), 28.0));
    painter.rect_filled(button, 8.0, colors.composer);
    painter.circle_filled(button.min + vec2(16.0, 14.0), 6.0, colors.second);
    let name = sm(colors.text).weight(500.0).lay(&painter, "Opus", 64.0);
    painter.galley(button.min + vec2(28.0, 4.0), name, colors.text);
    if on {
        let center = pos2(button.right() - 16.0, button.center().y);
        let quiet = theme::mix(colors.muted, 0.35, colors.composer);
        painter.circle_stroke(center, 9.0, Stroke::new(1.6, quiet));
        let arc = (0..=16).map(|step| {
            let turn = step as f32 / 16.0 * 0.42 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            center + egui::Vec2::angled(turn) * 9.0
        });
        painter.line(arc.collect(), Stroke::new(1.6, colors.success));
        let number = xs(colors.text).size(9.0, 11.0).weight(600.0).lay(&painter, "42", 20.0);
        painter.galley(center - number.size() / 2.0, number, colors.text);
    }
}

/// A speaker, lit while the chime is on.
fn sound_preview(painter: &Painter, rect: Rect, on: bool, colors: &Palette) {
    let ground = if on { theme::mix(colors.primary, 0.18, colors.canvas) } else { colors.canvas };
    painter.rect_filled(rect, 8.0, ground);
    let icon = if on { icons::VOLUME_2 } else { icons::VOLUME_X };
    icon.draw(painter, rect.center(), 18.0, if on { colors.primary } else { colors.muted });
}

/// One reading on the bar under the chat, as a sample. Gives how wide it is.
fn paint_meter(painter: &Painter, id: &str, x: f32, line: f32, colors: &Palette) -> f32 {
    let (icon, label, text, fill): (Icon, Option<&str>, &str, Option<f32>) = match id {
        "five" => (icons::GAUGE, Some("5h"), "72%", Some(0.72)),
        "week" => (icons::GAUGE, Some("7d"), "40%", Some(0.40)),
        "context" => (icons::MESSAGES_SQUARE, None, "24%", Some(0.24)),
        "cost" => (icons::COINS, None, "$12", None),
        "tokens" => (icons::HASH, None, "3.4M", None),
        "agents" => (icons::BOT, None, "2", None),
        "ram" => (icons::MEMORY_STICK, None, "61%", Some(0.61)),
        "cpu" => (icons::CPU, None, "35%", Some(0.35)),
        "gpu" => (icons::GPU, None, "8%", Some(0.08)),
        "network" => (icons::WIFI, None, "1.2", Some(0.22)),
        "disk" => (icons::HARD_DRIVE, None, "5%", Some(0.05)),
        _ => return 0.0,
    };
    let mut at = x;
    if let Some(label) = label {
        at += xs(colors.muted).weight(600.0).at(painter, pos2(at, line), label) + 4.0;
    } else {
        icon.draw(painter, pos2(at + 7.0, line + 8.0), 14.0, colors.muted);
        at += 18.0;
    }
    if let Some(fill) = fill {
        let color = if fill > 0.6 { colors.warning } else { colors.success };
        let track = Rect::from_min_size(pos2(at, line + 1.0), vec2(4.0, 14.0));
        painter.rect_filled(track, 2.0, theme::mix(colors.muted, 0.28, colors.surface));
        let high = (14.0 * fill).max(2.0);
        painter.rect_filled(track.with_min_y(track.bottom() - high), 2.0, color);
        at += 8.0;
    }
    at + xs(colors.text).weight(600.0).at(painter, pos2(at, line), text) - x
}

/// The bar under the chat, with the meters that are on. Gives where the next row starts.
fn bar_preview(ui: &Ui, painter: &Painter, left: f32, y: f32, width: f32, stats: &[String], colors: &Palette) -> f32 {
    let ids: Vec<&str> =
        crate::meters::STATS.iter().map(|(id, _)| *id).filter(|id| stats.iter().any(|one| one == id)).collect();
    let mut ghost = painter.clone();
    ghost.set_invisible();
    let widths: Vec<f32> = ids.iter().map(|id| paint_meter(&ghost, id, 0.0, 0.0, colors)).collect();
    let gap = 16.0;
    let room = width - 24.0;
    let mut rows = 1usize;
    let mut used = 0.0;
    for wide in &widths {
        if used > 0.0 && used + gap + *wide > room {
            rows += 1;
            used = *wide;
        } else {
            used = if used == 0.0 { *wide } else { used + gap + *wide };
        }
    }
    let high = if ids.is_empty() { 40.0 } else { 12.0 + rows as f32 * 26.0 + 8.0 };
    let strip = Rect::from_min_size(pos2(left, y), vec2(width, high));
    painter.rect_filled(strip, 10.0, colors.surface);
    painter.hline(strip.x_range(), strip.top() + 0.5, Stroke::new(1.0, colors.border));
    if ids.is_empty() {
        xs(colors.muted).label(ui, pos2(left + 14.0, strip.top() + 12.0), "The bar is empty.");
        return strip.bottom() + 10.0;
    }
    let mut x = left + 12.0;
    let mut row = 0.0;
    for (id, wide) in ids.into_iter().zip(widths) {
        if x > left + 12.0 && x + wide > strip.right() - 12.0 {
            row += 1.0;
            x = left + 12.0;
        }
        paint_meter(painter, id, x, strip.top() + 10.0 + row * 26.0, colors);
        x += wide + gap;
    }
    strip.bottom() + 10.0
}

/// The card of one pack. The bools are Download and Uninstall.
fn addon(ui: &Ui, painter: &Painter, left: f32, y: f32, width: f32, pack: &Pack) -> (f32, bool, bool) {
    let status = packs::status(pack.id);
    let working = status.as_ref().is_some_and(|status| status.error.is_none());
    let extra = if status.is_some() { 28.0 } else { 0.0 };
    let card = Rect::from_min_size(pos2(left, y), vec2(width, 78.0 + extra));
    theme::fill(painter, card, 12.0, theme::popup_card());
    sm(theme::text()).weight(580.0).label(ui, pos2(left + 16.0, y + 14.0), pack.name);
    xs(theme::muted()).within(painter, pos2(left + 16.0, y + 38.0), pack.about, width - 168.0);
    let mut get = false;
    let mut remove = false;
    if working {
        let status = status.unwrap();
        let words = format!("Downloading {} of {}", status.got, status.size.max(1));
        xs(theme::muted()).label(ui, pos2(left + 16.0, y + 62.0), &words);
        let share = status.got as f32 / status.size.max(1) as f32;
        meter(painter, Rect::from_min_size(pos2(left + 16.0, y + 84.0), vec2(width - 32.0, 6.0)), share);
    } else {
        if let Some(status) = status.filter(|status| status.error.is_some()) {
            xs(theme::muted()).within(
                painter,
                pos2(left + 16.0, y + 62.0),
                status.error.as_deref().unwrap_or(""),
                width - 32.0,
            );
        }
        let words = if packs::installed(pack.id) { "Uninstall" } else { "Download" };
        let galley = sm(theme::text()).weight(580.0).lay(painter, words, 120.0);
        let rect = Rect::from_min_size(
            pos2(card.right() - galley.size().x - 28.0, y + 24.0),
            vec2(galley.size().x + 16.0, 30.0),
        );
        let response = ui.interact(rect, ui.scope_id().with(("pack", pack.id, words)), Sense::click());
        key::key(ui, &response, rect, 8.0, theme::popup_control());
        painter.galley(pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0), galley, theme::text());
        if response.clicked() {
            if packs::installed(pack.id) { remove = true } else { get = true }
        }
    }
    (card.bottom() + GAP, get, remove)
}

impl App {
    pub fn open_look_page(&mut self) {
        self.open_sheet(Sheet::Settings);
        self.pages.look_shown = true;
    }

    pub fn wear(&mut self, choice: Choice) {
        if choice != self.stored.look {
            self.stored.look = choice.clone();
            slop_factory_server::provide_look(look::for_phone(&choice));
            look::choose(choice);
            self.ctx.request_repaint();
        }
    }

    /// What `slop look` says, after changing one part when it names one.
    pub fn cli_look(&mut self, part: Option<&str>, value: Option<&str>) -> Result<Value, String> {
        let options = options();
        if let (Some(part), Some(value)) = (part, value) {
            let known = options.get(part).and_then(Value::as_array);
            let known = known.ok_or_else(|| format!("There is no {part}. Run slop look to see what there is."))?;
            let several = part == "stats";
            let value = match value {
                "true" | "on" => json!(true),
                "false" | "off" => json!(false),
                // No hat is an empty word, no picture and no sound are nothing.
                "none" if part == "hat" => json!(""),
                "none" => Value::Null,
                value => json!(value),
            };
            let value = match value.as_str() {
                Some(words) if several => words.split(',').map(str::trim).collect(),
                _ if several => json!([]),
                _ => value,
            };
            let fits = |one: &Value| known.contains(one);
            if !value.as_array().map_or_else(|| fits(&value), |all| all.iter().all(fits)) {
                return Err(format!("{part} cannot be that. Run slop look to see what there is."));
            }
            let mut choice = json!(self.stored.look);
            choice[part] = value;
            self.wear(serde_json::from_value(choice).map_err(|error| error.to_string())?);
        }
        Ok(json!({ "look": self.stored.look, "options": options }))
    }

    /// Puts one of `meters::STATS` below the list of agents, or takes it away.
    pub fn toggle_stat(&mut self, id: &str) {
        let mut next = self.stored.look.clone();
        flip(&mut next.stats, id);
        self.wear(next);
    }

    /// From light to dark and back, whatever the computer has.
    pub fn turn_light(&mut self, ctx: &egui::Context) {
        let dark = self.stored.look.is_dark(ctx.system_theme() != Some(egui::Theme::Light));
        let mode = if dark { Mode::Light } else { Mode::Dark };
        self.wear(Choice { mode, ..self.stored.look.clone() });
    }

    pub fn look_page(&mut self, ui: &mut Ui, area: Rect) {
        let mut next = self.stored.look.clone();
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area));
        egui::ScrollArea::vertical().id_salt("look").auto_shrink(false).show(&mut inside, |ui| {
            let corner = ui.max_rect().min;
            let width = (area.width() - 60.0).min(760.0);
            let left = area.center().x - width / 2.0;
            let small = width < 560.0;
            let painter = ui.painter().clone();
            let mut y = corner.y + 14.0;
            if packs::working() {
                ui.ctx().request_repaint_after(Duration::from_millis(200));
            }

            let (shuffle, end) =
                action(ui, left + width, y - 4.0, icons::SHUFFLE, "Surprise me", "Another theme and picture");
            if shuffle.clicked() {
                next = next.shuffled(self.now.unsigned_abs());
            }
            if next != Choice::yours() && !small {
                let (back, _) = action(ui, end - 10.0, y - 4.0, icons::REFRESH_CW, "Reset", "Every switch, as it was");
                if back.clicked() {
                    next = Choice::yours();
                }
            }
            let system_dark = ui.ctx().system_theme() != Some(egui::Theme::Light);
            y = head(ui, left, y, "Bars");
            let colors = next.palette(next.is_dark(system_dark));
            let classic = next.old_chrome;
            let (bottom, pressed) = choice_row(ui, &painter, left, y, width, "Classic", classic, |painter, rect| {
                bars_preview(painter, rect, &colors, classic);
            });
            if pressed {
                next.old_chrome ^= true;
            }
            y = bottom + 8.0;
            xs(theme::muted()).label(
                ui,
                pos2(left, y),
                "The heading, the thread list, the send button, and the bar under the chat.",
            );
            y += 22.0 + 24.0;

            y = head(ui, left, y, "Layout");
            let place = row(left, y, width, 2, 96.0 + NAME);
            for (number, (kind, words)) in
                [(Layout::Messages, "Messages"), (Layout::Studio, "Studio")].into_iter().enumerate()
            {
                let rect = place(number);
                let on = next.layout == kind;
                if tile(ui, rect, words, on).clicked() {
                    next.layout = kind;
                }
                layout(
                    &painter,
                    Rect::from_min_max(rect.min + vec2(10.0, 10.0), pos2(rect.right() - 10.0, rect.top() + 96.0)),
                    kind,
                    on,
                );
                name(&painter, rect, words, on);
            }
            y = place(0).bottom() + 32.0;

            y = head(ui, left, y, "Bottom bar");
            let colors = next.palette(next.is_dark(system_dark));
            y = bar_preview(ui, &painter, left, y, width, &next.stats, &colors);
            let place = row(left, y, width, if small { 2 } else { 4 }, 38.0);
            for (number, (id, words)) in crate::meters::STATS.into_iter().enumerate() {
                if crate::pages::pill(ui, place(number), words, next.stats.iter().any(|it| it == id)).clicked() {
                    flip(&mut next.stats, id);
                }
            }
            y = place(crate::meters::STATS.len() - 1).bottom() + 32.0;

            y = head(ui, left, y, "Colors");
            xs(theme::muted()).label(
                ui,
                pos2(left, y),
                "A color is only colors. Pictures, sounds, and icons are separate.",
            );
            y += 28.0;
            let dark = next.is_dark(system_dark);
            let count = if small { 2 } else { 4 };
            let high = 100.0;
            let mut themes: Vec<&look::Theme> = THEMES.iter().collect();
            if let Some(place) = themes.iter().position(|theme| theme.id == "yours") {
                let theme = themes.remove(place);
                themes.insert(0, theme);
            }
            let place = row(left, y, width, count, high + NAME);
            for (number, theme) in themes.iter().enumerate() {
                let rect = place(number);
                let on = next.theme == theme.id;
                if tile(ui, rect, theme.name, on).clicked() {
                    next.theme = theme.id.into();
                }
                let shown = Choice { theme: theme.id.into(), ..next.clone() };
                window(&painter, rect.with_max_y(rect.top() + high), &shown.palette(dark), bend_of(&shown));
                name(&painter, rect, theme.name, on);
            }
            y = place(themes.len() - 1).bottom() + 32.0;

            y = head(ui, left, y, "Light or dark");
            let high = if small { 64.0 } else { 86.0 };
            let place = row(left, y, width, 3, high + NAME);
            let bend = bend_of(&next);
            for (number, (mode, words)) in
                [(Mode::Dark, "Dark"), (Mode::Light, "Light"), (Mode::System, "Auto")].into_iter().enumerate()
            {
                let rect = place(number);
                let on = next.mode == mode;
                let response = tile(ui, rect, words, on);
                if mode == Mode::System {
                    response.clone().hint("As the computer has it");
                }
                if response.clicked() {
                    next.mode = mode;
                }
                let picture =
                    Rect::from_min_max(rect.min + vec2(8.0, 8.0), pos2(rect.right() - 8.0, rect.top() + high));
                let mark = match mode {
                    Mode::Dark => {
                        window(&painter, picture, &next.palette(true), bend);
                        icons::MOON
                    }
                    Mode::Light => {
                        window(&painter, picture, &next.palette(false), bend);
                        icons::SUN
                    }
                    Mode::System => {
                        let mid = picture.center().x;
                        window(&painter, picture.with_max_x(mid - 1.0), &next.palette(true), bend);
                        window(&painter, picture.with_min_x(mid + 1.0), &next.palette(false), bend);
                        icons::MONITOR
                    }
                };
                let color = if on { theme::text() } else { theme::muted() };
                let galley = sm(color).weight(if on { 730.0 } else { 560.0 }).lay(&painter, words, rect.width() - 36.0);
                let start = rect.center().x - (galley.size().x + 22.0) / 2.0;
                let band = rect.bottom() - NAME / 2.0;
                mark.draw(&painter, pos2(start + 8.0, band), 15.0, if on { theme::focus_line() } else { color });
                painter.galley(pos2(start + 22.0, band - galley.size().y / 2.0), galley, color);
            }
            y = place(2).bottom() + 32.0;

            y = head(ui, left, y, "Background");
            let colors = next.palette(next.is_dark(system_dark));
            let glass = next.glass;
            let (bottom, pressed) = choice_row(ui, &painter, left, y, width, "Glass", glass, |painter, rect| {
                glass_preview(painter, rect, &colors, glass);
            });
            if pressed {
                next.glass ^= true;
            }
            y = bottom + GAP;
            let project = next.project_bars;
            let (bottom, pressed) =
                choice_row(ui, &painter, left, y, width, "Project color", project, |painter, rect| {
                    project_preview(painter, rect, &colors, project);
                });
            if pressed {
                next.project_bars ^= true;
            }
            y = bottom + 32.0;

            y = head(ui, left, y, "Message box");
            let colors = next.palette(next.is_dark(system_dark));
            let effort = next.effort_bars;
            let (bottom, pressed) = choice_row(ui, &painter, left, y, width, "Effort bars", effort, |painter, rect| {
                effort_preview(painter, rect, &colors, effort);
            });
            if pressed {
                next.effort_bars ^= true;
            }
            y = bottom + GAP;
            let ring = next.context_ring;
            let (bottom, pressed) = choice_row(ui, &painter, left, y, width, "Context ring", ring, |painter, rect| {
                ring_preview(painter, rect, &colors, ring);
            });
            if pressed {
                next.context_ring ^= true;
            }
            y = bottom + 32.0;

            y = head(ui, left, y, "Corners");
            let all = [
                (Corners::Theme, "Theme", 8),
                (Corners::Square, "Square", 0),
                (Corners::Sharp, "Sharp", 3),
                (Corners::Round, "Round", 12),
                (Corners::Soft, "Soft", 24),
            ];
            let place = row(left, y, width, if small { 3 } else { 5 }, 92.0);
            for (number, (corners, words, round)) in all.into_iter().enumerate() {
                let rect = place(number);
                let on = next.corners == corners;
                if tile(ui, rect, words, on).clicked() {
                    next.corners = corners;
                }
                let part = Rect::from_center_size(pos2(rect.center().x, rect.top() + 38.0), vec2(72.0, 36.0));
                let color = if on { theme::focus_line() } else { theme::muted() };
                painter.rect(part, round.min(18), tint(color, 0.16), Stroke::new(2.5, color), egui::StrokeKind::Inside);
                name(&painter, rect, words, on);
            }
            y = place(4).bottom() + 32.0;

            y = head(ui, left, y, "Downloads");
            if let Some(pack) = packs::pack("wallpapers") {
                let (bottom, get, remove) = addon(ui, &painter, left, y, width, pack);
                y = bottom;
                if get {
                    packs::download(pack.id);
                }
                if remove {
                    let _ = packs::uninstall(pack.id);
                    next.scene = None;
                }
            }
            if packs::installed("wallpapers") {
                let count = if small { 3 } else { 5 };
                let place = row(left, y, width, count, 84.0 + NAME);
                let none = std::iter::once(("", "None"));
                for (number, (id, words)) in none.chain(crate::scene::SCENES).enumerate() {
                    let rect = place(number);
                    let on = next.scene.as_deref().unwrap_or_default() == id;
                    if tile(ui, rect, words, on).clicked() {
                        next.scene = (!id.is_empty()).then(|| id.to_owned());
                    }
                    let shown =
                        Rect::from_min_max(rect.min + vec2(4.0, 4.0), pos2(rect.right() - 4.0, rect.top() + 84.0));
                    let round = CornerRadius::same(theme::bend(shown, 9.0) as u8);
                    match (ui.is_rect_visible(rect) && !id.is_empty())
                        .then(|| crate::scene::small(ui.ctx(), id))
                        .flatten()
                    {
                        Some(picture) => {
                            let shape = shown.width() / shown.height() / 1.6;
                            let cut =
                                Rect::from_center_size(pos2(0.5, 0.5), vec2(shape.min(1.0), (1.0 / shape).min(1.0)));
                            egui::Image::new((picture.id(), shown.size()))
                                .uv(cut)
                                .corner_radius(round)
                                .paint_at(ui, shown);
                        }
                        None => _ = painter.rect_filled(shown, round, theme::canvas()),
                    }
                    name(&painter, rect, words, on);
                }
                y = place(crate::scene::SCENES.len()).bottom() + 32.0;
            }
            if let Some(pack) = packs::pack("sounds") {
                let (bottom, get, remove) = addon(ui, &painter, left, y, width, pack);
                y = bottom;
                if get {
                    packs::download(pack.id);
                }
                if remove {
                    let _ = packs::uninstall(pack.id);
                    next.typing = None;
                }
            }
            if packs::installed("sounds") {
                let place = row(left, y, width, if small { 2 } else { 4 }, 52.0);
                let none = std::iter::once(("", "None", ""));
                let switches = crate::sounds::SWITCHES.iter().map(|(id, name, feel, _)| (*id, *name, *feel));
                for (number, (id, words, feel)) in none.chain(switches).enumerate() {
                    let rect = place(number);
                    let on = next.typing.as_deref().unwrap_or_default() == id;
                    if tile(ui, rect, words, on).clicked() {
                        next.typing = (!id.is_empty()).then(|| id.to_owned());
                        crate::sounds::sample(id);
                    }
                    let color = if on { theme::text() } else { theme::muted() };
                    let top = rect.top() + if feel.is_empty() { 16.0 } else { 8.0 };
                    let look = sm(color).weight(if on { 730.0 } else { 560.0 });
                    look.within(&painter, pos2(rect.left() + 14.0, top), words, rect.width() - 24.0);
                    xs(theme::muted()).within(
                        &painter,
                        pos2(rect.left() + 14.0, top + 20.0),
                        feel,
                        rect.width() - 24.0,
                    );
                }
                y = place(crate::sounds::SWITCHES.len()).bottom() + 32.0;
            }
            if let Some(pack) = packs::pack("icons") {
                let (bottom, get, remove) = addon(ui, &painter, left, y, width, pack);
                y = bottom + 20.0;
                if get {
                    packs::download(pack.id);
                }
                if remove {
                    let _ = packs::uninstall(pack.id);
                }
            }
            if let Some(pack) = packs::pack("pets") {
                let (bottom, get, remove) = addon(ui, &painter, left, y, width, pack);
                y = bottom;
                if get {
                    packs::download(pack.id);
                }
                if remove {
                    let _ = packs::uninstall(pack.id);
                    next.pets = false;
                }
            }
            if packs::installed("pets") {
                y = head(ui, left, y, "Pet");
                let place = row(left, y, width, 3, 44.0);
                let places = [
                    (false, next.pet_place, "Off"),
                    (true, crate::look::PetPlace::Chat, "In the chat"),
                    (true, crate::look::PetPlace::Sidebar, "In the sidebar"),
                ];
                for (number, (pets_on, walks, words)) in places.into_iter().enumerate() {
                    let rect = place(number);
                    let on = next.pets == pets_on && (!pets_on || next.pet_place == walks);
                    if tile(ui, rect, words, on).clicked() {
                        (next.pets, next.pet_place) = (pets_on, walks);
                    }
                    name(&painter, rect.with_max_y(rect.center().y + NAME / 2.0), words, on);
                }
                y = place(2).bottom() + GAP;
                let animals = pets::list();
                let count = if small { 4 } else { 8 };
                let place = row(left, y, width, count, 62.0 + NAME);
                for (number, (id, words)) in animals.iter().enumerate() {
                    let rect = place(number);
                    let on = next.pets && next.pet == *id;
                    if tile(ui, rect, words, on).clicked() {
                        (next.pets, next.pet) = (true, id.clone());
                    }
                    let middle = pos2(rect.center().x, rect.top() + 38.0);
                    if ui.is_rect_visible(rect) {
                        crate::pets::paint(&painter, middle, 48.0, id, "");
                    }
                    name(&painter, rect, words, on);
                }
                if !animals.is_empty() {
                    y = place(animals.len() - 1).bottom() + 32.0;
                }
                y = head(ui, left, y, "Hat for good work");
                let worn = next.pet.clone();
                let place = row(left, y, width, if small { 4 } else { 7 }, 62.0 + NAME);
                for (number, (id, words)) in crate::pets::HATS.into_iter().enumerate() {
                    let rect = place(number);
                    let on = next.hat == id;
                    if tile(ui, rect, words, on).clicked() {
                        next.hat = id.to_owned();
                    }
                    if ui.is_rect_visible(rect) {
                        crate::pets::paint(&painter, pos2(rect.center().x, rect.top() + 38.0), 48.0, &worn, id);
                    }
                    name(&painter, rect, words, on);
                }
                y = place(crate::pets::HATS.len() - 1).bottom() + 32.0;
            }

            y = head(ui, left, y, "Other sounds");
            let card = Rect::from_min_size(pos2(left, y), vec2(width, 96.0));
            theme::fill(&painter, card, 12.0, theme::popup_card());
            theme::rule(&painter, card.left() + 16.0, card.right() - 16.0, card.top() + 48.0, theme::border());
            let colors = next.palette(next.is_dark(system_dark));
            let sounds = [
                ("An agent is done", crate::sounds::Sound::Done, &mut next.sound_done),
                ("An agent needs you", crate::sounds::Sound::Asks, &mut next.sound_asks),
            ];
            for (number, (words, sound, on)) in sounds.into_iter().enumerate() {
                let top = card.top() + number as f32 * 48.0;
                let well = Rect::from_min_size(pos2(left + 12.0, top + 8.0), vec2(44.0, 32.0));
                sound_preview(&painter, well, *on, &colors);
                sm(theme::text()).weight(580.0).label(ui, pos2(left + 68.0, top + 14.0), words);
                if switch(ui, pos2(card.right() - 46.0, top + 15.0), words, *on).clicked() {
                    *on ^= true;
                    if *on {
                        crate::sounds::play(sound);
                    }
                }
            }
            y = card.bottom() + 32.0;

            y = head(ui, left, y, "Company");
            let card = Rect::from_min_size(pos2(left, y), vec2(width, 76.0));
            theme::fill(&painter, card, 12.0, theme::popup_card());
            let face = if next.mascot { Scene::Hello } else { Scene::Sleep };
            mascot::paint(ui, card.min + vec2(46.0, 40.0), 62.0, face);
            sm(theme::text()).weight(580.0).label(ui, pos2(left + 88.0, y + 29.0), "Stack");
            if switch(ui, pos2(card.right() - 46.0, card.top() + 29.0), "Stack", next.mascot).clicked() {
                next.mascot ^= true;
            }
            let end = pos2(area.right() - 16.0, card.bottom() + 28.0);
            ui.allocate_rect(Rect::from_min_max(corner, end), Sense::hover());
        });
        self.wear(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_is_worn_at_once_and_kept() {
        let (mut app, _wire) = crate::app::fake::window();
        app.wear(Choice { theme: "clay".into(), mode: Mode::Dark, ..Choice::default() });
        assert_eq!(app.stored.look.theme, "clay");
        assert_eq!(look::chosen().unwrap().theme, "clay");
        let ctx = app.ctx.clone();
        app.turn_light(&ctx);
        assert_eq!((app.stored.look.mode, app.stored.look.theme.as_str()), (Mode::Light, "clay"));
        app.turn_light(&ctx);
        assert_eq!(app.stored.look.mode, Mode::Dark);
    }

    #[test]
    fn an_agent_can_change_the_look() {
        let (mut app, _wire) = crate::app::fake::window();
        for (part, value) in options().as_object().unwrap() {
            for value in value.as_array().unwrap() {
                let word = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
                let word = if value.is_null() || word.is_empty() { "none".to_owned() } else { word };
                let answer = app.cli_look(Some(part), Some(&word)).unwrap();
                let value = if part == "stats" { &json!([value]) } else { value };
                assert_eq!(&answer["look"][part], value, "{part}");
            }
        }
        let before = app.stored.look.clone();
        assert!(
            app.cli_look(Some("theme"), Some("nothing")).is_err() && app.cli_look(Some("made"), Some("1")).is_err()
        );
        assert_eq!(app.stored.look, before);
    }

    #[test]
    fn a_surprise_always_brings_another_theme_and_keeps_how_one_works() {
        let mine = Choice { mode: Mode::Light, corners: Corners::Sharp, ..Choice::default() };
        for seed in 0..500 {
            let other = mine.shuffled(seed);
            assert_ne!(other.theme, mine.theme);
            assert!(THEMES.iter().any(|theme| theme.id == other.theme));
            assert_eq!((other.mode, other.corners), (Mode::Light, Corners::Sharp));
        }
    }
}
