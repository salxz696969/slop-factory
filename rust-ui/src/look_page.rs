//! The page "Appearance" of the settings. What is chosen there is worn at once, by all windows.
//! Each choice is its own. Pictures, keyboard sounds, file icons, and pets are packs.

use crate::app::App;
use crate::key;
use crate::look::{self, Choice, Corners, Layout, Mode, Palette, THEMES};
use crate::mascot::{self, Scene};
use crate::motion;
use crate::packs::{self, Pack};
use crate::pages::Sheet;
use crate::reader::Hint;
use crate::theme::{self, Icon, icons, sm, tint, xs};
use crate::{pets, scene, sounds};
use eframe::egui::{self, Color32, CornerRadius, Painter, Pos2, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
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

/// Two pictures of one choice. The first is the one that is on when `on` is true.
/// Gives the bottom of the row, and which one was picked.
#[allow(clippy::too_many_arguments)]
fn pair_of(
    ui: &Ui,
    painter: &Painter,
    left: f32,
    y: f32,
    width: f32,
    on: bool,
    first: &str,
    second: &str,
    high: f32,
    draw: impl Fn(&Ui, &Painter, Rect, bool),
) -> (f32, Option<bool>) {
    let place = row(left, y, width, 2, high + NAME);
    let mut picked = None;
    for (number, (words, chosen, state)) in [(first, on, true), (second, !on, false)].into_iter().enumerate() {
        let rect = place(number);
        if tile(ui, rect, words, chosen).clicked() {
            picked = Some(state);
        }
        let sample = Rect::from_min_max(rect.min + vec2(8.0, 8.0), pos2(rect.right() - 8.0, rect.top() + high));
        draw(ui, painter, sample, state);
        name(painter, rect, words, chosen);
    }
    (place(0).bottom(), picked)
}

/// A real window, kept for the pictures on this page.
fn shot(ctx: &egui::Context, png: &'static [u8]) -> egui::TextureHandle {
    let id = egui::Id::unique(("look shot", png.as_ptr() as usize));
    if let Some(texture) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return texture;
    }
    let image = image::load_from_memory(png).expect("a picture of the window").to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
    let texture = ctx.load_texture("look shot", color, egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
    texture
}

/// The whole picture.
const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

/// Draws one real screenshot. `view`, `marks`, and `circles` are fractions of that picture.
/// A mark is x, y, width, height. A circle is x, y, and a radius as a fraction of the picture's width.
/// Those spots stay bright and get a blue edge. The rest is dimmed, so only the change stands out.
/// The picture keeps the shape of the pixels. It is never stretched to fill the tile.
fn photo(
    ui: &Ui,
    painter: &Painter,
    rect: Rect,
    png: &'static [u8],
    view: [f32; 4],
    marks: &[[f32; 4]],
    circles: &[[f32; 3]],
) {
    let texture = shot(ui.ctx(), png);
    let size = texture.resolution();
    let shape = (view[2] * size[0] as f32) / (view[3] * size[1] as f32).max(0.001);
    let shown = fit_inside(rect, shape);
    let uv = Rect::from_min_max(pos2(view[0], view[1]), pos2(view[0] + view[2], view[1] + view[3]));
    let painter = painter.with_clip_rect(shown);
    painter.image(texture.id(), shown, uv, Color32::WHITE);
    painter.rect_filled(shown, 0.0, Color32::from_black_alpha(72));
    let ink = Color32::from_rgb(37, 99, 235);
    let wash = Color32::from_rgba_unmultiplied(37, 99, 235, 36);
    let at = |x: f32, y: f32| {
        shown.min + vec2((x - view[0]) / view[2] * shown.width(), (y - view[1]) / view[3] * shown.height())
    };
    for mark in marks {
        let place = Rect::from_min_size(
            at(mark[0], mark[1]),
            vec2(mark[2] / view[2] * shown.width(), mark[3] / view[3] * shown.height()),
        );
        let place = shown.intersect(place);
        if place.width() < 2.0 || place.height() < 2.0 {
            continue;
        }
        let round = (place.width().min(place.height()) * 0.22).clamp(2.0, 8.0);
        painter.with_clip_rect(place).image(texture.id(), shown, uv, Color32::WHITE);
        painter.rect_filled(place, round, wash);
        painter.rect_stroke(place, round, Stroke::new(2.0, ink), egui::StrokeKind::Inside);
    }
    for circle in circles {
        let center = at(circle[0], circle[1]);
        let radius = circle[2] / view[2] * shown.width();
        if radius < 2.0 {
            continue;
        }
        bright_circle(&painter, &texture, shown, uv, center, radius);
        painter.circle_filled(center, radius, wash);
        painter.circle_stroke(center, radius, Stroke::new(2.0, ink));
    }
}

/// Puts the picture back, bright, inside a circle. A square clip would light the corners too.
fn bright_circle(painter: &Painter, texture: &egui::TextureHandle, shown: Rect, uv: Rect, center: Pos2, radius: f32) {
    let mut mesh = egui::Mesh::with_texture(texture.id());
    let uv_at = |place: Pos2| {
        pos2(
            uv.min.x + (place.x - shown.left()) / shown.width() * uv.width(),
            uv.min.y + (place.y - shown.top()) / shown.height() * uv.height(),
        )
    };
    let origin = mesh.vertices.len() as u32;
    mesh.vertices.push(egui::epaint::Vertex { pos: center, uv: uv_at(center), color: Color32::WHITE });
    let steps = 28;
    for step in 0..=steps {
        let angle = step as f32 / steps as f32 * std::f32::consts::TAU;
        let place = center + vec2(angle.cos(), angle.sin()) * radius;
        mesh.vertices.push(egui::epaint::Vertex { pos: place, uv: uv_at(place), color: Color32::WHITE });
    }
    for step in 0..steps {
        mesh.add_triangle(origin, origin + 1 + step, origin + 2 + step);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// A rect of this width/height, centered in `bounds` and no larger than it.
fn fit_inside(bounds: Rect, shape: f32) -> Rect {
    let shape = if shape.is_finite() && shape > 0.0 { shape } else { 1.0 };
    let (width, height) = if bounds.height() > 1.0 && bounds.width() / bounds.height() > shape {
        (bounds.height() * shape, bounds.height())
    } else {
        (bounds.width(), bounds.width() / shape)
    };
    Rect::from_center_size(bounds.center(), vec2(width.max(1.0), height.max(1.0)))
}

/// How far the picture reaches below the top of the tile.
/// The 8 is the padding above it. `view` is a fraction of a 1000 by 620 window, and the height follows those pixels.
fn shot_high(width: f32, view: [f32; 4]) -> f32 {
    let picture = ((width - GAP) / 2.0 - 16.0).max(1.0);
    let shape = (view[2] * 1000.0) / (view[3] * 620.0).max(0.001);
    8.0 + picture / shape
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

/// A few real examples, so a pack can be judged before it is downloaded.
fn examples(ui: &Ui, painter: &Painter, area: Rect, id: &str) {
    match id {
        "wallpapers" => pictures(
            ui,
            area,
            &[
                include_bytes!("../assets/scenes/koi.webp"),
                include_bytes!("../assets/scenes/aurora.webp"),
                include_bytes!("../assets/scenes/lantern.webp"),
                include_bytes!("../assets/scenes/city.webp"),
            ],
        ),
        "sounds" => keys(painter, area),
        "icons" => drawings(ui, painter, area, include_str!("../assets/look/icon-samples.txt"), true),
        "pets" => drawings(ui, painter, area, include_str!("../assets/look/pet-samples.txt"), false),
        _ => {}
    }
}

/// `wide` over `high` samples across `area`, centered as one row.
fn samples(area: Rect, count: usize, shape: f32, mut draw: impl FnMut(usize, Rect)) {
    let gap = 8.0;
    let count_f = count.max(1) as f32;
    let each = ((area.width() - gap * (count_f - 1.0)) / count_f).max(1.0);
    let high = (each / shape).min(area.height()).max(1.0);
    let wide = (high * shape).min(each);
    let y = area.top() + (area.height() - high) / 2.0;
    let row = count_f * wide + gap * (count_f - 1.0);
    let x = area.left() + (area.width() - row).max(0.0) / 2.0;
    for number in 0..count {
        let rect = Rect::from_min_size(pos2(x + number as f32 * (wide + gap), y), vec2(wide, high));
        draw(number, rect);
    }
}

fn pictures(ui: &Ui, area: Rect, files: &[&'static [u8]]) {
    samples(area, files.len(), 1.6, |number, rect| {
        let texture = shot(ui.ctx(), files[number]);
        let size = texture.resolution();
        let shown = fit_inside(rect, size[0] as f32 / (size[1] as f32).max(1.0));
        let round = CornerRadius::same(theme::bend(shown, 8.0) as u8);
        egui::Image::new((texture.id(), shown.size())).corner_radius(round).paint_at(ui, shown);
    });
}

fn keys(painter: &Painter, area: Rect) {
    let names = [("Cream", "Linear"), ("MX Blue", "Clicky"), ("Panda", "Tactile"), ("Topre", "Tactile")];
    samples(area, names.len(), 1.45, |number, rect| {
        theme::fill(painter, rect, 8.0, theme::canvas());
        let (name, feel) = names[number];
        let look = sm(theme::text()).weight(580.0);
        let words = look.lay(painter, name, rect.width() - 8.0);
        let name_high = words.size().y;
        let at = pos2(rect.center().x - words.size().x / 2.0, rect.center().y - name_high - 1.0);
        painter.galley(at, words, theme::text());
        let small = xs(theme::muted()).lay(painter, feel, rect.width() - 8.0);
        painter.galley(pos2(rect.center().x - small.size().x / 2.0, at.y + name_high + 2.0), small, theme::muted());
    });
}

/// Icons are whole SVG documents. Pets are the inside of the animal drawing.
fn drawings(ui: &Ui, painter: &Painter, area: Rect, text: &'static str, document: bool) {
    let lines: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
    samples(area, lines.len(), 1.0, |number, rect| {
        theme::fill(painter, rect, 8.0, theme::canvas());
        let body = lines[number];
        let inset = rect.shrink(6.0);
        let dots = ui.pixels_per_point();
        let pixels = (inset.width().min(inset.height()) * dots).round().max(1.0) as u32;
        let id = egui::Id::unique(("pack example", document, body.as_ptr() as usize, pixels));
        let known: Option<Option<egui::TextureHandle>> = ui.ctx().data(|data| data.get_temp(id));
        let texture = known.unwrap_or_else(|| {
            let image = if document {
                crate::file_icons::render_document(body, pixels)
            } else {
                crate::file_icons::render_svg("-6 -14 112 112", body, pixels)
            };
            let made = image.map(|image| ui.ctx().load_texture("pack example", image, egui::TextureOptions::LINEAR));
            ui.ctx().data_mut(|data| data.insert_temp(id, made.clone()));
            made
        });
        if let Some(texture) = texture {
            let side = pixels as f32 / dots;
            let shown = Rect::from_center_size(inset.center(), vec2(side, side));
            painter.image(texture.id(), shown, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
    });
}

/// The card of one pack. The bools are Download and Uninstall.
fn addon(ui: &Ui, painter: &Painter, left: f32, y: f32, width: f32, pack: &Pack) -> (f32, bool, bool) {
    let status = packs::status(pack.id);
    let working = status.as_ref().is_some_and(|status| status.error.is_none());
    let problem = status.as_ref().and_then(|status| status.error.clone());
    let row = 64.0;
    let preview = y + 68.0 + if problem.is_some() { 20.0 } else { 0.0 };
    let height = preview - y + row + 14.0 + if working { 36.0 } else { 0.0 };
    let card = Rect::from_min_size(pos2(left, y), vec2(width, height));
    theme::fill(painter, card, 12.0, theme::popup_card());
    sm(theme::text()).weight(580.0).label(ui, pos2(left + 16.0, y + 14.0), pack.name);
    xs(theme::muted()).within(painter, pos2(left + 16.0, y + 38.0), pack.about, width - 168.0);
    if let Some(problem) = &problem {
        xs(theme::muted()).within(painter, pos2(left + 16.0, y + 64.0), problem, width - 32.0);
    }
    examples(ui, painter, Rect::from_min_size(pos2(left + 16.0, preview), vec2(width - 32.0, row)), pack.id);
    let mut get = false;
    let mut remove = false;
    if working {
        let status = status.unwrap();
        let words = format!("Downloading {} of {}", status.got, status.size.max(1));
        xs(theme::muted()).label(ui, pos2(left + 16.0, preview + row + 8.0), &words);
        let share = status.got as f32 / status.size.max(1) as f32;
        meter(painter, Rect::from_min_size(pos2(left + 16.0, preview + row + 26.0), vec2(width - 32.0, 6.0)), share);
    } else {
        let words = if packs::installed(pack.id) { "Uninstall" } else { "Download" };
        let galley = sm(theme::text()).weight(580.0).lay(painter, words, 120.0);
        let rect = Rect::from_min_size(
            pos2(card.right() - galley.size().x - 28.0, y + 20.0),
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
                let (back, _) = action(ui, end - 10.0, y - 4.0, icons::REFRESH_CW, "Reset", "The original look");
                if back.clicked() {
                    next = Choice::yours();
                }
            }
            let system_dark = ui.ctx().system_theme() != Some(egui::Theme::Light);
            y = head(ui, left, y, "Frame");
            let (bottom, picked) = pair_of(
                ui,
                &painter,
                left,
                y,
                width,
                next.old_chrome,
                "Classic",
                "Standard",
                shot_high(width, WHOLE),
                |ui, painter, rect, old| {
                    // Measured on the 1000 by 620 shots. Classic keeps the send button a circle,
                    // and the meters sit under the chat. Standard's meters sit at the foot of the list.
                    if old {
                        photo(
                            ui,
                            painter,
                            rect,
                            include_bytes!("../assets/look/chrome-classic.png"),
                            WHOLE,
                            &[[0.07, 0.08, 0.33, 0.84], [0.42, 0.01, 0.55, 0.07], [0.41, 0.925, 0.59, 0.07]],
                            &[[0.924, 0.837, 0.020]],
                        );
                    } else {
                        photo(
                            ui,
                            painter,
                            rect,
                            include_bytes!("../assets/look/window.png"),
                            WHOLE,
                            &[
                                [0.07, 0.08, 0.335, 0.76],
                                [0.42, 0.015, 0.55, 0.09],
                                [0.07, 0.88, 0.33, 0.10],
                                [0.898, 0.888, 0.058, 0.078],
                            ],
                            &[],
                        );
                    }
                },
            );
            if let Some(old) = picked {
                next.old_chrome = old;
            }
            y = bottom + 8.0;
            xs(theme::muted()).label(
                ui,
                pos2(left, y),
                "The heading, the thread list, the send button, and the bar under the chat.",
            );
            y += 22.0 + 24.0;

            y = head(ui, left, y, "Layout");
            let high = shot_high(width, WHOLE);
            let place = row(left, y, width, 2, high + NAME);
            for (number, (kind, words)) in
                [(Layout::Messages, "Messages"), (Layout::Studio, "Studio")].into_iter().enumerate()
            {
                let rect = place(number);
                let on = next.layout == kind;
                if tile(ui, rect, words, on).clicked() {
                    next.layout = kind;
                }
                let sample = Rect::from_min_max(rect.min + vec2(8.0, 8.0), pos2(rect.right() - 8.0, rect.top() + high));
                if kind == Layout::Messages {
                    photo(
                        ui,
                        &painter,
                        sample,
                        include_bytes!("../assets/look/window.png"),
                        WHOLE,
                        &[[0.00, 0.00, 0.400, 1.00]],
                        &[],
                    );
                } else {
                    photo(
                        ui,
                        &painter,
                        sample,
                        include_bytes!("../assets/look/studio.png"),
                        WHOLE,
                        &[[0.00, 0.00, 1.00, 0.074], [0.00, 0.076, 0.250, 0.924]],
                        &[],
                    );
                }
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
            let place = row(left, y, width, count, high + NAME);
            for (number, theme) in THEMES.iter().enumerate() {
                let rect = place(number);
                let on = next.theme == theme.id;
                if tile(ui, rect, theme.name, on).clicked() {
                    next.theme = theme.id.into();
                }
                let shown = Choice { theme: theme.id.into(), ..next.clone() };
                window(&painter, rect.with_max_y(rect.top() + high), &shown.palette(dark), bend_of(&shown));
                name(&painter, rect, theme.name, on);
            }
            y = place(THEMES.len() - 1).bottom() + 32.0;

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
            let glass_marks = [[0.42, 0.10, 0.56, 0.88]];
            let (bottom, picked) = pair_of(
                ui,
                &painter,
                left,
                y,
                width,
                next.glass,
                "Glass",
                "Solid",
                shot_high(width, WHOLE),
                |ui, painter, rect, glass| {
                    let png: &[u8] = if glass {
                        include_bytes!("../assets/look/glass.png")
                    } else {
                        include_bytes!("../assets/look/solid.png")
                    };
                    photo(ui, painter, rect, png, WHOLE, &glass_marks, &[]);
                },
            );
            if let Some(glass) = picked {
                next.glass = glass;
            }
            y = bottom + 32.0;

            y = head(ui, left, y, "Project tabs");
            let tabs = [[0.00, 0.00, 1.00, 0.078]];
            let (bottom, picked) = pair_of(
                ui,
                &painter,
                left,
                y,
                width,
                next.project_bars,
                "Color",
                "Gray",
                shot_high(width, [0.0, 0.0, 1.0, 200.0 / 620.0]),
                |ui, painter, rect, color| {
                    let png: &[u8] = if color {
                        include_bytes!("../assets/look/color.png")
                    } else {
                        include_bytes!("../assets/look/gray.png")
                    };
                    photo(ui, painter, rect, png, [0.0, 0.0, 1.0, 200.0 / 620.0], &tabs, &[]);
                },
            );
            if let Some(color) = picked {
                next.project_bars = color;
            }
            y = bottom + 32.0;

            y = head(ui, left, y, "Message box");
            let chip = [0.62, 0.78, 0.36, 0.22];
            let (bottom, picked) = pair_of(
                ui,
                &painter,
                left,
                y,
                width,
                next.effort_bars,
                "Bars",
                "Word",
                shot_high(width, chip),
                |ui, painter, rect, bars| {
                    let png: &[u8] = if bars {
                        include_bytes!("../assets/look/window.png")
                    } else {
                        include_bytes!("../assets/look/word.png")
                    };
                    // The four bars and the word "High" sit in different places. The name stays dim.
                    let mark: [[f32; 4]; 1] =
                        if bars { [[0.801, 0.903, 0.032, 0.039]] } else { [[0.793, 0.906, 0.040, 0.039]] };
                    photo(ui, painter, rect, png, chip, &mark, &[]);
                },
            );
            if let Some(bars) = picked {
                next.effort_bars = bars;
            }
            y = bottom + GAP;
            let chip = [0.62, 0.78, 0.36, 0.22];
            let (bottom, picked) = pair_of(
                ui,
                &painter,
                left,
                y,
                width,
                next.context_ring,
                "Ring",
                "Plain",
                shot_high(width, chip),
                |ui, painter, rect, ring| {
                    let png: &[u8] = if ring {
                        include_bytes!("../assets/look/window.png")
                    } else {
                        include_bytes!("../assets/look/plain.png")
                    };
                    // Plain has no ring, and the bars slide into where it was. The circle sits in that gap.
                    let circle: [[f32; 3]; 1] = if ring { [[0.853, 0.923, 0.016]] } else { [[0.868, 0.923, 0.011]] };
                    photo(ui, painter, rect, png, chip, &[], &circle);
                },
            );
            if let Some(ring) = picked {
                next.context_ring = ring;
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
            let colors = next.palette(next.is_dark(system_dark));
            let chimes = [
                ("An agent is done", crate::sounds::Sound::Done, next.sound_done),
                ("An agent needs you", crate::sounds::Sound::Asks, next.sound_asks),
            ];
            let mut heard = None;
            for (number, (words, sound, on)) in chimes.into_iter().enumerate() {
                sm(theme::text()).weight(580.0).label(ui, pos2(left, y), words);
                y += 24.0;
                let (bottom, picked) =
                    pair_of(ui, &painter, left, y, width, on, "On", "Off", 72.0, |_, painter, rect, on| {
                        sound_preview(painter, rect, on, &colors);
                    });
                if let Some(on) = picked {
                    if number == 0 {
                        next.sound_done = on;
                    } else {
                        next.sound_asks = on;
                    }
                    if on {
                        heard = Some(sound);
                    }
                }
                y = bottom + GAP;
            }
            if let Some(sound) = heard {
                crate::sounds::play(sound);
            }
            y += 32.0 - GAP;

            y = head(ui, left, y, "Stack");
            let (bottom, picked) =
                pair_of(ui, &painter, left, y, width, next.mascot, "On", "Off", 72.0, |_, _, rect, on| {
                    let face = if on { Scene::Hello } else { Scene::Sleep };
                    mascot::paint(ui, rect.center(), rect.height().min(62.0), face);
                });
            if let Some(on) = picked {
                next.mascot = on;
            }
            let end = pos2(area.right() - 16.0, bottom + 28.0);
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

    #[test]
    fn a_picture_keeps_its_shape() {
        let width = 760.0;
        for view in [WHOLE, [0.0, 0.0, 1.0, 200.0 / 620.0], [0.62, 0.78, 0.36, 0.22]] {
            let high = shot_high(width, view);
            let shown_w = (width - GAP) / 2.0 - 16.0;
            let shown = shown_w / (high - 8.0);
            let real = (view[2] * 1000.0) / (view[3] * 620.0);
            assert!((shown - real).abs() < 0.001, "{shown} vs {real}");
        }
        let bounds = Rect::from_min_size(pos2(0.0, 0.0), vec2(268.0, 80.0));
        let fitted = fit_inside(bounds, 5.0);
        assert!((fitted.width() / fitted.height() - 5.0).abs() < 0.001);
        assert!(fitted.width() <= bounds.width() + 0.1 && fitted.height() <= bounds.height() + 0.1);
    }

    #[test]
    fn a_pack_preview_has_four_examples() {
        assert!(image::load_from_memory(include_bytes!("../assets/scenes/koi.webp")).is_ok());
        let icons = include_str!("../assets/look/icon-samples.txt").lines().filter(|line| !line.is_empty());
        let pets = include_str!("../assets/look/pet-samples.txt").lines().filter(|line| !line.is_empty());
        assert_eq!((icons.count(), pets.count()), (4, 4));
    }
}
