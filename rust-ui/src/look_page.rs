//! The page "Look" of the settings. What is chosen there is worn at once, by all windows.

use crate::app::App;
use crate::key;
use crate::look::{self, ACCENTS, Choice, Corners, Keys, Mode, Palette, THEMES};
use crate::mascot::{self, Scene};
use crate::motion;
use crate::pages::{Sheet, switch};
use crate::theme::{self, Icon, icons, sm, tint, xs};
use eframe::egui::{self, Color32, CornerRadius, Painter, Rect, Response, Sense, Stroke, Ui, pos2, vec2};

const GAP: f32 = 12.0;
/// The height of the name below the picture of a theme.
const NAME: f32 = 34.0;

/// A small window in the colors of a theme.
fn window(painter: &Painter, rect: Rect, colors: &Palette, bend: f32) {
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
    let wall = theme::mix(colors.primary, 0.6, Color32::BLACK);
    one(cap.translate(vec2(0.0, 2.5)), 4.0, wall);
    one(cap, 4.0, colors.primary);
}

/// Something that can be chosen: its ground, its ring, and that it can be pressed.
fn tile(ui: &Ui, rect: Rect, name: &str, on: bool) -> Response {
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
fn name(painter: &Painter, rect: Rect, words: &str, on: bool) {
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
    (response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint), rect.left())
}

impl App {
    pub fn open_look_page(&mut self) {
        self.open_sheet(Sheet::Settings);
        self.pages.look_shown = true;
    }

    fn wear(&mut self, choice: Choice) {
        if choice != self.stored.look {
            self.stored.look = choice.clone();
            slop_factory_server::provide_look(look::for_phone(&choice));
            look::choose(choice);
            self.ctx.request_repaint();
        }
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
            let mut y = corner.y + 24.0;

            let (shuffle, end) =
                action(ui, left + width, y - 4.0, icons::SHUFFLE, "Surprise me", "Another theme and color");
            if shuffle.clicked() {
                next = next.shuffled(self.now.unsigned_abs());
            }
            if next != Choice::default() && !small {
                let (back, _) =
                    action(ui, end - 10.0, y - 4.0, icons::REFRESH_CW, "Reset", "Back to how it was at first");
                if back.clicked() {
                    next = Choice::default();
                }
            }
            y = head(ui, left, y, "Theme");
            let dark = next.is_dark(ui.ctx().system_theme() != Some(egui::Theme::Light));
            let count = if small { 2 } else { 3 };
            let high = 100.0;
            let place = row(left, y, width, count, high + NAME);
            let bend = match next.corners {
                Corners::Sharp => 0.3,
                Corners::Round => 1.0,
                Corners::Soft => 1.35,
            };
            for (number, theme) in THEMES.iter().enumerate() {
                let rect = place(number);
                let on = next.theme == theme.id;
                if tile(ui, rect, theme.name, on).clicked() {
                    next.theme = theme.id.into();
                }
                let shown = Choice { theme: theme.id.into(), accent: None, ..next.clone() }.palette(dark);
                window(&painter, rect.with_max_y(rect.top() + high), &shown, bend);
                name(&painter, rect, theme.name, on);
            }
            y = place(THEMES.len() - 1).bottom() + 32.0;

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
                    response.clone().on_hover_text("As the computer has it");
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

            y = head(ui, left, y, "Color");
            let own = Choice { accent: None, ..next.clone() }.palette(dark).primary;
            let step = (width / (ACCENTS.len() + 1) as f32).min(48.0);
            let colors = [(None, "From the theme", own)].into_iter();
            let named = ACCENTS
                .iter()
                .map(|(name, on_dark, on_light)| (Some(*name), *name, if dark { *on_dark } else { *on_light }));
            for (number, (accent, words, color)) in colors.chain(named).enumerate() {
                let middle = pos2(left + 17.0 + number as f32 * step, y + 17.0);
                let hit = Rect::from_center_size(middle, vec2(34.0, 34.0));
                let response = ui.interact(hit, ui.scope_id().with(("color", words)), Sense::click());
                let on = next.accent.as_deref() == accent;
                let near = motion::lit(ui, &response, response.hovered());
                if accent.is_none() {
                    // One half of each of the two colors that the theme has.
                    let theme = next.theme();
                    painter.circle_filled(
                        middle,
                        12.0 + near,
                        if dark { theme.dark.second } else { theme.light.second },
                    );
                    let half = painter.with_clip_rect(hit.with_max_x(middle.x).intersect(painter.clip_rect()));
                    half.circle_filled(middle, 12.0 + near, color);
                } else {
                    painter.circle_filled(middle, 12.0 + near, color);
                }
                if on {
                    painter.circle_stroke(middle, 16.0, Stroke::new(2.0, theme::text()));
                }
                crate::keyboard::named(ui, &response, words);
                crate::keyboard::ring(&painter, &response, 17.0);
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(words).clicked() {
                    next.accent = accent.map(str::to_owned);
                }
            }
            y += 34.0 + 32.0;

            y = head(ui, left, y, "Buttons");
            let place = row(left, y, width, 3, 92.0);
            for (number, (keys, words)) in
                [(Keys::Caps, "Keycaps"), (Keys::Low, "Low keys"), (Keys::Flat, "Flat")].into_iter().enumerate()
            {
                let rect = place(number);
                let on = next.keys == keys;
                if tile(ui, rect, words, on).clicked() {
                    next.keys = keys;
                }
                let cap = Rect::from_center_size(pos2(rect.center().x, rect.top() + 36.0), vec2(64.0, 30.0));
                key::sample(&painter, cap, 8.0, theme::primary(), keys);
                icons::ARROW_UP.draw(&painter, cap.center(), 17.0, theme::on_primary());
                name(&painter, rect, words, on);
            }
            y += 92.0 + 32.0;

            y = head(ui, left, y, "Corners");
            let place = row(left, y, width, 3, 92.0);
            for (number, (corners, words, round)) in
                [(Corners::Sharp, "Sharp", 3), (Corners::Round, "Round", 12), (Corners::Soft, "Soft", 24)]
                    .into_iter()
                    .enumerate()
            {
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
            y += 92.0 + 32.0;

            y = head(ui, left, y, "Extras");
            let card = Rect::from_min_size(pos2(left, y), vec2(width, 132.0));
            theme::fill(&painter, card, 12.0, theme::popup_card());
            theme::rule(&painter, card.left() + 16.0, card.right() - 16.0, card.top() + 76.0, theme::border());
            let words = |y: f32, x: f32, words: &str, about: &str| {
                sm(theme::text()).weight(580.0).label(ui, pos2(x, y), words);
                xs(theme::muted()).label(ui, pos2(x, y + 20.0), about);
            };
            if next.mascot {
                mascot::paint(ui, card.min + vec2(46.0, 40.0), 62.0, Scene::Hello);
            } else {
                mascot::paint(ui, card.min + vec2(46.0, 40.0), 62.0, Scene::Sleep);
            }
            words(card.top() + 19.0, card.left() + 88.0, "Sloppy", "Keeps you company on empty pages.");
            if switch(ui, pos2(card.right() - 46.0, card.top() + 29.0), "Sloppy", next.mascot).clicked() {
                next.mascot ^= true;
            }
            words(
                card.top() + 86.0,
                card.left() + 17.0,
                "Project color",
                "The frame takes the color of the open project.",
            );
            if switch(ui, pos2(card.right() - 46.0, card.top() + 95.0), "Project color", next.project_bars).clicked() {
                next.project_bars ^= true;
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
        app.wear(Choice { theme: "grape".into(), ..Choice::default() });
        assert_eq!(app.stored.look.theme, "grape");
        assert_eq!(look::chosen().unwrap().theme, "grape");
        let ctx = app.ctx.clone();
        app.turn_light(&ctx);
        assert_eq!((app.stored.look.mode, app.stored.look.theme.as_str()), (Mode::Light, "grape"));
        app.turn_light(&ctx);
        assert_eq!(app.stored.look.mode, Mode::Dark);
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
