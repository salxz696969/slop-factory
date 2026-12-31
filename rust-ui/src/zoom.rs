//! The whole window larger or smaller, as Chrome does it with a page: Ctrl with plus, minus and 0. It comes on top of the
//! text size of Windows, and all windows of the program share it. The wheel and two fingers are in `lens.rs`.

use crate::app::App;
use crate::browser::ZOOM;
use crate::composer::take_events;
use crate::log::Area;
use crate::theme::{self, xs};
use crate::viewers::View;
use eframe::egui::{self, Context, Event, Id, LayerId, Order, Rect, Sense, Ui, Vec2, ViewportCommand, pos2, vec2};

pub const IN: &str = "zoom.in";
pub const OUT: &str = "zoom.out";
pub const RESET: &str = "zoom.reset";
pub const LAYER: &str = "zoom notice";
/// The smallest and the largest step for a window. A page can be a quarter or five times as large.
const LEAST: f32 = 0.5;
const MOST: f32 = 2.0;
/// The window never has less room than this, in its own points, or the chat would not fit.
pub const SMALLEST: Vec2 = vec2(480.0, 320.0);
/// How long the notice stays, in seconds.
const SHOWN: f64 = 1.8;

/// What all windows share.
#[derive(Clone, Copy)]
struct Now {
    /// The text size of Windows.
    base: f32,
    level: f32,
}

/// The zoom in one window.
#[derive(Default)]
pub struct Zoom {
    /// What the notice says, and until when.
    said: Option<(String, f64)>,
    notice_started: f64,
    /// The zoom for which the system knows how small the window may get.
    told: f32,
}

fn id() -> Id {
    Id::unique("zoom of the window")
}

fn now(ctx: &Context) -> Now {
    ctx.data(|data| data.get_temp(id())).unwrap_or(Now { base: ctx.zoom_factor(), level: 1.0 })
}

/// What the last start left, or 1 when that is none of the steps.
pub fn known(level: Option<f32>) -> f32 {
    let is_step = |level: &f32| ZOOM.iter().any(|step| *step as f32 == *level);
    level.filter(|level| (LEAST..=MOST).contains(level) && is_step(level)).unwrap_or(1.0)
}

pub fn begin(ctx: &Context, base: f32, level: f32) {
    crate::lens::begin(ctx);
    ctx.data_mut(|data| data.insert_temp(id(), Now { base, level }));
    ctx.set_zoom_factor(base * level);
}

/// Windows has another text size now.
pub fn follow_text_size(ctx: &Context, base: f32) {
    begin(ctx, base, now(ctx).level);
}

pub fn level(ctx: &Context) -> f32 {
    now(ctx).level
}

fn next(level: f32, step: i32) -> Option<f32> {
    let mut steps = ZOOM.iter().map(|step| *step as f32).filter(|step| (LEAST..=MOST).contains(step));
    match step {
        0 => Some(1.0),
        1.. => steps.find(|it| *it > level + 0.001),
        _ => steps.rev().find(|it| *it < level - 0.001),
    }
}

/// Moves what is below the mouse by so many pixels. With Ctrl it zooms instead, and this gives how many notches.
fn scroll(ui: &Ui, moved: Vec2) -> f32 {
    if moved == Vec2::ZERO {
        return 0.0;
    }
    let moved = moved / crate::lens::sight(ui.ctx()).dots;
    ui.input_mut(|input| {
        if input.modifiers.command {
            return moved.y / 100.0;
        }
        input.smooth_scroll_delta += if input.modifiers.shift { vec2(moved.x + moved.y, 0.0) } else { moved };
        0.0
    })
}

/// Whether every window still has room for the chat when everything is `growth` times as large.
fn has_room(ctx: &Context, growth: f32) -> bool {
    let sizes: Vec<Vec2> = ctx.input(|input| {
        let others = input.raw.viewports.iter().filter(|(id, _)| **id != input.raw.viewport_id);
        // A minimized window has no size worth asking.
        let others = others.filter(|(_, window)| window.minimized != Some(true)).filter_map(|(_, it)| it.inner_rect);
        others.map(|rect| rect.size()).chain([input.content_rect().size()]).collect()
    });
    sizes.iter().all(|size| size.x / growth >= SMALLEST.x - 1.0 && size.y / growth >= SMALLEST.y - 1.0)
}

impl App {
    /// Takes the keys for the zoom before anything else hears them, and says what two fingers do.
    pub fn keep_zoom(&mut self, ui: &Ui) {
        let ctx = ui.ctx().clone();
        self.stored.zoom = Some(level(&ctx));
        if self.zoom.told != level(&ctx) {
            self.zoom.told = level(&ctx);
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(SMALLEST));
        }
        // Two fingers on the touchpad are only heard once the window of the system is known.
        #[cfg(windows)]
        {
            self.browser.find_window(ui);
            let step = crate::webview::notch() / ctx.zoom_factor();
            ctx.options_mut(|options| options.input_options.line_scroll_speed = step);
        }
        self.zoom_keys(ui);
        self.pinch(ui);
    }

    fn zoom_keys(&mut self, ui: &Ui) {
        let pressed: Vec<_> = ui.input(|input| {
            let keys = input.events.iter().filter_map(|event| match event {
                Event::Key { key, physical_key, pressed: true, modifiers, .. } => {
                    Some((*key, *physical_key, *modifiers))
                }
                _ => None,
            });
            keys.collect()
        });
        // Where keys are typed as words, they do nothing.
        let pressed = if self.writes_shortcut() { Vec::new() } else { pressed };
        for (key, place, modifiers) in pressed {
            let Some((command, label)) = self.command_for(ui, key, place, modifiers) else { continue };
            if ![IN, OUT, RESET].contains(&&*command) {
                continue;
            }
            ui.input_mut(|input| take_events(input, key));
            self.zoom_by(ui.ctx(), step_of(&command), None);
            self.log_command(&command, Some(&label));
        }
    }

    /// Two fingers on the touchpad scroll and zoom. The wheel gets everywhere without this.
    fn pinch(&mut self, ui: &Ui) {
        let fingers = self.browser.window().map(crate::webview::fingers).unwrap_or_default();
        if fingers.busy {
            ui.ctx().request_repaint();
        }
        let moved = vec2(fingers.moved[0] as f32, fingers.moved[1] as f32);
        let pinched = fingers.turned + crate::lens::notches(fingers.grown) + scroll(ui, moved);
        let pdf = self.front_pdf().filter(|path| self.viewers.is_over_pdf(path));
        crate::lens::follow(ui.ctx(), pdf.is_some(), pinched);
        if let Some(path) = pdf.filter(|_| pinched != 0.0) {
            self.viewers.pinch_pdf(&path, pinched);
        }
    }

    /// The PDF that the person works with, which has a zoom of its own.
    fn front_pdf(&self) -> Option<String> {
        match self.viewers.tabs.get(self.viewers.active) {
            Some(View::File(path)) if self.viewers.shown() && self.viewers.has_pdf(path) => Some(path.clone()),
            _ => None,
        }
    }

    pub fn is_in_pdf(&self) -> bool {
        self.area == Area::View && self.front_pdf().is_some()
    }

    /// One step larger or smaller, or back to 100% with 0.
    pub fn zoom_by(&mut self, ctx: &Context, step: i32, pointer: Option<egui::Pos2>) {
        if step == 0 {
            crate::lens::reset(ctx);
        }
        if self.is_in_pdf() && pointer.is_none() {
            if let Some(path) = self.front_pdf() {
                self.viewers.zoom_pdf(&path, step);
            }
            return;
        }
        let Now { base, level } = now(ctx);
        let goal = next(level, step).unwrap_or(level);
        self.zoom.notice_started = ctx.input(|input| input.time);
        let until = self.zoom.notice_started + SHOWN;
        ctx.request_repaint();
        if goal > level && !has_room(ctx, goal / level) {
            self.zoom.said = Some((format!("No room for {}", percent(goal)), until));
            return;
        }
        self.zoom.said = Some((percent(goal), until));
        if goal == level {
            return;
        }
        // What is at the pointer stays there. With the keys that is the middle of the chat, unless the end is seen.
        let chat = pointer.or_else(|| ctx.input(|input| input.pointer.hover_pos()));
        self.timeline.keep_at(chat, level / goal);
        begin(ctx, base, goal);
        let windows: Vec<_> = ctx.input(|input| input.raw.viewports.keys().copied().collect());
        windows.into_iter().for_each(|window| ctx.request_repaint_of(window));
    }

    /// Says for a moment how large everything is, with a way back.
    pub fn zoom_notice(&mut self, ui: &mut Ui, area: Rect, bottom: f32) {
        let time = ui.input(|input| input.time);
        let shown = ui.scope_id().with("shown zoom notice");
        let Some((words, until)) = self.zoom.said.clone() else {
            ui.data_mut(|data| data.remove::<Id>(shown));
            return;
        };
        if time >= until {
            self.zoom.said = None;
            ui.data_mut(|data| data.remove::<Id>(shown));
            return;
        }
        let layer = LayerId::new(Order::Foreground, Id::unique(LAYER));
        let mut ui = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(area));
        ui.set_clip_rect(ui.ctx().content_rect());
        let ui = &mut ui;
        let painter = ui.painter().clone();
        let text = xs(theme::text()).weight(500.0).lay(&painter, &words, 200.0);
        let resets = level(ui.ctx()) != 1.0;
        let reset = xs(theme::text()).weight(500.0).lay(&painter, "Reset", 80.0);
        let wide = text.size().x + 24.0 + if resets { reset.size().x + 24.0 } else { 0.0 };
        let id = Id::unique((LAYER, self.zoom.notice_started.to_bits()));
        let place = crate::app::notice_rect(area, bottom, vec2(wide, 32.0));
        let was_shown = ui.data(|data| data.get_temp::<Id>(shown)) == Some(id);
        let (pressed, pos) = ui.input(|i| (i.pointer.any_pressed(), i.pointer.interact_pos()));
        if was_shown && pressed && pos.is_none_or(|at| !place.contains(at)) {
            self.zoom.said = None;
            ui.data_mut(|data| data.remove::<Id>(shown));
            return;
        }
        ui.data_mut(|data| data.insert_temp(shown, id));
        theme::float(&painter, place, 12.0);
        painter.galley(place.min + vec2(12.0, 8.0), text, theme::muted());
        let over = ui.interact(place, Id::unique("zoom notice"), Sense::click());
        let mut reset_clicked = false;
        if resets {
            let button = Rect::from_min_max(pos2(place.right() - reset.size().x - 22.0, place.top() + 4.0), place.max)
                .with_max_x(place.right() - 4.0)
                .with_max_y(place.bottom() - 4.0);
            let response = ui.interact(button, Id::unique("zoom reset"), Sense::CLICK);
            theme::fill(
                &painter,
                button,
                7.0,
                crate::motion::near(ui, &response, theme::popup_control(), theme::popup_control_hover()),
            );
            painter.galley(button.center() - reset.size() / 2.0, reset, theme::text());
            crate::keyboard::named(ui, &response, "Reset the zoom");
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                reset_clicked = true;
                self.log_command(RESET, None);
                // The button is for the window, also while a PDF is in front.
                let area = std::mem::take(&mut self.area);
                self.zoom_by(ui.ctx(), 0, None);
                self.area = area;
                self.composer.focus = true;
            }
        }
        if !reset_clicked && was_shown && over.clicked() {
            self.zoom.said = None;
            ui.data_mut(|data| data.remove::<Id>(shown));
            ui.ctx().request_repaint();
            return;
        }
        if over.contains_pointer() {
            self.zoom.said = Some((words, time + SHOWN));
        }
        ui.ctx().request_repaint_after_secs((until - time) as f32);
    }
}

pub fn step_of(command: &str) -> i32 {
    match command {
        IN => 1,
        OUT => -1,
        _ => 0,
    }
}

fn percent(level: f32) -> String {
    format!("{:.0}%", level * 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake::{Wire, window};
    use eframe::egui::{Key, Modifiers, RawInput};

    /// A window of so many pixels, drawn three times.
    fn draw(app: &mut App, pixels: Vec2, time: f64, events: Vec<Event>) -> Vec<egui::epaint::ClippedShape> {
        let mut events = Some(events);
        let mut shapes = Vec::new();
        for step in 0..3 {
            let ctx = app.ctx.clone();
            let input = RawInput {
                // The size comes in pixels here, and egui makes points of it as eframe does.
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), pixels / ctx.zoom_factor())),
                time: Some(time + f64::from(step) * 0.016),
                events: events.take().unwrap_or_default(),
                ..RawInput::default()
            };
            let mut output = ctx.run_ui(input, |ui| app.window(ui));
            output.textures_delta.clear();
            shapes = output.shapes;
        }
        shapes
    }

    fn start() -> (App, Wire) {
        let (app, wire) = window();
        crate::theme::install(&app.ctx);
        begin(&app.ctx, 1.0, 1.0);
        (app, wire)
    }

    fn key(key: Key, shift: bool) -> Vec<Event> {
        let modifiers = Modifiers { ctrl: true, command: true, shift, ..Modifiers::NONE };
        vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]
    }

    fn wheel(lines: f32) -> Vec<Event> {
        vec![Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, lines),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::COMMAND | Modifiers::CTRL,
            source: egui::MouseWheelSource::Unknown,
        }]
    }

    fn says(shapes: &[egui::epaint::ClippedShape], words: &str) -> bool {
        shapes.iter().any(|it| matches!(&it.shape, egui::Shape::Text(text) if text.galley.text() == words))
    }

    const LARGE: Vec2 = vec2(1440.0, 900.0);

    #[test]
    fn the_keys_take_the_steps_of_chrome_once_each() {
        let (mut app, _wire) = start();
        draw(&mut app, LARGE, 0.0, vec![]);
        for (press, goal) in [
            (key(Key::Plus, false), 1.1),
            (key(Key::Plus, false), 1.25),
            (key(Key::Plus, true), 1.5),
            (key(Key::Minus, false), 1.25),
            (key(Key::Num0, false), 1.0),
            (key(Key::Minus, false), 0.9),
        ] {
            let shapes = draw(&mut app, LARGE, 1.0, press);
            assert_eq!((level(&app.ctx), app.ctx.zoom_factor()), (goal, goal));
            assert!(says(&shapes, &percent(goal)));
            assert_eq!(says(&shapes, "Reset"), goal != 1.0);
        }
        // The equals sign is no plus.
        draw(&mut app, LARGE, 1.5, key(Key::Equals, false));
        assert_eq!(level(&app.ctx), 0.9);
        (0..12).for_each(|_| drop(draw(&mut app, LARGE, 2.0, key(Key::Minus, false))));
        assert_eq!(level(&app.ctx), LEAST);
        // The next start has it again, also when nothing else was changed.
        assert_eq!(known(app.stored.zoom), LEAST);
        assert_eq!([0.67, 1.1, 2.0].map(|level| known(Some(level))), [0.67, 1.1, 2.0]);
        assert_eq!([Some(1.3), Some(5.0), Some(f32::NAN), None].map(known), [1.0; 4]);
    }

    #[test]
    fn it_works_over_dialogs_and_comes_on_top_of_the_text_size() {
        let (mut app, _wire) = start();
        begin(&app.ctx, 1.2, 1.0);
        app.open_sheet(crate::pages::Sheet::Settings);
        draw(&mut app, LARGE, 0.0, vec![]);
        draw(&mut app, LARGE, 1.0, key(Key::Plus, false));
        assert!((app.ctx.zoom_factor() - 1.32).abs() < 0.001);
        follow_text_size(&app.ctx, 1.0);
        draw(&mut app, LARGE, 2.0, key(Key::Num0, false));
        assert_eq!((app.ctx.zoom_factor(), app.sheet), (1.0, Some(crate::pages::Sheet::Settings)));
    }

    #[test]
    fn the_wheel_comes_closer_and_gives_nothing_another_place() {
        let (mut app, _wire) = start();
        draw(&mut app, LARGE, 0.0, vec![Event::PointerMoved(pos2(700.0, 400.0))]);
        draw(&mut app, LARGE, 1.0, wheel(3.0));
        for step in 0..20 {
            draw(&mut app, LARGE, 1.1 + f64::from(step) * 0.05, vec![]);
        }
        assert!((crate::lens::sight(&app.ctx).grown - 1.25_f32.powi(3)).abs() < 0.01);
        assert_eq!((level(&app.ctx), app.ctx.content_rect().size()), (1.0, LARGE));
        // The key for 100% ends both.
        draw(&mut app, LARGE, 3.0, key(Key::Num0, false));
        for step in 0..20 {
            draw(&mut app, LARGE, 3.1 + f64::from(step) * 0.05, vec![]);
        }
        assert_eq!(crate::lens::sight(&app.ctx).grown, 1.0);
    }

    #[test]
    fn a_size_without_room_for_the_chat_is_refused() {
        let (mut app, _wire) = start();
        let small = vec2(640.0, 480.0);
        draw(&mut app, small, 0.0, vec![]);
        draw(&mut app, small, 1.0, key(Key::Plus, false));
        draw(&mut app, small, 2.0, key(Key::Plus, false));
        let shapes = draw(&mut app, small, 3.0, key(Key::Plus, false));
        assert_eq!(level(&app.ctx), 1.25);
        assert!(says(&shapes, "No room for 150%"));
    }

    #[test]
    fn the_notice_goes_and_its_button_goes_back() {
        let (mut app, _wire) = start();
        draw(&mut app, LARGE, 0.0, vec![]);
        draw(&mut app, LARGE, 1.0, key(Key::Plus, false));
        let shapes = draw(&mut app, LARGE, 1.5, vec![]);
        let reset = shapes.iter().find_map(|it| match &it.shape {
            egui::Shape::Text(text) if text.galley.text() == "Reset" => Some(text.pos + vec2(4.0, 4.0)),
            _ => None,
        });
        let pos = reset.unwrap();
        draw(&mut app, LARGE, 1.6, vec![Event::PointerMoved(pos)]);
        for (time, pressed) in [(1.7, true), (1.8, false)] {
            let modifiers = Modifiers::NONE;
            let press = Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers };
            draw(&mut app, LARGE, time, vec![press]);
        }
        assert_eq!(level(&app.ctx), 1.0);
        draw(&mut app, LARGE, 2.0, vec![Event::PointerGone]);
        draw(&mut app, LARGE, 6.0, vec![]);
        assert!(!says(&draw(&mut app, LARGE, 7.0, vec![]), "100%"));
    }

    #[test]
    fn tapping_outside_dismisses_the_zoom_notice() {
        let (mut app, _wire) = start();
        draw(&mut app, LARGE, 0.0, vec![]);
        draw(&mut app, LARGE, 1.0, key(Key::Plus, false));
        assert!(says(&draw(&mut app, LARGE, 1.5, vec![]), "110%"));
        let pos = pos2(800.0, 200.0);
        let modifiers = Modifiers::NONE;
        let press = Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers };
        draw(&mut app, LARGE, 1.6, vec![Event::PointerMoved(pos), press]);
        assert!(app.zoom.said.is_none());
    }
}
