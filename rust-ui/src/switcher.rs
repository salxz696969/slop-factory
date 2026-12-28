//! Ctrl+Tab goes through the thread list: while Ctrl is held the row looks as under the mouse, and letting go opens its
//! thread. First comes the thread that was open before, then all of the list from the top.

use crate::app::App;
use crate::model::{Group, Thread};
use eframe::egui::{Event, Key, Ui};

pub struct Switcher {
    threads: Vec<String>,
    marked: usize,
    /// The list has not scrolled to the row yet.
    moved: bool,
    /// Begun by a key in a web page. The window gets the keyboard from it a little later.
    from_page_at: Option<i64>,
}

impl Switcher {
    pub fn marked(&self) -> Option<&str> {
        self.threads.get(self.marked).map(String::as_str)
    }

    /// Whether the list has to scroll to this row now.
    pub fn goes_to(&mut self, thread: &str) -> bool {
        self.marked() == Some(thread) && std::mem::take(&mut self.moved)
    }

    fn step(&mut self, back: bool) {
        let count = self.threads.len();
        self.marked = (self.marked + if back { count - 1 } else { 1 }) % count;
        self.moved = true;
    }
}

/// So long the window may need to get the keyboard from a page.
const TO_WINDOW: i64 = 500;

#[derive(Debug, PartialEq)]
enum Held {
    Stay,
    Open,
    Close,
}

/// What becomes of it, by the keyboard of the window and Ctrl. `waited` is the time since a key in a page began it.
fn after(focused: bool, ctrl: bool, waited: Option<i64>) -> Held {
    match (focused, ctrl) {
        (true, true) => Held::Stay,
        (true, false) => Held::Open,
        // Ctrl can be let go over another window.
        (false, _) if waited.is_none_or(|waited| waited > TO_WINDOW) => Held::Close,
        (false, _) => Held::Stay,
    }
}

impl App {
    /// Notes that this thread came to the screen.
    pub fn note_thread(&mut self, thread: &str) {
        self.recent.retain(|known| known != thread);
        self.recent.insert(0, thread.to_owned());
        self.recent.truncate(200);
    }

    /// Where Ctrl+Tab goes, without the open thread. Groups that the person closed are left out, and so is Archive, but
    /// not when the thread before is there: a look is enough to move it.
    pub fn threads_to_switch(&self, project: &str) -> Vec<String> {
        let is_open = |id: &String| Some(id) == self.open.as_ref();
        let is_here = |id: &&String| {
            let known = self.shell.threads.get(*id);
            known.is_some_and(|thread| thread.project_id == project && thread.is_listed())
        };
        let last = self.recent.iter().filter(is_here).find(|id| !is_open(id)).cloned();
        let shown = [Group::Done, Group::Input, Group::Working]
            .into_iter()
            .filter(|group| !self.is_group_closed(project, *group));
        let ids = |threads: Vec<&Thread>| threads.into_iter().map(|it| it.id.clone()).collect::<Vec<_>>();
        let list = shown.flat_map(|group| ids(self.shell.in_group(project, group)));
        let rest: Vec<String> = list.filter(|id| !is_open(id) && Some(id) != last.as_ref()).collect();
        last.into_iter().chain(rest).collect()
    }

    /// Marks the first thread, or the next one. Gives whether there is another thread.
    pub fn switch_threads(&mut self, ui: &Ui, back: bool) -> bool {
        ui.ctx().request_repaint();
        if let Some(list) = &mut self.switcher {
            list.step(back);
            return true;
        }
        let Some(project) = self.project_id() else { return false };
        let threads = self.threads_to_switch(&project);
        if threads.is_empty() {
            return false;
        }
        // The rows are not there while the list shows what was searched for.
        self.search = Default::default();
        let marked = if back { threads.len() - 1 } else { 0 };
        let from_page_at = self.key_came_from_page().then_some(self.now);
        self.switcher = Some(Switcher { threads, marked, moved: true, from_page_at });
        true
    }

    /// Before anything else listens to the keys, because all of them belong to this while Ctrl is held.
    pub fn switcher_keys(&mut self, ui: &Ui) {
        if self.switcher.is_none() {
            return;
        }
        let events = ui.input_mut(|input| {
            let is_key = |event: &Event| {
                matches!(event, Event::Key { .. } | Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut)
            };
            let wanted = |event: &&Event| is_key(event) || matches!(event, Event::ModifiersChanged(_));
            let taken: Vec<Event> = input.events.iter().filter(wanted).cloned().collect();
            input.events.retain(|event| !is_key(event));
            taken
        });
        for event in events {
            let (key, modifiers) = match event {
                Event::Key { key, pressed: true, modifiers, .. } => (key, modifiers),
                Event::ModifiersChanged(held) if !held.ctrl => return self.end_switch(),
                _ => continue,
            };
            let command = self.shortcuts.command_of(key, modifiers, &[]);
            match (key, command.as_deref()) {
                (Key::Escape, _) => return self.switcher = None,
                (Key::Enter, _) => return self.end_switch(),
                (_, Some("thread.next")) => drop(self.switch_threads(ui, false)),
                (_, Some("thread.previous")) => drop(self.switch_threads(ui, true)),
                (Key::Tab, _) => drop(self.switch_threads(ui, modifiers.shift)),
                _ => {}
            }
        }
        let (held, focused) = ui.input(|input| (input.modifiers.ctrl, input.focused));
        let Some(list) = &mut self.switcher else { return };
        let waited = list.from_page_at.map(|at| self.now - at);
        if focused {
            list.from_page_at = None;
        }
        match after(focused, held, waited) {
            Held::Stay if !focused => ui.ctx().request_repaint_after(std::time::Duration::from_millis(20)),
            Held::Stay => {}
            Held::Open => self.end_switch(),
            Held::Close => self.switcher = None,
        }
    }

    fn end_switch(&mut self) {
        let Some(list) = self.switcher.take() else { return };
        if let Some(thread) = list.marked().filter(|thread| self.shell.threads.contains_key(*thread)) {
            self.show_thread(thread);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;
    use eframe::egui::{Modifiers, RawInput, Rect, pos2, vec2};

    fn draw(app: &mut App, mut events: Vec<Event>, modifiers: Modifiers) {
        events.insert(0, Event::ModifiersChanged(modifiers));
        let ctx = app.ctx.clone();
        let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0)));
        let input = RawInput { screen_rect, events, focused: true, ..Default::default() };
        ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
    }

    fn press(app: &mut App, key: Key, modifiers: Modifiers) {
        let key = Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        draw(app, vec![key], modifiers);
    }

    fn tab(app: &mut App, modifiers: Modifiers) {
        press(app, Key::Tab, modifiers);
    }

    fn marked(app: &App) -> Option<&str> {
        app.switcher.as_ref().and_then(Switcher::marked)
    }

    /// The first project has the threads `a`, `b` and `d`, and `a` is open.
    fn window() -> (App, fake::Wire) {
        let (mut app, wire) = fake::window();
        crate::theme::install(&app.ctx);
        let mut third = app.shell.threads["a"].clone();
        third.id = "d".into();
        app.shell.threads.insert("d".into(), third);
        // Only threads that did something are in the list.
        app.shell.threads.values_mut().for_each(|thread| thread.latest_run_id = Some("r".into()));
        for thread in ["d", "b", "a"] {
            app.show_thread(thread);
        }
        draw(&mut app, Vec::new(), Modifiers::NONE);
        (app, wire)
    }

    #[test]
    fn it_waits_for_the_keyboard_only_after_a_key_in_a_page() {
        assert_eq!(after(true, true, None), Held::Stay);
        assert_eq!(after(true, false, Some(10)), Held::Open);
        assert_eq!(after(false, true, None), Held::Close);
        assert_eq!(after(false, false, Some(100)), Held::Stay);
        assert_eq!(after(false, false, Some(TO_WINDOW + 1)), Held::Close);
    }

    #[test]
    fn letting_go_opens_the_thread_that_was_open_before() {
        let (mut app, _wire) = window();
        tab(&mut app, Modifiers::CTRL);
        assert_eq!((app.open.as_deref(), marked(&app)), (Some("a"), Some("b")), "nothing opens while it is held");
        draw(&mut app, Vec::new(), Modifiers::NONE);
        assert_eq!((app.open.as_deref(), app.switcher.is_some()), (Some("b"), false));
        // And back again.
        tab(&mut app, Modifiers::CTRL);
        draw(&mut app, Vec::new(), Modifiers::NONE);
        assert_eq!(app.open.as_deref(), Some("a"));
    }

    #[test]
    fn after_the_last_one_it_goes_down_the_list_and_around() {
        let (mut app, _wire) = window();
        let model = app.shell.threads["a"].clone();
        for (id, status) in [("w", "running"), ("i", "interrupted"), ("e", "")] {
            let thread = Thread { id: id.into(), status: status.into(), ..model.clone() };
            app.shell.threads.insert(id.into(), thread);
        }
        // The one before is at work now. It comes first and not a second time.
        app.shell.threads.get_mut("b").unwrap().status = "running".into();
        let mut seen = Vec::new();
        for _ in 0..6 {
            tab(&mut app, Modifiers::CTRL);
            seen.push(marked(&app).unwrap().to_owned());
        }
        assert_eq!(seen, ["b", "d", "e", "i", "w", "b"]);
        tab(&mut app, Modifiers::CTRL | Modifiers::SHIFT);
        assert_eq!(marked(&app), Some("w"));
        press(&mut app, Key::Escape, Modifiers::CTRL);
        // With Shift it begins at the end, and a closed group is left out.
        app.stored.collapsed.insert("Working".into());
        tab(&mut app, Modifiers::CTRL | Modifiers::SHIFT);
        assert_eq!(marked(&app), Some("i"));
        draw(&mut app, Vec::new(), Modifiers::NONE);
        assert_eq!(app.open.as_deref(), Some("i"));
    }

    #[test]
    fn a_hidden_list_shows_while_ctrl_is_held() {
        let (mut app, _wire) = window();
        app.stored.sidebar_hidden = true;
        draw(&mut app, Vec::new(), Modifiers::NONE);
        assert!(!app.sees_list());
        tab(&mut app, Modifiers::CTRL);
        assert!(app.sees_list() && !app.has_list());
        press(&mut app, Key::Escape, Modifiers::CTRL);
        draw(&mut app, Vec::new(), Modifiers::NONE);
        assert_eq!((app.sees_list(), app.stored.sidebar_hidden, app.open.as_deref()), (false, true, Some("a")));
    }

    #[test]
    fn escape_and_other_keys_change_nothing_behind_it() {
        let (mut app, _wire) = window();
        tab(&mut app, Modifiers::CTRL);
        draw(&mut app, vec![Event::Text("x".into())], Modifiers::CTRL);
        press(&mut app, Key::Escape, Modifiers::CTRL);
        draw(&mut app, Vec::new(), Modifiers::NONE);
        assert_eq!((app.open.as_deref(), app.stored.draft("a")), (Some("a"), ""));
        // The message box has the keyboard again.
        draw(&mut app, vec![Event::Text("y".into())], Modifiers::NONE);
        assert_eq!(app.stored.draft("a"), "y");
    }

    #[test]
    fn the_only_thread_of_a_project_has_no_other_to_go_to() {
        let (mut app, _wire) = fake::window();
        crate::theme::install(&app.ctx);
        app.show_thread("c");
        app.stored.active = Some("q".into());
        draw(&mut app, Vec::new(), Modifiers::NONE);
        tab(&mut app, Modifiers::CTRL);
        assert!(app.switcher.is_none());
    }

    #[test]
    fn ctrl_tab_stays_within_the_active_project_group_even_when_collapsed() {
        let (mut app, _wire) = window();
        let mut extra = app.shell.threads["c"].clone();
        extra.id = "q2".into();
        app.shell.threads.insert("q2".into(), extra);
        app.stored.collapsed_projects.insert("p".into());
        draw(&mut app, Vec::new(), Modifiers::NONE);
        let mut seen = Vec::new();
        for _ in 0..4 {
            tab(&mut app, Modifiers::CTRL);
            seen.push(marked(&app).unwrap().to_owned());
        }
        assert_eq!(seen, ["b", "d", "b", "d"]);
        assert_eq!(app.stored.active.as_deref(), Some("p"));
        draw(&mut app, Vec::new(), Modifiers::NONE);
        assert_eq!((app.open.as_deref(), app.stored.active.as_deref()), (Some("d"), Some("p")));
    }
}
