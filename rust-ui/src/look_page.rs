//! The page "Appearance" of the settings. What is chosen there is worn at once, by all windows.
//! Colors and the window stay in the program. Pictures, keyboard sounds, file icons, and pets are packs.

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
/// The old window, and the window after it. Both are empty, so the picture is of the chrome.
const CLASSIC: &[u8] = include_bytes!("../assets/look/classic.png");
const CURRENT: &[u8] = include_bytes!("../assets/look/current.png");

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

/// A photograph fitted into `rect`, cropped from the middle.
fn still(ui: &Ui, rect: Rect, name: &str, bytes: &[u8]) {
    let id = egui::Id::unique(("look still", name));
    let texture = ui.ctx().data(|data| data.get_temp::<egui::TextureHandle>(id)).or_else(|| {
        let image = image::load_from_memory(bytes).ok()?.to_rgba8();
        let color =
            egui::ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image.as_raw());
        let texture = ui.ctx().load_texture(name, color, egui::TextureOptions::LINEAR);
        ui.ctx().data_mut(|data| data.insert_temp(id, texture.clone()));
        Some(texture)
    });
    let Some(texture) = texture else {
        theme::fill(ui.painter(), rect, 8.0, theme::canvas());
        return;
    };
    let size = texture.resolution_vec2();
    let shape = rect.width() / rect.height() / (size.x / size.y.max(1.0));
    let cut = Rect::from_center_size(pos2(0.5, 0.5), vec2(shape.min(1.0), (1.0 / shape).min(1.0)));
    let round = CornerRadius::same(8);
    egui::Image::new((texture.id(), rect.size())).uv(cut).corner_radius(round).paint_at(ui, rect);
}

fn meter(painter: &Painter, rect: Rect, share: f32) {
    theme::fill(painter, rect, 3.0, theme::border());
    let full = rect.with_max_x(rect.left() + rect.width() * share.clamp(0.0, 1.0));
    if full.width() > 1.0 {
        theme::fill(painter, full, 3.0, theme::focus_line());
    }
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
                let (back, _) = action(ui, end - 10.0, y - 4.0, icons::REFRESH_CW, "Reset", "The classic window");
                if back.clicked() {
                    next = Choice::yours();
                }
            }
            y = head(ui, left, y, "Window");
            let high = 132.0;
            let place = row(left, y, width, if small { 1 } else { 2 }, high + NAME);
            for (number, (classic, words, bytes)) in
                [(true, "Classic", CLASSIC), (false, "Current", CURRENT)].into_iter().enumerate()
            {
                let rect = place(number);
                let on = next.old_chrome == classic;
                if tile(ui, rect, words, on).clicked() && !on {
                    if classic {
                        next = Choice::yours();
                    } else {
                        next.old_chrome = false;
                    }
                }
                let shot = Rect::from_min_max(rect.min + vec2(8.0, 8.0), pos2(rect.right() - 8.0, rect.top() + high));
                still(ui, shot, words, bytes);
                name(&painter, rect, words, on);
            }
            y = place(1).bottom() + 8.0;
            xs(theme::muted()).label(
                ui,
                pos2(left, y),
                "Classic puts the old window back. Current keeps the switches below.",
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
            let dark = next.is_dark(ui.ctx().system_theme() != Some(egui::Theme::Light));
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
                let bend = match shown.bend() {
                    Corners::Square => 0.0,
                    Corners::Sharp => 0.3,
                    Corners::Round | Corners::Theme => 1.0,
                    Corners::Soft => 1.35,
                };
                window(&painter, rect.with_max_y(rect.top() + high), &shown.palette(dark), bend);
                name(&painter, rect, theme.name, on);
            }
            y = place(themes.len() - 1).bottom() + 32.0;

            y = head(ui, left, y, "Light or dark");
            let place = row(left, y, width, 3, 52.0);
            for (number, (mode, words, icon)) in [
                (Mode::Dark, "Dark", icons::MOON),
                (Mode::Light, "Light", icons::SUN),
                (Mode::System, "Auto", icons::MONITOR),
            ]
            .into_iter()
            .enumerate()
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
                let color = if on { theme::text() } else { theme::muted() };
                let galley = sm(color).weight(if on { 730.0 } else { 560.0 }).lay(&painter, words, 100.0);
                let start = rect.center().x - (galley.size().x + 26.0) / 2.0;
                icon.draw(
                    &painter,
                    pos2(start + 9.0, rect.center().y),
                    18.0,
                    if on { theme::focus_line() } else { color },
                );
                painter.galley(pos2(start + 26.0, rect.center().y - galley.size().y / 2.0), galley, color);
            }
            y += 52.0 + 32.0;

            y = head(ui, left, y, "Background");
            let strip = Rect::from_min_size(pos2(left, y), vec2(width, 52.0));
            theme::fill(&painter, strip, 12.0, theme::popup_card());
            sm(theme::text()).weight(580.0).label(ui, pos2(left + 16.0, y + 16.0), "Glass");
            if switch(ui, pos2(strip.right() - 46.0, y + 17.0), "Glass", next.glass).clicked() {
                next.glass ^= true;
            }
            y += 52.0 + GAP;
            let strip = Rect::from_min_size(pos2(left, y), vec2(width, 52.0));
            theme::fill(&painter, strip, 12.0, theme::popup_card());
            sm(theme::text()).weight(580.0).label(ui, pos2(left + 16.0, y + 16.0), "Project color");
            if switch(ui, pos2(strip.right() - 46.0, y + 17.0), "Project color", next.project_bars).clicked() {
                next.project_bars ^= true;
            }
            y += 52.0 + 32.0;

            y = head(ui, left, y, "Message box");
            let box_rows = [("Effort bars", next.effort_bars), ("Context ring", next.context_ring)];
            let mut picked = None;
            for (number, (words, on)) in box_rows.into_iter().enumerate() {
                let top = y + number as f32 * (52.0 + GAP);
                let strip = Rect::from_min_size(pos2(left, top), vec2(width, 52.0));
                theme::fill(&painter, strip, 12.0, theme::popup_card());
                sm(theme::text()).weight(580.0).label(ui, pos2(left + 16.0, top + 16.0), words);
                if switch(ui, pos2(strip.right() - 46.0, top + 17.0), words, on).clicked() {
                    picked = Some(number);
                }
            }
            if picked == Some(0) {
                next.effort_bars ^= true;
            }
            if picked == Some(1) {
                next.context_ring ^= true;
            }
            y += 2.0 * 52.0 + GAP + 32.0;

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
            let sounds = [
                ("An agent is done", crate::sounds::Sound::Done, &mut next.sound_done),
                ("An agent needs you", crate::sounds::Sound::Asks, &mut next.sound_asks),
            ];
            for (number, (words, sound, on)) in sounds.into_iter().enumerate() {
                let top = card.top() + number as f32 * 48.0;
                sm(theme::text()).weight(580.0).label(ui, pos2(left + 16.0, top + 14.0), words);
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
