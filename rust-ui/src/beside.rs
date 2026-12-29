//! Where a side chat stands. With nothing else open it is a column at the right of the main chat. While a view is open,
//! which has the middle then, the side chat floats just left of the main chat over the lower right corner of that view.
//! It goes from one to the other by itself.
//!
//! `Viewers::beside` names the side chats of a thread that have this place, the newest at the end. Only that one shows,
//! and its title opens a list with the others. While it floats for a view it stays in that list and is lent to the
//! floating chat (`Lent`). One that the person made float themselves is not in the list and stays where it is.
//!
//! The column comes in from the right edge and goes back there (`Slide`), and the main chat moves along with its edge. All
//! places are the last ones at once; only what is painted is on its way.

use crate::app::{App, new_id};
use crate::floating::{Lent, Spot};
use crate::log::Area;
use crate::motion::{self, SLOWER};
use crate::room::VIEWS;
use crate::theme::{self, MUTED, TEXT, icons, xs};
use crate::viewers::View;
use eframe::egui::{self, Id, LayerId, Order, Rect, Sense, Ui, epaint::ClippedShape, pos2, vec2};
use serde_json::json;

/// How far the panel is from the edges of its main chat pane at first, and how large it is.
const GAP: f32 = 12.0;
const SIZE: egui::Vec2 = vec2(350.0, 470.0);

/// How a side chat comes to the screen and goes.
#[derive(Default)]
pub struct Slide {
    /// The thread in the last picture, and whether nothing but a side chat could stand beside it. When that is another one
    /// now, the column came or went with it and does not move.
    seen: Option<(Option<String>, bool)>,
    /// How much of the column is in the window, from 0 to 1.
    part: f32,
    at_once: bool,
    /// The thread, page and view that had the panel over them in the last picture.
    over: Option<(Option<String>, Option<String>, Option<View>)>,
    /// The panel over a web page as it was painted last.
    panel: Option<(Rect, Vec<ClippedShape>)>,
}

fn is_side(view: &View) -> bool {
    matches!(view, View::Side(_))
}

fn name_of(view: View) -> Option<String> {
    match view {
        View::Side(id) => Some(id),
        _ => None,
    }
}

impl App {
    pub fn is_there(&self, id: &str) -> bool {
        self.fresh_sides.contains(id) || self.shell.threads.get(id).is_some_and(|it| it.deleted_at.is_none())
    }

    /// Side chats always float as a popup confined inside their main chat pane, never in a separate column.
    pub fn column(&self) -> Option<&str> {
        None
    }

    /// A side chat that gave its place to the main chat in a narrow window.
    pub fn has_hidden_column(&self) -> bool {
        false
    }

    /// Whether this one must keep its state although it may not be drawn in this picture.
    pub fn keeps_side(&self, id: &str) -> bool {
        let front = self.viewers.tabs.get(self.viewers.active);
        self.floats() == Some(id)
            || self.viewers.beside.last().is_some_and(|it| it == id)
            || matches!(front, Some(View::Side(shown)) if shown == id)
    }

    /// A side chat is on the screen, wherever it stands.
    pub fn shows_side(&self) -> bool {
        let front = self.viewers.tabs.get(self.viewers.active).filter(|_| self.viewers.shown());
        let floats = self.floats().is_some() && !self.stored.floating.aside;
        self.column().is_some() || floats || front.is_some_and(is_side)
    }

    /// The button in the bar at the top. It opens a side chat, or the one that is there already, and puts it away without
    /// closing it: one of the column becomes the button at the edge, as a floating one does.
    pub fn toggle_side(&mut self) {
        let front = self.viewers.tabs.get(self.viewers.active).filter(|_| self.viewers.shown());
        let ctx = self.ctx.clone();
        if front.is_some_and(is_side) {
            self.close_views();
            self.composer.focus = true;
        } else if self.floats().is_some() && !self.stored.floating.aside {
            self.put_float_aside(&ctx);
        } else if let Some(id) = self.column().map(str::to_owned) {
            if self.is_narrow() {
                self.viewers.chat_first = true;
                self.leave_field();
                self.composer.focus = true;
                return;
            }
            // The button at the edge is for one side chat. Another one goes back to the list of its thread.
            let other = self.floats().map(str::to_owned).filter(|_| self.stored.floating.lent.is_none());
            self.forget_float();
            if let Some(other) = other {
                self.put_behind(&other);
            }
            self.stored.floating.lent = self.open.clone().map(|home| Lent { home, spot: None });
            self.stored.floating.thread = Some(id);
            self.put_float_aside(&ctx);
        } else {
            self.bring_side();
        }
    }

    fn bring_side(&mut self) {
        let lent = self.stored.floating.lent.as_ref();
        let is_here = lent.is_none_or(|lent| Some(&lent.home) == self.open.as_ref());
        let tab = self.viewers.tabs.iter().rfind(|view| is_side(view)).cloned();
        if self.floats().is_some() && is_here {
            self.show_float();
            // One of the column goes there at once, without a picture in which it floats.
            self.settle_sides();
        } else if self.has_hidden_column() {
            self.viewers.chat_first = false;
            let front = self.viewers.beside.last().cloned();
            front.inspect(|id| self.give_side_keyboard(id));
        } else if let Some(tab) = tab {
            self.open_view(tab);
        } else {
            self.new_side_chat(false);
        }
    }

    /// Before the parts of the window get their places: moves the side chats of the open thread to where they belong now.
    pub fn settle_sides(&mut self) {
        if !self.shell.loaded || !self.brought || self.choosing {
            return;
        }
        let known = &self.shell.threads;
        self.fresh_sides.retain(|id| !known.contains_key(id));
        let mut beside = std::mem::take(&mut self.viewers.beside);
        beside.retain(|id| self.is_there(id));
        self.viewers.beside = beside;
        let Some(open) = self.open.clone() else { return };
        // In the middle a side chat is only a view beside others. Alone it is no reason to move the main chat.
        if self.viewers.shown() && !self.viewers.tabs.is_empty() && self.viewers.tabs.iter().all(is_side) {
            let front = self.viewers.active.min(self.viewers.tabs.len() - 1);
            let front = self.viewers.tabs.remove(front);
            let tabs = std::mem::take(&mut self.viewers.tabs).into_iter().chain([front]).filter_map(name_of);
            let mut all: Vec<String> = tabs.collect();
            all.retain(|id| !self.viewers.beside.contains(id));
            all.append(&mut self.viewers.beside);
            self.viewers.beside = all;
            (self.viewers.active, self.viewers.full) = (0, false);
        }
        let lent_here = self.stored.floating.lent.as_ref().is_some_and(|lent| lent.home == open);
        if self.stored.floating.lent.as_ref().is_some_and(|lent| lent.home != open) {
            self.forget_float();
        }
        // Hidden views keep their tabs, but not the side chats that were put among them.
        if !self.viewers.shown() {
            let parked = std::mem::take(&mut self.viewers.parked);
            for id in parked.into_iter().rev() {
                if self.viewers.tabs.contains(&View::Side(id.clone())) {
                    self.close_side(&id);
                    self.viewers.beside.insert(0, id);
                }
            }
        }
        let Some(front) = self.viewers.beside.last().cloned() else { return };
        if self.floats() == Some(&front) {
            return;
        }
        if self.stored.floating.lent.is_none()
            && let Some(other) = self.floats().map(str::to_owned)
        {
            if !self.stored.floating.aside {
                // Keep the currently visible popup and park this thread's side chats if views are open.
                self.forget_float();
                self.put_behind(&other);
            } else {
                // It is out of sight, so the one that is seen gets the panel.
                self.forget_float();
                self.put_behind(&other);
            }
        }
        // Another one of this thread takes the place that the person gave the panel.
        let spot = self.stored.floating.lent.take().filter(|_| lent_here).and_then(|lent| lent.spot);
        self.stored.floating.thread = Some(front);
        self.stored.floating.aside = false;
        self.stored.floating.lent = Some(Lent { home: open, spot });
        self.float = Default::default();
    }

    /// Takes a side chat out of the place it has, without closing it.
    pub fn withdraw_side(&mut self, id: &str) {
        self.close_side(id);
        self.viewers.beside.retain(|it| it != id);
        if let Some(home) = self.stored.floating.lent.as_ref().map(|lent| lent.home.clone())
            && self.floats() == Some(id)
        {
            self.viewers_of(&home).beside.retain(|it| it != id);
        }
        if self.floats() == Some(id) {
            self.forget_float();
        }
    }

    /// Gives a side chat the place that the newest one has, in the column or in front of the view.
    pub fn place_side(&mut self, id: &str) {
        self.withdraw_side(id);
        if self.viewers.is_launcher() {
            // It was what the empty panel was asked for.
            self.viewers.close_empty();
        }
        if self.viewers.shown()
            && self.stored.floating.lent.is_none()
            && let Some(before) = self.floats().map(str::to_owned)
        {
            self.forget_float();
            self.put_behind(&before);
        }
        self.viewers.beside.push(id.to_owned());
        self.viewers.chat_first = false;
        self.settle_sides();
        self.area = Area::Chat;
        if !self.to_box.holds {
            self.give_side_keyboard(id);
        }
        self.ctx.request_repaint();
    }

    fn give_side_keyboard(&mut self, id: &str) {
        self.float.wants_keyboard = self.floats() == Some(id);
        if let Some(side) = self.sides.get_mut(id) {
            side.composer.focus = true;
        }
    }

    /// Where a side chat goes that has to make room: behind the others of the thread it belongs to.
    pub fn put_behind(&mut self, id: &str) {
        let parent = self.shell.threads.get(id).and_then(|thread| thread.lineage.parent_thread_id.clone());
        let parent = parent.filter(|parent| self.shell.threads.contains_key(parent)).or_else(|| self.open.clone());
        let Some(parent) = parent else { return };
        let beside = &mut self.viewers_of(&parent).beside;
        beside.retain(|it| it != id);
        beside.insert(0, id.to_owned());
    }

    /// The cross on its head, or the key: it can be opened again, unless nothing was ever written in it.
    pub fn end_side(&mut self, id: &str) {
        let had_keyboard = self.side_has_keyboard(&self.ctx);
        self.withdraw_side(id);
        let unused = self.sides.get(id).is_some_and(|side| side.is_unused());
        if unused {
            self.command("The side chat was not deleted", json!({ "type": "thread.delete", "threadId": id }));
        } else {
            self.viewers.closed.push(View::Side(id.to_owned()));
        }
        if had_keyboard {
            self.leave_field();
            self.composer.focus = true;
        }
        self.area = Area::Chat;
    }

    /// Closes the view of this tab, by its key or its cross.
    pub fn close_tab_of_view(&mut self, place: usize) {
        match self.viewers.tabs.get(place).cloned() {
            Some(View::Side(id)) => self.end_side(&id),
            _ => self.close_view(place),
        }
    }

    /// Opens the view or browser tab that was closed last. A side chat gets the place of the newest one.
    pub fn reopen_closed(&mut self) -> bool {
        if self.area == Area::Browser && self.reopen_closed_browser() {
            self.to_box.holds = false;
            return true;
        }
        while let Some(view) = self.viewers.closed.pop() {
            match view {
                View::Side(id) if !self.is_there(&id) => continue,
                View::Side(id) => {
                    self.to_box.holds = false;
                    self.place_side(&id);
                }
                view => {
                    self.to_box.holds = false;
                    self.open_view(view);
                }
            }
            return true;
        }
        if self.reopen_closed_browser() {
            self.to_box.holds = false;
            return true;
        }
        if self.reopen_closed_tab() {
            return true;
        }
        if self.has_closed_windows {
            self.wants_reopen_window = true;
            self.ctx.request_repaint_of(eframe::egui::ViewportId::ROOT);
            return true;
        }
        false
    }

    /// The room for the main chat (side chats now always float inside their main chat pane).
    pub fn split_for_column(&self, room: Rect) -> (Rect, Option<Rect>) {
        (room, None)
    }

    pub fn widen_column(&mut self, now: f32, step: f32) {
        self.stored.side_width = Some((now + step).clamp(VIEWS, 1200.0));
    }

    /// Notes how far the column is that has this place, or none. Gives how far the main chat is painted from its place.
    pub fn slide_column(&mut self, ui: &Ui, column: Option<Rect>) -> f32 {
        let is_alone = !(self.viewers.shown() || self.browser_shown() || self.choosing || self.is_narrow());
        let seen = Some((self.open.clone(), is_alone));
        self.slide.at_once = self.slide.seen != seen || !is_alone;
        self.slide.seen = seen;
        let goal = f32::from(u8::from(column.is_some()));
        let id = ui.scope_id().with("side chat slides");
        self.slide.part = motion::ahead(ui.ctx(), id, goal, SLOWER, self.slide.at_once);
        if self.browser_shown() {
            return 0.0;
        }
        // It stays in the middle of the room that the edge of the column leaves it.
        match column {
            Some(column) => column.width() / 2.0 * (1.0 - self.slide.part),
            None => -self.column_width / 2.0 * self.slide.part,
        }
    }

    /// Draws the side chat beside the main one, with the edge between the two, or what is left of it in this room.
    /// `between` is true when it stands between the browser and the main chat.
    pub fn side_column(&mut self, ui: &mut Ui, column: Option<Rect>, room: Rect, between: bool) {
        let id = ui.scope_id().with("side chat beside the chat");
        let (part, at_once) = (self.slide.part, self.slide.at_once);
        let since = motion::mark(ui);
        // The button at the top can have put it away in this picture.
        let shown = column.zip(self.column().map(str::to_owned));
        let area = shown.as_ref().map_or(room.with_min_x(room.right() - self.column_width), |(area, _)| *area);
        let is_moving = part > 0.0 && (part < 1.0 || shown.is_none()) && !at_once;
        if is_moving {
            // The main chat is still below it.
            theme::fill(ui.painter(), area, 0.0, theme::CANVAS);
            self.shades().paint_band(ui.painter(), area);
        }
        if let Some((area, side)) = &shown {
            self.column_width = area.width();
            motion::passing(ui, id, (true, at_once), (SLOWER, 0.0), |ui, _| self.side_view(ui, *area, side, true));
        } else {
            motion::passing(ui, id, (false, !is_moving), (SLOWER, 0.0), |_, _| {});
        }
        if !self.is_narrow() && (shown.is_some() || is_moving) {
            crate::viewers::border(ui, area, self.shades().band_line);
        }
        if is_moving {
            motion::slide(ui.ctx(), ui.layer_id(), since, vec2(area.width() * (1.0 - part), 0.0), room);
        }
        if shown.is_none() || self.is_narrow() || between {
            return;
        }
        let edge = Rect::from_min_max(area.min - vec2(3.0, 0.0), pos2(area.left() + 3.0, area.bottom()));
        let edge = ui.interact(edge, ui.scope_id().with("side chat edge"), Sense::drag());
        if edge.dragged() {
            self.widen_column(area.width(), -edge.drag_delta().x);
        }
        edge.on_hover_and_drag_cursor(egui::CursorIcon::ResizeHorizontal);
    }

    /// The panel over a web page. That page is a window above all that is drawn here and has a hole for the panel, through
    /// which nothing half transparent may be seen. So there it comes up from its lower edge instead of fading, and the hole
    /// goes along with it. Called when the panel is painted, if it is there.
    pub fn slide_panel(&mut self, ctx: &egui::Context) {
        let front = self.viewers.tabs.get(self.viewers.active).filter(|_| self.viewers.shown() && !self.choosing);
        let page = self.front_page().map(str::to_owned);
        let is_page = page.is_some();
        let over = Some((self.open.clone(), page, front.cloned()));
        let at_once = !is_page || self.slide.over != over;
        self.slide.over = over;
        let layer = LayerId::new(Order::Middle, Id::unique(crate::floating::PANEL));
        let shapes = motion::all_of(ctx, layer);
        let there = !shapes.is_empty();
        let id = Id::unique("floating chat over a page");
        let part = motion::ahead(ctx, id, f32::from(u8::from(there)), SLOWER, at_once);
        if there {
            self.slide.panel = self.float.place.filter(|_| is_page).map(|place| (place, shapes));
        } else if at_once || part <= 0.0 {
            self.slide.panel = None;
        }
        let Some((place, shapes)) = &self.slide.panel else { return };
        if !there {
            motion::again(ctx, layer, shapes);
        }
        motion::slide(ctx, layer, 0, vec2(0.0, place.height() * (1.0 - part)), *place);
    }

    /// Where the popup starts inside its main chat pane when the person has not moved it yet.
    pub fn first_spot(&self, room: Rect, _views: Rect) -> Rect {
        let wanted = self.stored.floating.view_size.map_or(SIZE, egui::Vec2::from);
        Spot { size: wanted.into(), corner: [GAP, 120.0] }.place(room)
    }

    /// The name of a side chat in its head. With several of the same thread it opens a list of them.
    pub fn side_name(&mut self, ui: &Ui, at: egui::Pos2, id: &str, title: &str, room: f32) {
        let mine = self.viewers.beside.iter().any(|it| it == id);
        let look = xs(TEXT).weight(500.0);
        if !mine || self.viewers.beside.len() < 2 {
            look.within(ui.painter(), at, title, room);
            return;
        }
        let words = look.lay(ui.painter(), title, room - 20.0);
        let place = Rect::from_min_size(at - vec2(6.0, 4.0), words.size() + vec2(30.0, 8.0));
        let response = ui.interact(place, ui.scope_id().with("side chats"), Sense::click());
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
        if response.hovered() || open {
            theme::fill(ui.painter(), place, 6.0, theme::HOVER);
        }
        let arrow = pos2(at.x + words.size().x + 5.0, at.y + 1.0);
        ui.painter().galley(at, words, TEXT);
        icons::CHEVRON_DOWN.at(ui.painter(), arrow, 14.0, MUTED);
        crate::keyboard::named(ui, &response, "The side chats of this thread");
        let mut chosen = None;
        egui::Popup::menu(&response).frame(crate::title_menu::frame()).gap(4.0).show(|ui| {
            ui.set_width(240.0);
            for other in self.viewers.beside.iter().rev() {
                let thread = self.shell.threads.get(other);
                let title = thread.map(|thread| thread.title.as_str()).filter(|title| !title.is_empty());
                let since = thread.map(|thread| crate::clock::ago(thread.active_at(), self.now)).unwrap_or_default();
                if crate::title_menu::option(ui, title.unwrap_or("Side chat"), &since, other == id).clicked() {
                    chosen = Some(other.clone());
                    ui.close();
                }
            }
        });
        response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if let Some(chosen) = chosen.filter(|chosen| chosen != id) {
            self.viewers.beside.retain(|it| *it != chosen);
            self.viewers.beside.push(chosen.clone());
            self.to_box.holds = false;
            self.settle_sides();
            self.give_side_keyboard(&chosen);
            ui.ctx().request_repaint();
        }
    }

    /// The number of a side chat that is asked for. The list of threads does not know it for a moment.
    pub fn new_side_id(&mut self) -> String {
        let id = new_id();
        self.fresh_sides.insert(id.clone());
        id
    }
}

// The pages of these tests are those of the stand-in, which takes the place of WebView2 elsewhere.
#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;
    use crate::app::fake::{self, Wire};
    use crate::webview;
    use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Vec2};
    use serde_json::Value;

    const LARGE: Vec2 = vec2(1400.0, 900.0);

    fn draw(app: &mut App, size: Vec2, events: Vec<Event>) {
        let ctx = app.ctx.clone();
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, size));
        ctx.run_ui(RawInput { screen_rect, events, ..RawInput::default() }, |ui| app.window(ui)).textures_delta.clear();
        app.browser.window.store(1, std::sync::atomic::Ordering::Relaxed);
        // A side chat has no server in a test.
        app.sides.values_mut().for_each(|side| side.page = crate::app::Page::Main);
    }

    fn rest(app: &mut App, size: Vec2) {
        (0..6).for_each(|_| draw(app, size, Vec::new()));
    }

    fn write(app: &mut App, size: Vec2, text: &str) {
        text.chars().for_each(|sign| draw(app, size, vec![Event::Text(sign.into())]));
    }

    fn press(app: &mut App, size: Vec2, key: Key, modifiers: Modifiers) {
        let event = Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers };
        draw(app, size, vec![event]);
        rest(app, size);
    }

    fn drag(app: &mut App, size: Vec2, from: Pos2, to: Pos2) {
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        for event in [
            Event::PointerMoved(from),
            button(from, true),
            Event::PointerMoved(from + (to - from) / 2.0),
            Event::PointerMoved(to),
            button(to, false),
        ] {
            draw(app, size, vec![event]);
        }
        rest(app, size);
    }

    fn window(size: Vec2) -> (App, Wire) {
        webview::pretend();
        let (mut app, wire) = fake::window();
        theme::install(&app.ctx);
        app.shell.threads.values_mut().for_each(|thread| thread.latest_run_id = Some("r".into()));
        rest(&mut app, size);
        (app, wire)
    }

    fn hear_of(app: &mut App, id: &str) {
        let thread = json!({
            "id": id, "projectId": "p", "title": format!("Side {id}"), "runtimeMode": "full-access",
            "modelSelection": { "instanceId": "i", "model": "m" },
            "lineage": { "sideChat": true, "parentThreadId": "a" },
        });
        app.shell.threads.insert(id.into(), serde_json::from_value(thread).unwrap());
    }

    /// Asks for a side chat as `/btw` and the launcher do.
    fn start(app: &mut App, wire: &mut Wire, size: Vec2) -> String {
        app.new_side_chat(false);
        let (number, asked) = wire.command();
        let id = asked["targetThreadId"].as_str().unwrap().to_owned();
        app.finish(number, Ok(Value::Null));
        rest(app, size);
        hear_of(app, &id);
        rest(app, size);
        id
    }

    fn has_keyboard(app: &App, id: &str) -> bool {
        app.sides.get(id).is_some_and(|side| app.ctx.memory(|memory| memory.has_focus(side.message_box())))
    }

    fn draft<'a>(app: &'a App, id: &str) -> &'a str {
        app.sides.get(id).map_or(app.stored.draft(id), |side| side.stored.draft(id))
    }

    fn list(app: &App) -> f32 {
        if app.has_list() { crate::app::SIDEBAR } else { 0.0 }
    }

    #[test]
    fn side_chat_always_opens_as_a_popup_confined_to_main_chat() {
        for size in [LARGE, vec2(1000.0, 700.0), vec2(640.0, 480.0)] {
            let (mut app, mut wire) = window(size);
            let id = start(&mut app, &mut wire, size);
            assert!(app.column().is_none(), "{size}");
            assert_eq!(app.floats(), Some(id.as_str()), "{size}");
            assert!(app.shows_side() && has_keyboard(&app, &id), "{size}");
            let place = app.float.place.unwrap();
            let chat_left = list(&app);
            let chat_top = crate::app::BAR + crate::app::HEADER;
            let chat_bottom = size.y - crate::app::FOOTER;
            assert!(place.left() >= chat_left, "{size}: {place:?} left of {chat_left}");
            assert!(place.right() <= size.x, "{size}: {place:?}");
            assert!(place.top() >= chat_top, "{size}: {place:?} above {chat_top}");
            assert!(place.bottom() <= chat_bottom, "{size}: {place:?} below {chat_bottom}");
            // Dragging far outside its main chat pane keeps it strictly confined.
            let handle = place.min + vec2(40.0, 16.0);
            drag(&mut app, size, handle, pos2(-200.0, -200.0));
            let after = app.float.place.unwrap();
            assert!(after.left() >= chat_left && after.top() >= chat_top, "{size}: {after:?}");
        }
    }

    #[test]
    fn the_button_in_the_bar_puts_it_away_and_brings_it_back() {
        for size in [LARGE, vec2(560.0, 480.0)] {
            let (mut app, mut wire) = window(size);
            assert!(!app.shows_side());
            app.toggle_side();
            let (number, asked) = wire.command();
            let id = asked["targetThreadId"].as_str().unwrap().to_owned();
            app.finish(number, Ok(Value::Null));
            hear_of(&mut app, &id);
            rest(&mut app, size);
            write(&mut app, size, "words");
            for _ in 0..2 {
                assert!(app.shows_side() && app.floats() == Some(&id) && has_keyboard(&app, &id), "{size}");
                app.toggle_side();
                rest(&mut app, size);
                assert!(!app.shows_side() && app.stored.floating.aside, "{size}");
                assert!(app.ctx.memory(|memory| memory.has_focus(app.message_box())), "{size}");
                app.toggle_side();
                rest(&mut app, size);
            }
            assert_eq!(draft(&app, &id), "words");
        }
    }

    #[test]
    fn closing_opening_again_and_deleting() {
        let (mut app, mut wire) = window(LARGE);
        let id = start(&mut app, &mut wire, LARGE);
        write(&mut app, LARGE, "words");
        app.end_side(&id);
        rest(&mut app, LARGE);
        assert!(app.floats().is_none() && !wire.has_asked("orchestration.dispatchCommand", "thread.delete"));
        press(&mut app, LARGE, Key::T, Modifiers::CTRL | Modifiers::SHIFT);
        assert_eq!((app.floats(), draft(&app, &id)), (Some(id.as_str()), "words"));
        // One in which nothing was written is deleted, and there is nothing to open again.
        let empty = start(&mut app, &mut wire, LARGE);
        app.sides.get_mut(&empty).unwrap().conversation.loaded = true;
        app.end_side(&empty);
        rest(&mut app, LARGE);
        let (_, asked) = wire.command();
        assert_eq!((asked["type"].as_str(), asked["threadId"].as_str()), (Some("thread.delete"), Some(empty.as_str())));
        assert!(app.viewers.closed.is_empty() && app.floats() == Some(id.as_str()));
        // Deleted on another device.
        app.shell.threads.remove(&id);
        rest(&mut app, LARGE);
        assert!(app.floats().is_none() && app.viewers.beside.is_empty());
    }

    #[test]
    fn it_returns_after_switching_threads_and_restart() {
        let (mut app, mut wire) = window(LARGE);
        let id = start(&mut app, &mut wire, LARGE);
        write(&mut app, LARGE, "words");
        app.go_to_thread("b");
        rest(&mut app, LARGE);
        assert!(app.floats().is_none());
        app.go_to_thread("a");
        rest(&mut app, LARGE);
        assert_eq!((app.floats(), draft(&app, &id)), (Some(id.as_str()), "words"));
        app.note_unsent();
        let written = serde_json::to_string(&app.stored).unwrap();
        let (mut again, _wire) = window(LARGE);
        again.stored = serde_json::from_str(&written).unwrap();
        hear_of(&mut again, &id);
        again.go_to_thread("b");
        again.go_to_thread("a");
        rest(&mut again, LARGE);
        assert_eq!((again.floats(), draft(&again, &id)), (Some(id.as_str()), "words"));
    }

    /// The colors of the filled places and of the lines around places that a picture of this chat has.
    fn painted(app: &mut App) -> (Vec<egui::Color32>, Vec<(f32, egui::Color32)>) {
        let ctx = app.ctx.clone();
        let mut found = (Vec::new(), Vec::new());
        // So long that it is no longer coming.
        for _ in 0..40 {
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 700.0)));
            let mut output = ctx.run_ui(RawInput { screen_rect, ..RawInput::default() }, |ui| app.chat_only(ui));
            output.textures_delta.clear();
            found = (Vec::new(), Vec::new());
            for shape in &output.shapes {
                match &shape.shape {
                    egui::Shape::Rect(it) => {
                        found.0.push(it.fill);
                        found.1.push((it.stroke.width, it.stroke.color));
                    }
                    egui::Shape::Mesh(mesh) => found.0.extend(mesh.vertices.iter().map(|corner| corner.color)),
                    _ => {}
                }
            }
        }
        found
    }

    #[test]
    fn a_message_of_the_person_is_filled_in_the_main_chat_and_outlined_in_a_side_chat() {
        let line = (1.5, theme::tint(theme::PRIMARY, 0.7));
        for text in ["short".to_owned(), "a long line of a message\n\n".repeat(60)] {
            for is_side in [false, true] {
                let (mut app, _wire) = fake::window();
                theme::install(&app.ctx);
                app.is_side = is_side;
                let item = json!({ "id": "m", "type": "user_message", "text": text, "ordinal": 1, "runId": "r" });
                app.conversation.items = vec![serde_json::from_value(item).unwrap()];
                app.conversation.loaded = true;
                let (fills, lines) = painted(&mut app);
                assert_eq!(fills.contains(&theme::MESSAGE), !is_side, "filled, side: {is_side}");
                assert_eq!(lines.contains(&line), is_side, "outlined, side: {is_side}");
            }
        }
    }
}
