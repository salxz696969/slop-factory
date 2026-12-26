//! The strip with the project tabs is the title bar of the window too, as in Chrome: it holds the buttons to minimize, maximize
//! and close, and moves the window where nothing else is. Windows presses the buttons itself (`webview/src/frame.rs`); here
//! they are drawn, and Windows is told where they are.

use crate::app::{App, BAR};
use crate::covers;
use crate::theme::{self, MUTED, TEXT, rgb};
use crate::webview::{self, Button, Mouse, TitleBar};
use crate::zoom;
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, ViewportCommand, pos2, vec2};

const ALL: [Button; 3] = [Button::Minimize, Button::Maximize, Button::Close];
/// How wide a button is, and in a small window, where the tabs need the room.
const WIDE: f32 = 46.0;
const NARROW: f32 = 36.0;
/// Below this a window is small.
const SMALL: f32 = 700.0;
/// So much stays free beside the tabs, to take hold of the window.
const HOLD: f32 = 40.0;
/// The red of Windows for the button to close, and while it is held.
const CLOSE: Color32 = rgb(0xc42b1c);
const CLOSE_HELD: Color32 = rgb(0xb3271a);

fn button_width(area: Rect) -> f32 {
    if area.width() < SMALL { NARROW } else { WIDE }
}

/// The places of the buttons in the bar. They reach to the edges, so that the mouse cannot miss them in the corner.
fn places(area: Rect) -> [(Button, Rect); 3] {
    let width = button_width(area);
    let left = area.right() - width * 3.0;
    let place = |number: usize| {
        let from = pos2(left + number as f32 * width, area.top());
        Rect::from_min_size(from, vec2(width, area.height() - 1.0))
    };
    std::array::from_fn(|number| (ALL[number], place(number)))
}

/// The signs that Windows 11 draws, 10 points large. All lines fill whole pixels, or they look gray beside each other.
fn sign(painter: &Painter, middle: Pos2, button: Button, is_large: bool, color: Color32) {
    let scale = painter.pixels_per_point();
    let whole = |points: f32| (points * scale).round() / scale;
    let thick = scale.floor().max(1.0) / scale;
    let line = Stroke::new(thick, color);
    let side = whole(10.0);
    let from = pos2(whole(middle.x - side / 2.0), whole(middle.y - side / 2.0));
    let at = |x: f32, y: f32| from + vec2(x, y);
    // The middle of the first and of the last line of pixels.
    let (first, last) = (thick / 2.0, side - thick / 2.0);
    match button {
        Button::Minimize => {
            let top = whole((side - thick) / 2.0);
            painter.rect_filled(Rect::from_min_max(at(0.0, top), at(side, top + thick)), 0.0, color);
        }
        Button::Maximize if is_large => {
            let step = whole(2.0);
            painter.rect_stroke(
                Rect::from_min_max(at(0.0, step), at(side - step, side)),
                1.0,
                line,
                StrokeKind::Inside,
            );
            let end = side - step - first;
            let behind = vec![
                at(step + first, step),
                at(step + first, first),
                at(last, first),
                at(last, end),
                at(side - step, end),
            ];
            painter.add(Shape::line(behind, line));
        }
        Button::Maximize => {
            painter.rect_stroke(Rect::from_min_size(from, vec2(side, side)), 1.5, line, StrokeKind::Inside);
        }
        Button::Close => {
            painter.line_segment([at(first, first), at(last, last)], line);
            painter.line_segment([at(last, first), at(first, last)], line);
        }
    }
}

impl App {
    fn title_mouse(&self) -> Option<Mouse> {
        webview::title_bar(self.browser.window()?)
    }

    /// Draws the buttons of the window at the right end of the bar. Gives where they begin, and how much stays free beside
    /// the tabs. Without a title bar of our own there are none.
    pub fn window_buttons(&self, ui: &Ui, area: Rect) -> (f32, f32) {
        let Some(mouse) = self.title_mouse() else { return (area.right(), 0.0) };
        let is_large = ui.input(|input| input.viewport().maximized.unwrap_or(false));
        // A web page has the keyboard of the same window.
        let page_is_in_front = || self.browser.active && self.browser.window().is_some_and(webview::is_in_front);
        let in_front = ui.input(|input| input.focused) || page_is_in_front();
        let places = places(area);
        for (button, place) in places {
            let (over, held) = (mouse.over == Some(button), mouse.down == Some(button));
            let fill = match (over, button) {
                (false, _) => None,
                (true, Button::Close) => Some(if held { CLOSE_HELD } else { CLOSE }),
                (true, _) => Some(if held { theme::HOVER.gamma_multiply(0.6) } else { theme::HOVER }),
            };
            if let Some(fill) = fill {
                theme::fill(ui.painter(), place, 0.0, fill);
            }
            sign(ui.painter(), place.center(), button, is_large, if over || in_front { TEXT } else { MUTED });
        }
        (places[0].1.left(), if area.width() < SMALL { 0.0 } else { HOLD })
    }

    /// The bar while there are no tabs yet: when the program starts and when it asks for a server.
    pub fn empty_title_bar(&mut self, ui: &Ui, whole: Rect) {
        let area = whole.with_max_y(whole.top() + BAR);
        self.bar_taken.clear();
        self.window_buttons(ui, area);
        self.tell_title_bar(ui, area);
    }

    /// Tells Windows where the buttons are and what moves the window, at the end of a picture, when all that lies over the bar
    /// is drawn.
    pub fn tell_title_bar(&self, ui: &Ui, area: Rect) {
        let Some(window) = self.browser.window().filter(|window| webview::title_bar(*window).is_some()) else { return };
        let over = covers::find(ui.ctx(), area).holes;
        // A click beside an open menu closes it, also in the bar.
        let menu = egui::Popup::is_any_open(ui.ctx()).then_some(area);
        let taken = self.bar_taken.iter().copied().chain(menu).chain(over.iter().map(|(place, _)| *place));
        // Under a closer look the bar is larger, and a part of it or all is beside the window.
        let sight = crate::lens::sight(ui.ctx());
        let in_pixels = |place: Rect| covers::in_pixels(place.translate(-sight.corner), sight.dots);
        // Nobody can want a button that is not seen.
        let seen = |place: Rect| !over.iter().any(|(cover, _)| cover.contains(place.center()));
        let buttons = places(area).into_iter().filter(|(_, place)| seen(*place));
        let bar = TitleBar {
            area: in_pixels(area),
            taken: taken.map(in_pixels).collect(),
            buttons: buttons.map(|(button, place)| (button, in_pixels(place))).collect(),
        };
        webview::set_title_bar(window, bar);
        let least = zoom::SMALLEST * sight.usual();
        webview::set_smallest(window, least.x.round() as i32, least.y.round() as i32);
    }

    /// Every window but the first one is known only while it is drawn, and hidden until it was drawn with its buttons.
    pub fn keep_title_bar(&mut self, ui: &Ui) {
        if !webview::takes_title_bar() || self.bar_pictures > 1 {
            return;
        }
        self.browser.find_window(ui);
        self.bar_pictures += 1;
        if self.bar_pictures > 1 {
            ui.ctx().send_viewport_cmd(ViewportCommand::Visible(true));
        } else {
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webview::{Spot, Window, spot};
    use std::sync::atomic::Ordering;

    /// A window of this size with a title bar of its own, drawn twice.
    fn drawn(app: &mut App, window: Window, width: f32, events: Vec<egui::Event>) {
        app.browser.window.store(window.0, Ordering::Relaxed);
        let ctx = app.ctx.clone();
        for events in [events, Vec::new()] {
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 800.0)));
            let input = egui::RawInput { screen_rect, events, ..Default::default() };
            ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        }
    }

    #[test]
    fn the_bar_has_the_buttons_of_the_window_and_moves_it() {
        let (mut app, _wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        let window = Window(4711);
        drawn(&mut app, window, 1200.0, Vec::new());
        assert_eq!(spot(window, 1190, 0), Spot::App, "Windows draws the bar");
        webview::begin_title_bar(window);
        drawn(&mut app, window, 1200.0, Vec::new());
        let buttons = [1062, 1108, 1154, 1199].map(|x| spot(window, x, 0));
        let [minimize, maximize, close] = ALL.map(Spot::Button);
        assert_eq!(buttons, [minimize, maximize, close, close]);
        // The button for the list, the tab "Home", and the last of the buttons that open something.
        assert_eq!([20, 60, 1040].map(|x| spot(window, x, 22)), [Spot::App; 3]);
        // Above the tabs, and between them and the buttons.
        assert_eq!([spot(window, 60, 3), spot(window, 840, 22)], [Spot::Drag; 2]);
        assert_eq!(spot(window, 840, 60), Spot::App, "below the bar");
        // In a small window the buttons are narrower and still there.
        drawn(&mut app, window, 480.0, Vec::new());
        assert_eq!([373, 409, 445].map(|x| spot(window, x, 22)), [minimize, maximize, close]);
    }

    #[test]
    fn the_buttons_are_where_a_closer_look_shows_them() {
        let (mut app, _wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        crate::lens::begin(&app.ctx);
        let window = Window(4713);
        webview::begin_title_bar(window);
        let at = egui::Event::PointerMoved(pos2(1200.0, 0.0));
        let modifiers = egui::Modifiers::COMMAND | egui::Modifiers::CTRL;
        let (unit, phase) = (egui::MouseWheelUnit::Line, egui::TouchPhase::Move);
        let source = egui::MouseWheelSource::Unknown;
        let wheel = egui::Event::MouseWheel { unit, delta: vec2(0.0, 30.0), phase, modifiers, source };
        drawn(&mut app, window, 1200.0, vec![at, wheel]);
        (0..60).for_each(|_| drawn(&mut app, window, 1200.0, Vec::new()));
        // Five times as large, and the corner at the right stays.
        assert_eq!([600, 800, 1100].map(|x| spot(window, x, 100)), ALL.map(Spot::Button));
        assert_eq!(webview::smallest(window), Some((480, 320)), "a closer look does not make the window larger");
    }

    #[test]
    fn an_open_menu_gets_the_clicks_beside_it() {
        let (mut app, _wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        let window = Window(4712);
        webview::begin_title_bar(window);
        drawn(&mut app, window, 1200.0, Vec::new());
        assert_eq!(spot(window, 840, 22), Spot::Drag);
        app.tell_with_a_menu(window);
        assert_eq!((spot(window, 840, 22), spot(window, 1190, 22)), (Spot::App, Spot::Button(Button::Close)));
    }

    impl App {
        /// Tells it without drawing the window, because egui closes a menu that nobody draws.
        fn tell_with_a_menu(&mut self, window: Window) {
            self.browser.window.store(window.0, Ordering::Relaxed);
            let ctx = self.ctx.clone();
            let area = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, BAR));
            let input = egui::RawInput { screen_rect: Some(area), ..Default::default() };
            ctx.run_ui(input, |ui| {
                egui::Popup::open_id(ui.ctx(), egui::Id::unique("a menu"));
                self.tell_title_bar(ui, area);
            })
            .textures_delta
            .clear();
        }
    }
}
