//! The floating chat: a side chat in a small panel over the window. It stays while the person goes to other threads and
//! projects, can be moved and resized, and is put aside into a button at the right edge, where it goes on.

use crate::app::{App, Topic};
use crate::bar::{icon_control, square};
use crate::log::Area;
use crate::model::Status;
use crate::peek::Keyed;
use crate::theme::{self, icons};
use crate::viewers::View;
use eframe::egui::{self, Context, CursorIcon, Id, Order, Rect, Response, Sense, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};

pub const COMMAND: &str = "floatingChat.toggle";

/// The names of its two layers, of which one shows. `motion.rs` moves them and `covers.rs` finds them.
pub const PANEL: &str = "floating chat";
pub const BUTTON: &str = "floating chat button";

const LEAST: egui::Vec2 = vec2(240.0, 200.0);
/// So far it stays away from the edges of its room.
const EDGE: f32 = 8.0;
const HEAD: f32 = 36.0;
const RADIUS: f32 = 12.0;

/// What of it is written down.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Floating {
    pub thread: Option<String>,
    pub aside: bool,
    pub size: [f32; 2],
    /// From the right and the lower edge of its room, so it stays in its corner when the window changes. At first it is
    /// above the message box.
    pub corner: [f32; 2],
    /// Where the button is at the right edge, from 0 at the top to 1.
    pub button: f32,
    /// It floats only while a view of its thread is open, see `beside.rs`.
    pub lent: Option<Lent>,
    /// How large the person made it in front of a view. Each one has that size there from then on.
    pub view_size: Option<[f32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lent {
    /// The thread it belongs to.
    pub home: String,
    /// Where the person moved it, for as long as it floats.
    pub spot: Option<Spot>,
}

/// A size, and the way to the right and the lower edge of the room.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    pub size: [f32; 2],
    pub corner: [f32; 2],
}

impl Default for Floating {
    fn default() -> Self {
        let (size, corner) = ([440.0, 520.0], [16.0, 148.0]);
        Floating { thread: None, aside: false, size, corner, button: 0.5, lent: None, view_size: None }
    }
}

impl Spot {
    /// Where the panel is in this room. When there is little, it gets smaller and never leaves it.
    pub fn place(&self, room: Rect) -> Rect {
        let room = room.shrink(EDGE);
        let most = room.size().max(vec2(1.0, 1.0));
        let size = vec2(self.size[0], self.size[1]).max(LEAST).min(most);
        let far = room.max - vec2(self.corner[0], self.corner[1]).max(vec2(0.0, 0.0));
        let min = (far - size).max(room.min);
        Rect::from_min_size(min, size)
    }

    fn of(place: Rect, room: Rect) -> Self {
        let room = room.shrink(EDGE);
        Spot { size: place.size().into(), corner: (room.max - place.max).max(vec2(0.0, 0.0)).into() }
    }
}

impl Floating {
    /// Where the person has the panel, or nothing while it is at the first place in front of a view.
    fn spot(&self) -> Option<Spot> {
        match &self.lent {
            Some(lent) => lent.spot,
            None => Some(Spot { size: self.size, corner: self.corner }),
        }
    }

    fn keep(&mut self, spot: Spot, resized: bool) {
        (self.size, self.corner) = (spot.size, spot.corner);
        if let Some(lent) = &mut self.lent {
            lent.spot = Some(spot);
            if resized {
                self.view_size = Some(spot.size);
            }
        }
    }

    /// Another window has none yet, and begins with the same sizes.
    pub fn for_another(&self) -> Self {
        Floating { size: self.size, corner: self.corner, view_size: self.view_size, ..Floating::default() }
    }
}

/// What it needs only while the program runs.
#[derive(Default)]
pub struct Float {
    /// The panel in the last picture.
    pub place: Option<Rect>,
    /// Its message box gets the keyboard as soon as it is there.
    pub wants_keyboard: bool,
    /// The panel or the button as they were when the mouse took hold of them.
    held: Option<Rect>,
    /// When it came to the screen, until it is known that it does no harm.
    shown_at: Option<i64>,
}

impl App {
    /// The thread of the floating chat, also while it is put aside.
    pub fn floats(&self) -> Option<&str> {
        self.stored.floating.thread.as_deref()
    }

    /// The thread of the floating chat while its panel is open on screen.
    pub fn open_float(&self) -> Option<&str> {
        self.floats().filter(|_| !self.stored.floating.aside)
    }

    pub fn is_over_float(&self, at: egui::Pos2) -> bool {
        self.float.place.is_some_and(|place| place.contains(at))
    }

    pub fn has_keyboard_in_float(&self, ctx: &Context) -> bool {
        let side = self.floats().and_then(|id| self.sides.get(id));
        side.is_some_and(|side| ctx.memory(|memory| memory.has_focus(side.message_box())))
    }

    /// The key: starts one, brings it back, goes into it, and from there puts it aside.
    pub fn toggle_float(&mut self, ctx: &Context) {
        if self.floats().is_none() {
            self.new_floating_chat();
        } else if self.stored.floating.aside || !self.has_keyboard_in_float(ctx) {
            self.show_float();
        } else {
            self.put_float_aside(ctx);
        }
    }

    pub fn show_float(&mut self) {
        self.stored.floating.aside = false;
        self.float.wants_keyboard = true;
        // A page that had the keyboard does not take it back from the panel.
        self.to_box.holds = true;
        self.take_keyboard_back();
        self.area = Area::Chat;
        self.ctx.request_repaint();
    }

    /// It goes on in the button: its reply is written and its draft stays.
    pub fn put_float_aside(&mut self, ctx: &Context) {
        if self.has_keyboard_in_float(ctx) {
            self.leave_field();
            self.composer.focus = true;
            self.area = Area::Chat;
        }
        self.stored.floating.aside = true;
        (self.float.wants_keyboard, self.float.place) = (false, None);
        self.ctx.request_repaint();
    }

    /// Lets this side chat float as a popup confined inside its main chat pane.
    pub fn float_side(&mut self, id: &str) {
        self.place_side(id);
        self.show_float();
    }

    pub fn forget_float(&mut self) {
        self.stored.floating.thread = None;
        self.stored.floating.aside = false;
        self.stored.floating.lent = None;
        self.float = Float::default();
    }

    /// It is gone when its thread was deleted, here or on another device, or when it stands beside the chat.
    fn settle_float(&mut self) {
        let Some(id) = self.stored.floating.thread.clone() else { return };
        let front = self.viewers.tabs.get(self.viewers.active).filter(|_| self.viewers.shown());
        if !self.is_there(&id) || front == Some(&View::Side(id)) {
            self.forget_float();
        }
    }

    /// Draws the panel or its button into this part of the window, in which the views have the place `views`.
    pub fn floating_chat(&mut self, ui: &mut Ui, room: Rect, views: Rect) {
        self.draw_float(ui, room, views);
        self.slide_panel(ui.ctx());
    }

    fn draw_float(&mut self, ui: &mut Ui, room: Rect, views: Rect) {
        if !self.shell.loaded || !self.brought {
            return;
        }
        self.settle_float();
        let Some(id) = self.stored.floating.thread.clone() else { return };
        if self.drawn_side.as_ref() == Some(&id) {
            return ui.ctx().request_repaint();
        }
        if self.stored.floating.aside {
            self.float.place = None;
            if let Some(side) = self.sides.get_mut(&id) {
                side.listen();
                side.take_commands();
            }
            return self.float_button(ui, room, &id);
        }
        if room.width() < 80.0 || room.height() < 80.0 {
            self.float.place = None;
            return;
        }
        self.note_float_opened(&id);
        let place = match self.stored.floating.spot() {
            Some(spot) => spot.place(room),
            None => self.first_spot(room, views),
        };
        let bounds = room.shrink(EDGE);
        let place = place.intersect(bounds);
        self.float.place = Some(place);
        let area_id =
            if self.is_pane { Id::unique((PANEL, self.open.as_deref().unwrap_or(""))) } else { Id::unique(PANEL) };
        let area = egui::Area::new(area_id).order(Order::Middle).fixed_pos(place.min);
        area.constrain(false).movable(false).fade_in(false).sense(Sense::click_and_drag()).show(ui.ctx(), |ui| {
            ui.set_clip_rect(room);
            ui.allocate_rect(place, Sense::hover());
            self.float_panel(ui, place, &id);
            if let Some(to) = self.drag_float(ui, place, bounds) {
                let to = to.intersect(bounds);
                let resized = (to.size() - place.size()).length() > 0.01;
                self.stored.floating.keep(Spot::of(to, room), resized);
                ui.ctx().request_repaint();
            }
        });
    }

    /// When it ends the program, it is put aside at the next start, like a thread that stays closed then.
    fn note_float_opened(&mut self, id: &str) {
        if !self.sides.contains_key(id) {
            crate::safe::note_opening(&self.stored.folder, id, false);
            self.float.shown_at = Some(self.now);
        } else if self.float.shown_at.take_if(|at| self.now - *at > crate::app::HARMLESS).is_some() {
            crate::safe::note_opening(&self.stored.folder, id, true);
        }
    }

    fn float_panel(&mut self, ui: &mut Ui, place: Rect, id: &str) {
        let is_new = !self.sides.contains_key(id);
        let mut side = self.take_side(ui, id);
        if is_new {
            // At the start of the program the keyboard is for the main chat.
            side.composer.focus = false;
        }
        if self.shell.threads.contains_key(id) && std::mem::take(&mut self.float.wants_keyboard) {
            side.composer.focus = true;
        }
        side.ground = theme::floating;
        let painter = ui.painter().clone();
        theme::float_in(&painter, place, RADIUS, theme::floating(), theme::floating_line());
        let head = place.with_max_y(place.top() + HEAD);
        let button = |right: f32| square(head.right() - right, head.top() + 6.0, 24.0);
        let title = side.side_title();
        icons::PICTURE_IN_PICTURE_2.at(&painter, head.min + vec2(12.0, 11.0), 14.0, theme::muted());
        let line = pos2(head.left() + 34.0, head.top() + 10.0);
        self.side_name(ui, line, id, &title, head.width() - 34.0 - 72.0);
        theme::rule(&painter, head.left(), head.right(), head.bottom() - 1.0, theme::border());
        let aside = icon_control(ui, button(60.0), "Put the floating chat aside", icons::MINUS, 14.0, theme::muted());
        let aside = aside.keys(self, "Put aside", COMMAND).clicked();
        let done = icon_control(ui, button(32.0), "Close floating chat", icons::X, 14.0, theme::muted());
        let done = done.keys(self, &self.closed_hint(), "rightPanel.close").clicked();
        let top = self.side_origin(&painter, head, &side);
        // The corners of the panel are round, and nothing of the chat reaches into them.
        let inner = Rect::from_min_max(pos2(place.left() + 2.0, top), place.max - vec2(2.0, 8.0));
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(inner).id_salt(("side", id)));
        side.chat_only(&mut inside);
        self.sides.insert(id.to_owned(), side);
        if aside {
            self.log_command(COMMAND, None);
            self.put_float_aside(ui.ctx());
        } else if done {
            self.end_side(id);
        }
    }

    /// Moves the panel by its head and resizes it at its edges and corners. Gives where it is to be.
    fn drag_float(&mut self, ui: &Ui, place: Rect, room: Rect) -> Option<Rect> {
        let end = place.right() - 64.0;
        let head = Rect::from_min_max(place.min + vec2(6.0, 6.0), pos2(end, place.top() + HEAD));
        let mut to = None;
        let response = ui.interact(head, ui.scope_id().with("float head"), Sense::drag());
        if let Some((start, way)) = self.follow_mouse(ui, &response, place) {
            let least = room.min - start.min;
            let most = (room.max - start.size()) - start.min;
            to = Some(start.translate(way.min(most).max(least)));
        }
        response.on_hover_and_drag_cursor(if to.is_some() { CursorIcon::Grabbing } else { CursorIcon::Grab });
        let sides = [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)];
        for (across, down) in sides {
            let part = |side: i32, least: f32, most: f32| match side {
                -1 => (least - 3.0, least + 4.0),
                1 => (most - 4.0, most + 3.0),
                _ => (least + 10.0, most - 10.0),
            };
            let wide = if down != 0 && across != 0 { 6.0 } else { 0.0 };
            let (left, right) = part(across, place.left(), place.right());
            let (top, bottom) = part(down, place.top(), place.bottom());
            let grip = Rect::from_min_max(pos2(left, top), pos2(right, bottom)).expand(wide / 2.0);
            let response = ui.interact(grip, ui.scope_id().with(("float edge", across, down)), Sense::drag());
            if let Some((start, way)) = self.follow_mouse(ui, &response, place) {
                let mut new = start;
                let min_w = LEAST.x.min(room.width());
                let min_h = LEAST.y.min(room.height());
                match across {
                    -1 => new.min.x = (start.left() + way.x).clamp(room.left(), start.right() - min_w),
                    1 => new.max.x = (start.right() + way.x).clamp(start.left() + min_w, room.right()),
                    _ => {}
                }
                match down {
                    -1 => new.min.y = (start.top() + way.y).clamp(room.top(), start.bottom() - min_h),
                    1 => new.max.y = (start.bottom() + way.y).clamp(start.top() + min_h, room.bottom()),
                    _ => {}
                }
                to = Some(new);
            }
            response.on_hover_and_drag_cursor(match (across, down) {
                (_, 0) => CursorIcon::ResizeHorizontal,
                (0, _) => CursorIcon::ResizeVertical,
                (across, down) if across == down => CursorIcon::ResizeNwSe,
                _ => CursorIcon::ResizeNeSw,
            });
        }
        to
    }

    /// Where something was when the mouse took hold of it, and how far the mouse went since.
    fn follow_mouse(&mut self, ui: &Ui, response: &Response, place: Rect) -> Option<(Rect, egui::Vec2)> {
        if response.drag_started() {
            self.float.held = Some(place);
        }
        if !response.dragged() {
            return None;
        }
        let (from, to) = ui.input(|input| (input.pointer.press_origin(), input.pointer.interact_pos()));
        Some((self.float.held?, to? - from?))
    }

    /// The small button at the right edge. It says when the chat works, waits for the person or has something new.
    fn float_button(&mut self, ui: &Ui, room: Rect, id: &str) {
        let size = vec2(34.0, 42.0);
        let way = (room.height() - 2.0 * EDGE - size.y).max(0.0);
        let top = room.top() + EDGE + way * self.stored.floating.button.clamp(0.0, 1.0);
        let place = Rect::from_min_size(pos2(room.right() - size.x, top), size);
        let state = self.shell.threads.get(id).and_then(|thread| match thread.status() {
            Status::Approval | Status::Input | Status::Action => Some((theme::text(), "Needs your input")),
            Status::Working | Status::Preparing | Status::Waiting => Some((theme::info_text(), "Working")),
            Status::Limited => Some((theme::error_text(), "Failed")),
            Status::Failed if thread.is_unread() => Some((theme::error_text(), "Failed")),
            _ if thread.is_unread() => Some((theme::primary(), "New reply")),
            _ => None,
        });
        let button_id =
            if self.is_pane { Id::unique((BUTTON, self.open.as_deref().unwrap_or(""))) } else { Id::unique(BUTTON) };
        let area = egui::Area::new(button_id).order(Order::Middle).fixed_pos(place.min);
        area.constrain(false).movable(false).fade_in(false).show(ui.ctx(), |ui| {
            let since = crate::motion::mark(ui);
            let response = ui.allocate_rect(place, Sense::click_and_drag());
            let near = crate::motion::lit(ui, &response, response.hovered());
            let painter = ui.painter().clone();
            let round = egui::CornerRadius { nw: 12, sw: 12, ..egui::CornerRadius::ZERO };
            painter.rect_filled(place, round, crate::motion::blend(theme::popup(), theme::popup_control_hover(), near));
            painter.rect_stroke(place, round, egui::Stroke::new(1.0, theme::popup_line()), egui::StrokeKind::Inside);
            let color = crate::motion::blend(theme::muted(), theme::text(), near);
            icons::MESSAGES_SQUARE.draw(&painter, place.center(), 18.0, color);
            if let Some((color, _)) = state {
                painter.circle_filled(place.right_top() + vec2(-9.0, 10.0), 3.5, color);
            }
            crate::motion::press(ui, &response, since);
            if let Some((start, way_moved)) = self.follow_mouse(ui, &response, place) {
                let top = start.top() + way_moved.y - room.top() - EDGE;
                self.stored.floating.button = if way > 0.0 { (top / way).clamp(0.0, 1.0) } else { 0.5 };
                ui.ctx().request_repaint();
            }
            let enabled = ui.is_enabled();
            response.widget_info(move || {
                egui::WidgetInfo::labeled(egui::Role::Button, enabled, "Bring the floating chat back")
            });
            let words = match state {
                Some((_, state)) => format!("Floating chat: {state}"),
                None => "Floating chat".to_owned(),
            };
            if response.on_hover_cursor(CursorIcon::PointingHand).keys(self, &words, COMMAND).clicked() {
                self.log_command(COMMAND, None);
                self.show_float();
            }
        });
    }

    /// A window that closes leaves its floating chat to this one, put aside, unless there is one already.
    pub fn adopt_float(&mut self, other: &mut App) {
        if self.floats().is_none() && other.floats().is_some() {
            self.stored.floating = std::mem::take(&mut other.stored.floating);
            self.stored.floating.aside = true;
            self.stored.floating.lent = None;
        }
    }

    /// A side chat that is on its way and will float.
    pub fn is_float_coming(&self) -> bool {
        self.topics.values().any(|asked| matches!(&asked.topic, Topic::Side { floats: true, .. }))
    }

    /// The words for it in the command palette.
    pub fn float_words(&self) -> &'static str {
        match (self.floats().is_some(), self.stored.floating.aside) {
            (false, _) => "New floating chat",
            (true, true) => "Bring the floating chat back",
            (true, false) => "Go to the floating chat",
        }
    }

    fn new_floating_chat(&mut self) {
        if self.open.is_none() {
            return self.say("A floating chat begins with what a thread knows. Open a thread first.");
        }
        if !self.is_float_coming() {
            self.new_side_chat(true);
        }
    }
}

// The pages of these tests are those of the stand-in, which takes the place of WebView2 elsewhere.
#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;
    use crate::app::fake::{self, Wire};
    use crate::webview;
    use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput};
    use serde_json::{Value, json};

    const WINDOW: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1400.0, 900.0));

    fn draw_in(app: &mut App, screen: Rect, events: Vec<Event>) {
        let ctx = app.ctx.clone();
        let input = RawInput { screen_rect: Some(screen), events, ..RawInput::default() };
        ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        app.browser.window.store(1, std::sync::atomic::Ordering::Relaxed);
        // A side chat has no server in a test.
        app.sides.values_mut().for_each(|side| side.page = crate::app::Page::Main);
    }

    fn draw(app: &mut App, events: Vec<Event>) {
        draw_in(app, WINDOW, events);
    }

    fn rest(app: &mut App) {
        (0..6).for_each(|_| draw(app, Vec::new()));
    }

    fn write(app: &mut App, text: &str) {
        text.chars().for_each(|sign| draw(app, vec![Event::Text(sign.into())]));
    }

    fn press(app: &mut App, key: Key, modifiers: Modifiers) {
        draw(app, vec![Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }]);
        rest(app);
    }

    fn alt_f(app: &mut App) {
        press(app, Key::F, Modifiers::ALT);
    }

    fn mouse(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
    }

    fn drag(app: &mut App, from: Pos2, to: Pos2) {
        draw(app, vec![Event::PointerMoved(from)]);
        draw(app, vec![mouse(from, true)]);
        draw(app, vec![Event::PointerMoved(from + (to - from) / 2.0)]);
        draw(app, vec![Event::PointerMoved(to)]);
        draw(app, vec![mouse(to, false)]);
        rest(app);
    }

    fn click(app: &mut App, at: Pos2) {
        draw(app, vec![Event::PointerMoved(at)]);
        draw(app, vec![mouse(at, true)]);
        draw(app, vec![mouse(at, false)]);
        rest(app);
    }

    fn hear_of(app: &mut App, id: &str, more: Value) {
        let mut thread = json!({
            "id": id, "projectId": "p", "title": "Side chat", "modelSelection": { "instanceId": "i", "model": "m" },
            "runtimeMode": "full-access", "lineage": { "sideChat": true, "parentThreadId": "a" },
        });
        thread.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        app.shell.threads.insert(id.into(), serde_json::from_value(thread).unwrap());
    }

    fn window() -> (App, Wire) {
        webview::pretend();
        let (mut app, wire) = fake::window();
        crate::theme::install(&app.ctx);
        app.shell.threads.values_mut().for_each(|thread| thread.latest_run_id = Some("r".into()));
        rest(&mut app);
        (app, wire)
    }

    /// A window whose floating chat was just started with its key.
    fn floating() -> (App, Wire, String) {
        let (mut app, mut wire) = window();
        alt_f(&mut app);
        let (id, asked) = wire.command();
        assert_eq!((asked["type"].as_str(), asked["sideChat"].as_bool()), (Some("thread.fork"), Some(true)));
        let thread = asked["targetThreadId"].as_str().unwrap().to_owned();
        app.finish(id, Ok(Value::Null));
        // The answer comes before the list of threads knows it.
        rest(&mut app);
        assert_eq!(app.floats(), Some(thread.as_str()));
        hear_of(&mut app, &thread, json!({}));
        rest(&mut app);
        (app, wire, thread)
    }

    fn focused(app: &App) -> &'static str {
        let there = app.ctx.memory(|memory| memory.has_focus(app.message_box()));
        if there {
            return "main";
        }
        if app.has_keyboard_in_float(&app.ctx) { "float" } else { "other" }
    }

    fn draft<'a>(app: &'a App, id: &str) -> &'a str {
        app.sides.get(id).map_or(app.stored.draft(id), |side| side.stored.draft(id))
    }

    #[test]
    fn the_key_starts_it_puts_it_aside_and_brings_it_back() {
        let (mut app, _wire, id) = floating();
        assert_eq!(focused(&app), "float");
        write(&mut app, "words");
        alt_f(&mut app);
        assert!(app.stored.floating.aside && app.float.place.is_none());
        assert_eq!(focused(&app), "main");
        write(&mut app, "main");
        alt_f(&mut app);
        assert!(!app.stored.floating.aside && focused(&app) == "float");
        write(&mut app, "!");
        assert_eq!((draft(&app, &id), app.stored.draft("a")), ("words!", "main"));
        // From elsewhere the key goes into it first.
        app.composer.focus = true;
        rest(&mut app);
        alt_f(&mut app);
        assert!(!app.stored.floating.aside && focused(&app) == "float");
    }

    #[test]
    fn it_stays_confined_to_its_parent_thread_with_its_draft() {
        let (mut app, _wire, id) = floating();
        write(&mut app, "words");
        for thread in ["b", "c"] {
            app.go_to_thread(thread);
            rest(&mut app);
            assert!(app.float.place.is_none(), "confined to parent thread, hidden on {thread}");
        }
        app.go_to_thread("a");
        rest(&mut app);
        assert!(app.float.place.is_some() && app.sides.contains_key(&id));
        assert_eq!(draft(&app, &id), "words");
    }

    #[test]
    fn it_comes_back_after_a_restart() {
        for aside in [false, true] {
            let (mut app, _wire, id) = floating();
            write(&mut app, "words");
            if aside {
                alt_f(&mut app);
            }
            app.note_unsent();
            let written = serde_json::to_string(&app.stored).unwrap();
            let (mut again, _wire) = window();
            again.stored = serde_json::from_str(&written).unwrap();
            hear_of(&mut again, &id, json!({}));
            rest(&mut again);
            assert_eq!((again.float.place.is_none(), again.stored.floating.aside), (aside, aside));
            assert_eq!(focused(&again), "main", "it does not take the keyboard by itself");
            if aside {
                alt_f(&mut again);
            }
            assert_eq!(draft(&again, &id), "words");
        }
    }

    #[test]
    fn ctrl_w_closes_an_open_floating_chat() {
        let (mut app, _wire, id) = floating();
        assert_eq!(app.open_float(), Some(id.as_str()));
        let key = Event::Key {
            key: Key::W,
            physical_key: Some(Key::W),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL | Modifiers::COMMAND,
        };
        draw(&mut app, vec![key]);
        rest(&mut app);
        assert!(app.floats().is_none() && app.open_float().is_none());
    }

    #[test]
    fn a_reply_goes_on_while_it_is_aside_and_the_button_says_so() {
        let (mut app, mut wire, id) = floating();
        hear_of(&mut app, &id, json!({ "status": "running", "latestRunId": "r", "activeRunId": "r" }));
        alt_f(&mut app);
        assert!(app.sides.contains_key(&id), "it still listens to its thread");
        for kind in ["thread.stop", "thread.delete", "run.interrupt"] {
            assert!(!wire.has_asked("orchestration.dispatchCommand", kind));
        }
        // The button at the right edge brings it back.
        let button = pos2(WINDOW.right() - 12.0, 0.0);
        let room = Rect::from_min_max(pos2(0.0, crate::app::BAR), pos2(1400.0, 900.0 - crate::app::FOOTER));
        click(&mut app, pos2(button.x, room.center().y));
        assert!(!app.stored.floating.aside && focused(&app) == "float");
    }

    #[test]
    fn it_is_moved_and_resized_and_never_leaves_the_window() {
        let (mut app, _wire, _) = floating();
        let place = |app: &App| app.float.place.unwrap();
        let before = place(&app);
        let head = before.min + vec2(80.0, 16.0);
        drag(&mut app, head, head - vec2(200.0, 50.0));
        assert_eq!(place(&app), before.translate(vec2(-200.0, -50.0)));
        let before = place(&app);
        drag(&mut app, before.left_center(), before.left_center() - vec2(60.0, 0.0));
        assert_eq!((place(&app).left(), place(&app).right()), (before.left() - 60.0, before.right()));
        let from = place(&app).left_center();
        drag(&mut app, from, before.right_center());
        assert_eq!(place(&app).width(), LEAST.x, "it does not get too small");
        let head = place(&app).min + vec2(80.0, 16.0);
        drag(&mut app, head, head - vec2(3000.0, 3000.0));
        assert!(WINDOW.contains_rect(place(&app)));
        // Every size of the window, down to the smallest.
        for size in [vec2(1440.0, 900.0), vec2(800.0, 600.0), vec2(480.0, 320.0)] {
            let screen = Rect::from_min_size(Pos2::ZERO, size);
            (0..3).for_each(|_| draw_in(&mut app, screen, Vec::new()));
            assert!(screen.contains_rect(place(&app)), "{size:?}: {:?}", place(&app));
        }
        // In the large window it is as large as before.
        rest(&mut app);
        assert_eq!(place(&app).width(), LEAST.x);
        assert!(place(&app).height() > 500.0);
    }

    #[test]
    fn popup_stays_confined_to_main_chat_and_closing_keeps_draft() {
        let (mut app, mut wire, id) = floating();
        write(&mut app, "words");
        let place = app.float.place.unwrap();
        // Dragging far left cannot pull the side chat out of its main chat pane (past the sidebar).
        let head = place.min + vec2(40.0, 16.0);
        drag(&mut app, head, pos2(10.0, 10.0));
        let confined = app.float.place.unwrap();
        assert!(confined.left() >= crate::app::SIDEBAR, "confined to main chat: {confined:?}");
        assert!(confined.top() >= crate::app::BAR + crate::app::HEADER, "confined below header: {confined:?}");
        assert_eq!(draft(&app, &id), "words");
        // The cross closes it and deletes nothing that was written.
        click(&mut app, pos2(confined.right() - 20.0, confined.top() + 18.0));
        assert!(app.floats().is_none() && app.viewers.closed == [View::Side(id.clone())]);
        assert!(!wire.has_asked("orchestration.dispatchCommand", "thread.delete"));
        assert_eq!(app.stored.draft(&id), "words");
    }

    /// How much the head of the panel shows in the next picture, or nothing when it is not painted.
    fn seen(app: &mut App, events: Vec<Event>) -> Option<f32> {
        let ctx = app.ctx.clone();
        let input = RawInput { screen_rect: Some(WINDOW), events, ..RawInput::default() };
        let mut output = ctx.run_ui(input, |ui| app.window(ui));
        output.textures_delta.clear();
        let head = |shape: &egui::Shape| match shape {
            egui::Shape::Text(text) if text.galley.text() == "Side chat" => Some(text.opacity_factor),
            _ => None,
        };
        output.shapes.iter().find_map(|it| head(&it.shape))
    }

    #[test]
    fn it_fades_away_and_comes_back_the_same_way() {
        let (mut app, _wire, _) = floating();
        (0..30).for_each(|_| draw(&mut app, Vec::new()));
        assert_eq!(seen(&mut app, Vec::new()), Some(1.0));
        let key = |pressed| Event::Key {
            key: Key::F,
            physical_key: Some(Key::F),
            pressed,
            repeat: false,
            modifiers: Modifiers::ALT,
        };
        seen(&mut app, vec![key(true)]);
        let half = seen(&mut app, Vec::new()).unwrap();
        assert!(half > 0.0 && half < 1.0, "{half}");
        assert!(app.float.place.is_none(), "nothing in it can be clicked any more");
        (0..30).for_each(|_| draw(&mut app, Vec::new()));
        assert_eq!(seen(&mut app, Vec::new()), None);
        let coming = seen(&mut app, vec![key(true)]).unwrap();
        assert!(coming < 1.0, "{coming}");
        assert_eq!(focused(&app), "float", "the keyboard does not wait for it");
    }

    #[test]
    fn it_goes_when_its_thread_is_deleted() {
        let (mut app, _wire, id) = floating();
        app.shell.threads.remove(&id);
        rest(&mut app);
        assert!(app.floats().is_none() && app.float.place.is_none());
    }

    #[test]
    fn popup_stays_inside_main_chat_when_browser_is_open() {
        let (mut app, _wire, _) = floating();
        let tab = app.open_page_tab("https://example.com/", "default");
        app.stored.chat_width = Some(420.0);
        rest(&mut app);
        let page = app.browser.page(&tab).unwrap();
        let browser_right = webview::page(page).unwrap().place.area.right() as f32;
        let place = app.float.place.unwrap();
        // Even dragging left toward the browser cannot leave the main chat pane.
        drag(&mut app, place.min + vec2(40.0, 16.0), pos2(300.0, 250.0));
        let place = app.float.place.unwrap();
        assert!(place.left() >= browser_right, "popup stays inside main chat: {place:?} vs browser {browser_right}");
    }

    #[test]
    fn the_key_to_the_main_chat_works_from_it_and_uncovers_the_box() {
        let (mut app, _wire, id) = floating();
        write(&mut app, "words");
        app.stored.floating.corner = [10.0, 300.0];
        rest(&mut app);
        press(&mut app, Key::C, Modifiers::ALT);
        assert!(focused(&app) == "main" && !app.stored.floating.aside, "it is not in the way");
        alt_f(&mut app);
        app.stored.floating.corner = [400.0, 0.0];
        rest(&mut app);
        press(&mut app, Key::C, Modifiers::ALT);
        write(&mut app, "main");
        assert!(focused(&app) == "main" && app.stored.floating.aside, "it lay over the box");
        assert_eq!((draft(&app, &id), app.stored.draft("a")), ("words", "main"));
    }

    #[test]
    fn a_closed_window_leaves_it_to_the_other() {
        let (mut second, _two, id) = floating();
        write(&mut second, "words");
        second.note_unsent();
        let (mut first, _one) = window();
        first.adopt(&mut second);
        assert_eq!((first.floats(), first.stored.floating.aside), (Some(id.as_str()), true));
        assert_eq!(first.stored.draft(&id), "words");
    }

    #[test]
    fn escape_in_it_does_not_stop_the_main_chat() {
        let (mut app, mut wire, _) = floating();
        let run = json!({ "id": "r", "status": "running", "ordinal": 1 });
        app.conversation.runs.insert("r".into(), serde_json::from_value(run).unwrap());
        assert!(app.ui_busy());
        press(&mut app, Key::Escape, Modifiers::NONE);
        while wire.has_asked("orchestration.dispatchCommand", "thread.visit") {}
        assert!(wire.open.iter().all(|(_, tag, _)| *tag != "orchestration.dispatchCommand"), "{:?}", wire.open);
    }
}
