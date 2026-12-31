//! What gives way when the window is small. First the thread list: it then lies over the chat, and only while it is
//! asked for. When the chat and the views beside it have too little room even so, the views take all of it, and the chat
//! comes back when they are put away.

use crate::app::{App, FOOTER, SIDEBAR};
use eframe::egui::{self, Context, Id, Order, Rect, Sense, Ui, Vec2, pos2, vec2};

pub const LIST: &str = "thread list over";
/// The least width of the chat, alone or beside views.
pub const CHAT: f32 = 280.0;
/// The least width of views beside the chat.
pub const VIEWS: f32 = 300.0;

#[derive(Default)]
pub struct Room {
    /// The width of the window, or nothing before the first picture.
    width: Option<f32>,
    /// The thread list lies over the chat.
    list: bool,
}

impl App {
    /// Said at the begin of each picture.
    pub fn measure_room(&mut self, width: f32) {
        self.small.width = Some(width);
        self.small.list &= !self.list_fits();
        self.viewers.chat_first &= self.is_narrow();
    }

    /// Whether the thread list has room beside the rest.
    fn list_fits(&self) -> bool {
        let browser = usize::from(self.browser_shown());
        let middle = usize::from((self.viewers.shown() && !self.choosing) || self.column().is_some());
        let needs = SIDEBAR + CHAT + 20.0 + (browser + middle) as f32 * VIEWS;
        self.small.width.is_none_or(|width| width >= needs)
    }

    /// The thread list stands beside the chat.
    pub fn has_list(&self) -> bool {
        self.list_fits() && !self.stored.sidebar_hidden
    }

    /// The thread list lies over the chat: it was asked for, or Ctrl+Tab goes through it.
    pub fn has_list_over(&self) -> bool {
        self.small.list || (self.switcher.is_some() && !self.has_list())
    }

    /// The thread list is on the screen, beside the chat or over it.
    pub fn sees_list(&self) -> bool {
        self.has_list() || self.has_list_over()
    }

    pub fn toggle_list(&mut self) {
        if self.list_fits() {
            self.stored.sidebar_hidden = !self.stored.sidebar_hidden;
        } else {
            self.small.list = !self.small.list;
        }
    }

    pub fn show_list(&mut self) {
        if self.list_fits() {
            self.stored.sidebar_hidden = false;
        } else {
            self.small.list = true;
        }
    }

    /// Takes the list away where it lies over the chat. Gives whether it did.
    pub fn leave_list(&mut self) -> bool {
        std::mem::take(&mut self.small.list)
    }

    /// The window has no room for the chat beside the views.
    pub fn is_narrow(&self) -> bool {
        // The thread list gives way before, so it never takes room from both.
        self.small.width.is_some_and(|width| width < CHAT + VIEWS)
    }

    /// The views, the browser or a side chat stand where the main chat would be.
    pub fn views_cover_chat(&self) -> bool {
        let views = self.viewers.shown() && (self.viewers.full || self.is_narrow());
        let browser = self.browser_shown() && (self.browser.full || self.is_narrow());
        views || browser || (self.column().is_some() && self.is_narrow())
    }

    /// Brings the chat back beside the views, or in their place where both have no room. Their tabs stay.
    pub fn uncover_chat(&mut self) {
        self.viewers.chat_first = self.is_narrow();
        if self.viewers.shown() && self.is_narrow() {
            // What was being written there, such as a comment on a line, waits as it is.
            self.save_edits();
            self.viewers.put_away();
            self.area = crate::log::Area::Chat;
        }
        if self.browser_shown() && self.is_narrow() {
            self.browser.open = false;
            self.area = crate::log::Area::Chat;
        }
        self.viewers.full = false;
        self.browser.full = false;
    }

    pub fn toggle_full_views(&mut self) {
        if self.views_cover_chat() {
            self.uncover_chat();
        } else if self.browser_shown() && (self.area == crate::log::Area::Browser || !self.viewers.shown()) {
            self.browser.full = true;
            self.viewers.full = false;
        } else if self.viewers.shown() {
            self.viewers.full = true;
            self.browser.full = false;
        }
    }

    /// The thread list over the chat. A press beside it takes it away.
    pub fn list_over_chat(&mut self, ui: &Ui, place: Rect) {
        if !self.has_list_over() {
            return;
        }
        let area = egui::Area::new(Id::unique(LIST)).order(Order::Middle).fixed_pos(place.min);
        area.constrain(false).movable(false).fade_in(false).sense(Sense::CLICK).show(ui.ctx(), |ui| {
            ui.set_clip_rect(place);
            ui.allocate_rect(place, Sense::hover());
            self.sidebar(ui, place);
        });
        if self.presses_beside(ui.ctx(), place) {
            self.small.list = false;
        }
    }

    fn presses_beside(&self, ctx: &Context, place: Rect) -> bool {
        let below = pos2(ctx.content_rect().right(), ctx.content_rect().bottom() - FOOTER);
        let beside = Rect::from_min_max(pos2(place.right(), place.top()), below);
        let menu = egui::Popup::is_any_open(ctx) || self.is_covered(ctx);
        !menu
            && ctx.input(|input| {
                input.pointer.any_pressed() && input.pointer.interact_pos().is_some_and(|at| beside.contains(at))
            })
    }

    /// Whether the mouse is on the list that lies over the chat.
    pub fn is_over_list(&self, at: egui::Pos2, place: Rect) -> bool {
        self.has_list_over() && place.contains(at)
    }
}

/// How wide a list or a dialog is that would be `usual` wide with enough room.
pub fn width(ctx: &Context, usual: f32) -> f32 {
    usual.min(ctx.content_rect().width() - 32.0)
}

/// Where the lists in the upper middle begin, such as the command palette. They grow down from there.
pub fn list_top(ctx: &Context) -> f32 {
    ((ctx.content_rect().height() - 420.0) / 2.0 - 15.0).max(8.0)
}

/// How high the rows of such a list can be, when `around` is what stands over and below them.
pub fn list_height(ctx: &Context, usual: f32, around: f32) -> f32 {
    usual.min(ctx.content_rect().height() - list_top(ctx) - around - 12.0).max(60.0)
}

/// A dialog of this size. In a window that is not as high, it scrolls.
pub fn dialog<R>(ui: &mut Ui, size: Vec2, add: impl FnOnce(&mut Ui, Rect) -> R) -> R {
    let most = ui.ctx().content_rect().height() - 24.0;
    let (seen, _) = ui.allocate_exact_size(vec2(size.x, size.y.min(most)), Sense::hover());
    if size.y <= most {
        return add(ui, seen);
    }
    let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(seen));
    let scroll = egui::ScrollArea::vertical().id_salt("dialog").auto_shrink(false);
    let shown = scroll.show(&mut inside, |ui| {
        let (whole, _) = ui.allocate_exact_size(size, Sense::hover());
        add(ui, whole)
    });
    shown.inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;
    use crate::viewers::View;
    use eframe::egui::{Event, Key, Modifiers, PointerButton, RawInput};

    fn draw(app: &mut App, size: Vec2, events: Vec<Event>) {
        let ctx = app.ctx.clone();
        let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), size));
        ctx.run_ui(RawInput { screen_rect, events, ..RawInput::default() }, |ui| app.window(ui)).textures_delta.clear();
    }

    fn window(size: Vec2) -> App {
        let (mut app, _wire) = fake::window();
        crate::theme::install(&app.ctx);
        (0..3).for_each(|_| draw(&mut app, size, vec![]));
        app
    }

    fn click(app: &mut App, size: Vec2, pos: egui::Pos2) {
        let button =
            |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        draw(app, size, vec![Event::PointerMoved(pos), button(true)]);
        draw(app, size, vec![button(false)]);
        draw(app, size, vec![]);
    }

    #[test]
    fn the_list_gives_way_first_and_then_the_chat() {
        for (width, list, chat) in
            [(1000.0, true, true), (800.0, false, true), (640.0, false, true), (480.0, false, false)]
        {
            let size = vec2(width, 480.0);
            let mut app = window(size);
            assert_eq!(app.has_list(), width > 600.0, "alone at {width}");
            app.open_view(View::Files);
            draw(&mut app, size, vec![]);
            assert_eq!((app.has_list(), !app.views_cover_chat()), (list, chat), "with views at {width}");
            // Its tabs stay when the chat comes back, and what the person chose for large windows too.
            app.uncover_chat();
            draw(&mut app, size, vec![]);
            assert!(!app.views_cover_chat() && !app.viewers.tabs.is_empty() && !app.stored.sidebar_hidden);
            draw(&mut app, vec2(1440.0, 900.0), vec![]);
            assert!(app.has_list());
        }
    }

    #[test]
    fn a_list_over_the_chat_goes_with_a_click_beside_it_a_thread_and_escape() {
        let size = crate::zoom::SMALLEST;
        let mut app = window(size);
        assert!(!app.sees_list());
        let open = |app: &mut App| {
            app.toggle_list();
            draw(app, size, vec![]);
            assert!(app.sees_list() && !app.has_list() && !app.stored.sidebar_hidden);
        };
        open(&mut app);
        click(&mut app, size, pos2(100.0, 60.0));
        assert!(app.sees_list(), "a click in it");
        click(&mut app, size, pos2(400.0, 100.0));
        assert!(!app.sees_list(), "a click beside it");
        open(&mut app);
        app.show_thread("b");
        assert!(!app.sees_list(), "another thread");
        open(&mut app);
        let escape = |pressed| Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        app.search = Default::default();
        draw(&mut app, size, vec![escape(true)]);
        assert!(!app.sees_list(), "Escape");
        open(&mut app);
        draw(&mut app, vec2(1000.0, 700.0), vec![]);
        draw(&mut app, size, vec![]);
        assert!(!app.sees_list(), "a larger window");
    }

    #[test]
    fn what_asks_in_the_middle_of_a_small_window_stays_in_it() {
        for size in [crate::zoom::SMALLEST, vec2(533.0, 400.0), vec2(640.0, 480.0)] {
            let mut app = window(size);
            let screen = Rect::from_min_size(pos2(0.0, 0.0), size);
            type Opens = (&'static str, fn(&mut App));
            let opens: [Opens; 5] = [
                ("palette", |app| app.open_palette()),
                ("palette", |app| app.open_contents(false)),
                ("file picker", |app| app.open_file_picker()),
                ("idea", |app| app.open_idea_box()),
                ("new project", |app| app.open_add_project()),
            ];
            for (name, open) in opens {
                open(&mut app);
                (0..3).for_each(|_| draw(&mut app, size, vec![]));
                let place = app.ctx.memory(|memory| memory.area_rect(Id::unique(name))).expect(name);
                assert!(screen.contains_rect(place), "{name} at {size}: {place}");
                (app.palette.open, app.palette.contents, app.idea.open) = (false, None, false);
                (app.file_picker, app.new_project) = Default::default();
                (0..2).for_each(|_| draw(&mut app, size, vec![]));
            }
        }
    }
}
