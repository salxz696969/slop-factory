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
use crate::floating::{Floating, Lent, Spot};
use crate::log::Area;
use crate::motion::{self, SLOWER};
use crate::room::{CHAT, VIEWS};
use crate::theme::{self, MUTED, TEXT, icons, xs};
use crate::viewers::View;
use eframe::egui::{self, Id, LayerId, Order, Rect, Sense, Ui, epaint::ClippedShape, pos2, vec2};
use serde_json::json;

/// How much of the room beside the thread list the column gets at first.
const SHARE: f32 = 0.42;
/// How far the panel is from the main chat and from the lower edge at first, and how large it is.
const GAP: f32 = 12.0;
const SIZE: egui::Vec2 = vec2(350.0, 470.0);
/// The tabs over a view, which the panel leaves free when the window is not too low.
const TABS: f32 = crate::app::HEADER;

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

    /// The side chat in the column, or the one that would be there if the window had room.
    fn front_beside(&self) -> Option<&str> {
        if self.viewers.shown() || self.choosing || (self.browser_shown() && self.browser.full) {
            return None;
        }
        self.viewers.beside.last().map(String::as_str).filter(|id| self.floats() != Some(id))
    }

    /// The side chat that stands in the column now. In a narrow window the column has the place of the main chat.
    pub fn column(&self) -> Option<&str> {
        self.front_beside().filter(|_| !(self.viewers.chat_first && self.is_narrow()))
    }

    /// A side chat that gave its place to the main chat in a narrow window.
    pub fn has_hidden_column(&self) -> bool {
        self.front_beside().is_some() && self.column().is_none()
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
        if !self.viewers.shown() {
            // Hidden views keep their tabs, but not the side chats that were put among them.
            let parked = std::mem::take(&mut self.viewers.parked);
            for id in parked.into_iter().rev() {
                if self.viewers.tabs.contains(&View::Side(id.clone())) {
                    self.close_side(&id);
                    self.viewers.beside.insert(0, id);
                }
            }
            if lent_here && !self.stored.floating.aside {
                self.take_back();
            }
            return;
        }
        let Some(front) = self.viewers.beside.last().cloned() else { return };
        if self.floats() == Some(&front) {
            return;
        }
        if self.stored.floating.lent.is_none()
            && let Some(other) = self.floats().map(str::to_owned)
        {
            if !self.stored.floating.aside {
                // The person gave the panel to another side chat, which keeps it. These are tabs until the views close.
                self.viewers.parked = std::mem::take(&mut self.viewers.beside);
                self.viewers.tabs.extend(self.viewers.parked.iter().cloned().map(View::Side));
                return;
            }
            // It is out of sight, so the one that is seen gets the panel.
            self.forget_float();
            self.put_behind(&other);
        }
        // Another one of this thread takes the place that the person gave the panel.
        let spot = self.stored.floating.lent.take().filter(|_| lent_here).and_then(|lent| lent.spot);
        self.stored.floating.thread = Some(front);
        self.stored.floating.aside = false;
        self.stored.floating.lent = Some(Lent { home: open, spot });
        self.float = Default::default();
    }

    /// The panel ends and its chat stands in the column again.
    fn take_back(&mut self) {
        if self.float.wants_keyboard {
            match self.floats().map(str::to_owned).and_then(|id| self.sides.get_mut(&id)) {
                Some(side) => side.composer.focus = true,
                // It takes the keyboard as it is made.
                None => self.to_box.holds = false,
            }
        }
        self.forget_float();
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

    /// The room for the main chat and for the column at its right.
    pub fn split_for_column(&self, room: Rect) -> (Rect, Option<Rect>) {
        if self.column().is_none() {
            return (room, None);
        }
        if self.is_narrow() {
            return (room.with_max_x(room.left()), Some(room));
        }
        let wanted = self.stored.side_width.unwrap_or(room.width() * SHARE);
        let width = wanted.min(room.width() - CHAT).max(VIEWS);
        let (chat, column) = room.split_left_right_at_x((room.right() - width).round());
        (chat, Some(column))
    }

    pub fn widen_column(&mut self, now: f32, step: f32) {
        self.stored.side_width = Some((now + step).clamp(VIEWS, 1200.0));
    }

    /// The button of the panel: into the column, or among the views that are open.
    pub fn show_beside(&mut self, id: &str) {
        if self.viewers.shown() && !self.viewers.is_launcher() {
            self.withdraw_side(id);
            self.open_view(View::Side(id.to_owned()));
        } else {
            self.place_side(id);
        }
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

    /// Where the panel is while it floats only for a view and the person did not move it. It leaves the main chat free.
    pub fn first_spot(&self, room: Rect, views: Rect) -> Rect {
        let wanted = self.stored.floating.view_size.map_or(SIZE, egui::Vec2::from);
        if !self.viewers.shown() || self.choosing {
            // Its own thread is not on the screen.
            return Spot { size: wanted.into(), corner: Floating::default().corner }.place(room);
        }
        let high = views.height() - GAP - if views.height() > 300.0 { TABS + GAP } else { GAP };
        let size = wanted.min(vec2(views.width() - 2.0 * GAP, high)).max(vec2(1.0, 1.0));
        Rect::from_min_size(views.max - vec2(GAP, GAP) - size, size)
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
    fn alone_it_is_a_column_at_the_right() {
        for size in [LARGE, vec2(1000.0, 700.0), vec2(640.0, 480.0)] {
            let (mut app, mut wire) = window(size);
            let id = start(&mut app, &mut wire, size);
            assert_eq!(app.column(), Some(id.as_str()), "{size}");
            assert!(app.floats().is_none() && app.viewers.tabs.is_empty() && !app.viewers.shown());
            assert!(!app.views_cover_chat() && has_keyboard(&app, &id));
            let room = size.x - list(&app);
            let wanted = (room * SHARE).max(VIEWS).min(room - CHAT);
            assert!((app.column_width - wanted).abs() <= 1.0, "{} of {room}", app.column_width);
            let main = app.composer.place.unwrap();
            assert!(main.right() <= size.x - app.column_width, "the box of the main chat is left of it");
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
                assert!(app.shows_side() && app.column() == Some(&id) && has_keyboard(&app, &id), "{size}");
                app.toggle_side();
                rest(&mut app, size);
                assert!(!app.shows_side() && app.column().is_none(), "{size}");
                assert!(app.ctx.memory(|memory| memory.has_focus(app.message_box())), "{size}");
                app.toggle_side();
                rest(&mut app, size);
            }
            assert_eq!(draft(&app, &id), "words");
        }
        // In front of a view, and with another one that the person put aside.
        let (mut app, mut wire) = window(LARGE);
        let first = start(&mut app, &mut wire, LARGE);
        app.open_view(View::Files);
        rest(&mut app, LARGE);
        assert!(app.shows_side() && app.floats() == Some(&first));
        app.toggle_side();
        rest(&mut app, LARGE);
        assert!(!app.shows_side() && app.viewers.shown());
        app.toggle_side();
        rest(&mut app, LARGE);
        assert!(app.shows_side());
        app.close_views();
        rest(&mut app, LARGE);
        app.float_side(&first);
        app.put_float_aside(&app.ctx.clone());
        let second = start(&mut app, &mut wire, LARGE);
        assert_eq!((app.column(), app.floats()), (Some(second.as_str()), Some(first.as_str())));
        app.toggle_side();
        rest(&mut app, LARGE);
        assert_eq!((app.shows_side(), app.floats()), (false, Some(second.as_str())));
        assert!(app.viewers.beside.contains(&first), "it is in the list");
    }

    #[test]
    fn its_edge_is_dragged_and_remembered_apart_from_that_of_the_views() {
        let (mut app, mut wire) = window(LARGE);
        start(&mut app, &mut wire, LARGE);
        let before = app.column_width;
        let edge = pos2(LARGE.x - before, 400.0);
        drag(&mut app, LARGE, edge, edge - vec2(60.0, 0.0));
        assert!((app.column_width - before - 60.0).abs() <= 1.0, "{before} to {}", app.column_width);
        assert_eq!((app.stored.side_width.map(f32::round), app.stored.chat_width), (Some(app.column_width), None));
        // The main chat keeps its room, and the column too.
        let edge = pos2(LARGE.x - app.column_width, 400.0);
        drag(&mut app, LARGE, edge, pos2(10.0, 400.0));
        assert!(LARGE.x - list(&app) - app.column_width >= CHAT - 1.0);
        let edge = pos2(LARGE.x - app.column_width, 400.0);
        drag(&mut app, LARGE, edge, pos2(LARGE.x - 5.0, 400.0));
        assert_eq!(app.column_width, VIEWS);
    }

    #[test]
    fn in_front_of_a_view_it_floats_left_of_the_main_chat() {
        for size in [vec2(1600.0, 1000.0), LARGE, vec2(1000.0, 700.0), vec2(640.0, 480.0)] {
            let (mut app, mut wire) = window(size);
            app.open_view(View::Changes);
            rest(&mut app, size);
            let id = start(&mut app, &mut wire, size);
            assert_eq!((app.floats(), app.column()), (Some(id.as_str()), None));
            assert_eq!(app.viewers.tabs, [View::Changes]);
            let place = app.float.place.unwrap();
            let chat = size.x - app.stored.chat_width.unwrap_or(420.0).min(size.x - list(&app) - VIEWS).max(CHAT);
            assert!((place.right() - (chat - GAP)).abs() <= 1.0, "{size}: {place} beside {chat}");
            assert!((place.bottom() - (size.y - crate::app::FOOTER - GAP)).abs() <= 1.0, "{size}: {place}");
            assert!(place.left() >= list(&app) + GAP - 1.0 && place.top() > crate::app::BAR);
            assert!(place.width() <= SIZE.x && place.height() <= SIZE.y);
            assert!(size.x < 1200.0 || place.size() == SIZE, "{size}: {place}");
            assert!(has_keyboard(&app, &id));
        }
    }

    #[test]
    fn it_goes_from_one_place_to_the_other_with_all_it_has() {
        let (mut app, mut wire) = window(LARGE);
        let id = start(&mut app, &mut wire, LARGE);
        write(&mut app, LARGE, "one ");
        let state: *const App = &*app.sides[&id];
        app.open_view(View::Changes);
        rest(&mut app, LARGE);
        assert!(app.float.place.is_some() && has_keyboard(&app, &id));
        write(&mut app, LARGE, "two ");
        // The same state, so what it shows and where it was scrolled to is the same too.
        assert!(std::ptr::eq(state, &*app.sides[&id]));
        app.open_view(View::File("a.txt".into()));
        rest(&mut app, LARGE);
        app.close_view(1);
        rest(&mut app, LARGE);
        assert!(app.float.place.is_some(), "one view is still open");
        app.give_side_keyboard(&id);
        rest(&mut app, LARGE);
        app.close_view(0);
        app.composer.focus = false;
        rest(&mut app, LARGE);
        assert_eq!((app.column(), app.floats()), (Some(id.as_str()), None));
        assert!(has_keyboard(&app, &id) && std::ptr::eq(state, &*app.sides[&id]));
        write(&mut app, LARGE, "three");
        assert_eq!(draft(&app, &id), "one two three");
        // The key that hides all views does the same.
        app.open_view(View::Changes);
        rest(&mut app, LARGE);
        app.close_views();
        rest(&mut app, LARGE);
        assert_eq!(app.column(), Some(id.as_str()));
    }

    #[test]
    fn where_the_person_puts_it_counts_as_long_as_it_floats() {
        let (mut app, mut wire) = window(LARGE);
        start(&mut app, &mut wire, LARGE);
        app.open_view(View::Changes);
        rest(&mut app, LARGE);
        let first = app.float.place.unwrap();
        let head = first.min + vec2(120.0, 16.0);
        drag(&mut app, LARGE, head, head - vec2(100.0, 50.0));
        let moved = first.translate(vec2(-100.0, -50.0));
        assert_eq!(app.float.place, Some(moved));
        app.stored.chat_width = Some(500.0);
        for thread in ["b", "a"] {
            app.go_to_thread(thread);
            rest(&mut app, LARGE);
            assert_eq!(app.float.place, Some(moved), "{thread}");
        }
        app.stored.chat_width = None;
        app.close_view(0);
        rest(&mut app, LARGE);
        app.open_view(View::Changes);
        rest(&mut app, LARGE);
        assert_eq!(app.float.place, Some(first));
        // The place of a chat that the person made float is another one.
        assert_eq!((app.stored.floating.size, app.stored.floating.corner), ([440.0, 520.0], [16.0, 148.0]));
    }

    /// Where the head of the side chat is painted in the next picture, or nothing when it is not.
    fn head(app: &mut App, events: Vec<Event>) -> Option<Pos2> {
        let ctx = app.ctx.clone();
        let input =
            RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, LARGE)), events, ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| app.window(ui));
        output.textures_delta.clear();
        app.sides.values_mut().for_each(|side| side.page = crate::app::Page::Main);
        output.shapes.iter().find_map(|it| match &it.shape {
            egui::Shape::Text(text) if text.galley.text() == "Side chat" => {
                Some(it.transform_after_tessellation * text.pos)
            }
            _ => None,
        })
    }

    #[test]
    fn it_slides_in_and_out_with_the_edge_and_not_with_its_thread() {
        let (mut app, mut wire) = window(LARGE);
        start(&mut app, &mut wire, LARGE);
        (0..4).for_each(|_| rest(&mut app, LARGE));
        let place = head(&mut app, Vec::new()).unwrap();
        let ways = |app: &mut App| (0..20).map(|_| head(app, Vec::new()).map(|at| at.x - place.x)).collect::<Vec<_>>();
        app.toggle_side();
        let out = ways(&mut app);
        let gone = out.iter().position(Option::is_none).expect("it goes");
        assert!((5..16).contains(&gone), "{out:?}");
        assert!(out[..gone].is_sorted() && out[gone - 1] > Some(100.0), "{out:?}");
        assert!(out[gone..].iter().all(Option::is_none), "{out:?}");
        app.toggle_side();
        let back = ways(&mut app);
        assert!(back[0] > Some(100.0) && back.iter().rev().is_sorted() && back[19] == Some(0.0), "{back:?}");
        // With another thread it is just gone, and just there again.
        app.go_to_thread("b");
        assert_eq!(head(&mut app, Vec::new()), None);
        rest(&mut app, LARGE);
        app.go_to_thread("a");
        assert_eq!(head(&mut app, Vec::new()), Some(place));
    }

    #[test]
    fn with_a_browser_a_side_chat_stands_between_browser_and_chat() {
        let (mut app, mut wire) = window(LARGE);
        let tab = app.open_page_tab("https://example.com/", "default");
        rest(&mut app, LARGE);
        let id = start(&mut app, &mut wire, LARGE);
        assert_eq!((app.column(), app.floats()), (Some(id.as_str()), None));
        let page = app.browser.page(&tab).unwrap();
        let browser_area = webview::page(page).unwrap().place.area;
        let side_box = app.sides[&id].composer.place.unwrap();
        let main = app.composer.place.unwrap();
        assert_eq!(browser_area.x, 256, "browser stays right of the sidebar");
        assert!(side_box.left() >= browser_area.right() as f32, "side chat stands right of browser");
        assert!(main.left() >= side_box.right(), "main chat stays on the far right");
    }

    #[test]
    fn over_a_page_the_hole_goes_along_with_it() {
        let (mut app, mut wire) = window(LARGE);
        let tab = app.open_page_tab("https://example.com/", "default");
        rest(&mut app, LARGE);
        let page = app.browser.page(&tab).unwrap();
        let id = start(&mut app, &mut wire, LARGE);
        app.float_side(&id);
        app.stored.floating.corner = [600.0, 120.0];
        (0..4).for_each(|_| rest(&mut app, LARGE));
        let high = |app: &mut App| {
            draw(app, LARGE, Vec::new());
            webview::page(page).unwrap().place.holes.iter().map(|hole| hole.area.height).max().unwrap_or(0)
        };
        let whole = high(&mut app);
        assert_eq!(whole, crate::covers::in_pixels(app.float.place.unwrap(), 1.0).height);
        app.put_float_aside(&app.ctx.clone());
        let out: Vec<i32> = (0..20).map(|_| high(&mut app)).collect();
        assert!(out.iter().rev().is_sorted() && out.iter().any(|it| *it > 50 && *it < whole - 50), "{out:?}");
        // The button at the edge can lie over the page too.
        assert!(out[19] < 50, "{out:?}");
        app.show_float();
        let back: Vec<i32> = (0..20).map(|_| high(&mut app)).collect();
        assert!(back.is_sorted() && back[0] < whole / 2 && back[19] == whole, "{back:?}");
    }

    #[test]
    fn its_size_in_front_of_a_view_is_remembered() {
        let (mut app, mut wire) = window(LARGE);
        start(&mut app, &mut wire, LARGE);
        app.open_view(View::Changes);
        rest(&mut app, LARGE);
        let first = app.float.place.unwrap();
        let corner = first.min + vec2(1.0, 1.0);
        drag(&mut app, LARGE, corner, corner - vec2(40.0, 30.0));
        let larger = Rect::from_min_max(first.min - vec2(40.0, 30.0), first.max);
        assert_eq!(app.float.place, Some(larger));
        app.close_view(0);
        rest(&mut app, LARGE);
        app.open_view(View::Changes);
        rest(&mut app, LARGE);
        assert_eq!(app.float.place, Some(larger));
        // Also after a restart, and for the next side chat.
        let written = serde_json::to_string(&app.stored).unwrap();
        let (mut again, mut wire) = window(LARGE);
        again.stored = serde_json::from_str(&written).unwrap();
        again.open_view(View::Changes);
        start(&mut again, &mut wire, LARGE);
        assert_eq!(again.float.place, Some(larger));
    }

    #[test]
    fn one_that_the_person_floats_stays_floating() {
        let (mut app, mut wire) = window(LARGE);
        let id = start(&mut app, &mut wire, LARGE);
        let button = pos2(LARGE.x - 72.0, crate::app::BAR + 18.0);
        drag(&mut app, LARGE, button, button);
        let place = app.float.place.unwrap();
        assert!(app.stored.floating.lent.is_none() && app.column().is_none());
        app.open_view(View::Changes);
        rest(&mut app, LARGE);
        assert_eq!(app.float.place, Some(place));
        // Another view is open, so the button makes it a tab, which goes to the column when it is alone.
        app.show_beside(&id);
        rest(&mut app, LARGE);
        assert_eq!(
            (app.viewers.tabs.as_slice(), app.floats()),
            ([View::Changes, View::Side(id.clone())].as_slice(), None)
        );
        app.close_view(0);
        rest(&mut app, LARGE);
        assert_eq!((app.column(), app.viewers.tabs.len()), (Some(id.as_str()), 0));
        app.float_side(&id);
        rest(&mut app, LARGE);
        app.show_beside(&id);
        rest(&mut app, LARGE);
        assert_eq!(app.column(), Some(id.as_str()));
    }

    #[test]
    fn the_newest_has_the_place_and_the_others_stay_within_reach() {
        let (mut app, mut wire) = window(LARGE);
        let one = start(&mut app, &mut wire, LARGE);
        write(&mut app, LARGE, "one");
        let two = start(&mut app, &mut wire, LARGE);
        assert_eq!((app.column(), app.viewers.beside.len()), (Some(two.as_str()), 2));
        // Its name in the head opens the list, in which the other one is the second.
        let head = pos2(LARGE.x - app.column_width + 20.0, crate::app::BAR + 18.0);
        drag(&mut app, LARGE, head, head);
        assert!(egui::Popup::is_any_open(&app.ctx));
        drag(&mut app, LARGE, head + vec2(20.0, 62.0), head + vec2(20.0, 62.0));
        assert_eq!(app.column(), Some(one.as_str()));
        write(&mut app, LARGE, "!");
        assert_eq!(draft(&app, &one), "one!");
        app.open_view(View::Changes);
        rest(&mut app, LARGE);
        assert_eq!(app.floats(), Some(one.as_str()));
        let three = start(&mut app, &mut wire, LARGE);
        assert_eq!((app.floats(), app.viewers.beside.len()), (Some(three.as_str()), 3));
        app.end_side(&three);
        rest(&mut app, LARGE);
        assert_eq!((app.floats(), draft(&app, &one)), (Some(one.as_str()), "one!"));
        // One that the person floated makes room for a newer one, and is in the list then.
        app.close_views();
        rest(&mut app, LARGE);
        app.float_side(&one);
        rest(&mut app, LARGE);
        assert_eq!((app.floats(), app.column()), (Some(one.as_str()), Some(two.as_str())));
        app.open_view(View::Changes);
        rest(&mut app, LARGE);
        assert_eq!((app.floats(), app.viewers.tabs.len()), (Some(one.as_str()), 2), "a tab until the view closes");
        app.close_views();
        rest(&mut app, LARGE);
        assert_eq!((app.column(), app.viewers.tabs.len()), (Some(two.as_str()), 1), "also when they are hidden");
        // Put aside it is out of sight, so the panel is for the other one.
        app.put_float_aside(&app.ctx.clone());
        app.open_view(View::Changes);
        rest(&mut app, LARGE);
        assert_eq!((app.floats(), app.viewers.beside.len()), (Some(two.as_str()), 2));
        assert!(!app.stored.floating.aside);
        let four = start(&mut app, &mut wire, LARGE);
        assert_eq!(app.floats(), Some(four.as_str()));
        assert_eq!(app.viewers.beside, [one, two, four]);
    }

    #[test]
    fn without_room_it_has_the_place_of_the_chat_until_alt_c() {
        let size = crate::zoom::SMALLEST;
        let (mut app, mut wire) = window(size);
        let id = start(&mut app, &mut wire, size);
        assert!(app.is_narrow() && app.views_cover_chat() && app.column_width == size.x);
        write(&mut app, size, "side");
        press(&mut app, size, Key::C, Modifiers::ALT);
        write(&mut app, size, "main");
        assert!(!app.views_cover_chat() && app.has_hidden_column());
        assert_eq!((draft(&app, &id), app.stored.draft("a")), ("side", "main"));
        // In a larger window both are there, and the next one that is asked for is seen.
        rest(&mut app, LARGE);
        assert_eq!(app.column(), Some(id.as_str()));
        rest(&mut app, size);
        assert!(app.views_cover_chat());
        // Over a view it floats here too, and Alt+C still brings the main chat.
        app.open_view(View::Changes);
        rest(&mut app, size);
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        assert!(screen.contains_rect(app.float.place.unwrap()));
        press(&mut app, size, Key::C, Modifiers::ALT);
        assert!(!app.views_cover_chat() && app.float.place.is_none());
    }

    #[test]
    fn closing_opening_again_and_deleting() {
        let (mut app, mut wire) = window(LARGE);
        let id = start(&mut app, &mut wire, LARGE);
        write(&mut app, LARGE, "words");
        press(&mut app, LARGE, Key::W, Modifiers::CTRL);
        assert!(app.column().is_none() && !wire.has_asked("orchestration.dispatchCommand", "thread.delete"));
        press(&mut app, LARGE, Key::T, Modifiers::CTRL | Modifiers::SHIFT);
        assert_eq!((app.column(), draft(&app, &id)), (Some(id.as_str()), "words"));
        // One in which nothing was written is deleted, and there is nothing to open again.
        let empty = start(&mut app, &mut wire, LARGE);
        app.sides.get_mut(&empty).unwrap().conversation.loaded = true;
        app.end_side(&empty);
        rest(&mut app, LARGE);
        let (_, asked) = wire.command();
        assert_eq!((asked["type"].as_str(), asked["threadId"].as_str()), (Some("thread.delete"), Some(empty.as_str())));
        assert!(app.viewers.closed.is_empty() && app.column() == Some(id.as_str()));
        // Deleted on another device.
        app.shell.threads.remove(&id);
        rest(&mut app, LARGE);
        assert!(app.column().is_none() && app.viewers.beside.is_empty());
    }

    #[test]
    fn it_stands_there_again_after_another_thread_and_a_restart() {
        let (mut app, mut wire) = window(LARGE);
        let id = start(&mut app, &mut wire, LARGE);
        write(&mut app, LARGE, "words");
        app.go_to_thread("b");
        rest(&mut app, LARGE);
        assert!(app.column().is_none() && app.floats().is_none());
        app.go_to_thread("a");
        rest(&mut app, LARGE);
        assert_eq!((app.column(), draft(&app, &id)), (Some(id.as_str()), "words"));
        app.note_unsent();
        let written = serde_json::to_string(&app.stored).unwrap();
        let (mut again, _wire) = window(LARGE);
        again.stored = serde_json::from_str(&written).unwrap();
        hear_of(&mut again, &id);
        again.go_to_thread("b");
        again.go_to_thread("a");
        rest(&mut again, LARGE);
        assert_eq!((again.column(), draft(&again, &id)), (Some(id.as_str()), "words"));
        // An earlier version kept it as a view.
        again.stored.beside.clear();
        again.stored.views.insert("b".into(), (vec![View::Side(id.clone())], 0));
        again.go_to_thread("b");
        rest(&mut again, LARGE);
        assert_eq!((again.column(), again.viewers.tabs.len()), (Some(id.as_str()), 0));
    }

    #[test]
    fn a_page_gets_a_hole_for_it() {
        let (mut app, mut wire) = window(LARGE);
        let id = start(&mut app, &mut wire, LARGE);
        let tab = app.open_page_tab("https://example.com/", "default");
        app.float_side(&id);
        app.stored.floating.corner = [600.0, 120.0];
        rest(&mut app, LARGE);
        let page = app.browser.page(&tab).unwrap();
        let place = app.float.place.unwrap();
        let hole = webview::Hole { area: crate::covers::in_pixels(place, 1.0), radius: 12 };
        let holes = webview::page(page).unwrap().place.holes;
        assert!(holes.contains(&hole), "{holes:?} without {hole:?}");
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
