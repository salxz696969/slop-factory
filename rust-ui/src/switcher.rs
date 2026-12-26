//! The list of threads while Ctrl+Tab is held, as `components/recentThreads` of the web app: the last visited first, and
//! letting go of Ctrl opens the marked one.

use crate::app::App;
use crate::bar::square;
use crate::clock;
use crate::model::{Group, Status};
use crate::palette::{SCRIM, key_cap, sheet_frame};
use crate::room;
use crate::theme::{self, MUTED, TEXT, icons, sm, tint, xs};
use eframe::egui::{self, Event, Key, Rect, Sense, Ui, pos2, vec2};

/// So many threads of a group are in the list.
const MOST: usize = 30;
const ROW: f32 = 48.0;

pub struct Switcher {
    threads: Vec<String>,
    marked: usize,
    /// The first one is on the screen already.
    on_first: bool,
    heading: &'static str,
    moved: bool,
    /// Opened by a key in a web page. The window gets the keyboard from it a little later.
    from_page_at: Option<i64>,
}

/// So long the window may need to get the keyboard from a page.
const TO_WINDOW: i64 = 500;

#[derive(Debug, PartialEq)]
enum Held {
    Stay,
    Open,
    Close,
}

/// What becomes of the list, by the keyboard of the window and Ctrl. `waited` is the time since a key in a page opened it.
fn after(focused: bool, ctrl: bool, waited: Option<i64>) -> Held {
    match (focused, ctrl) {
        (true, true) => Held::Stay,
        (true, false) => Held::Open,
        // Ctrl can be let go over another window.
        (false, _) if waited.is_none_or(|waited| waited > TO_WINDOW) => Held::Close,
        (false, _) => Held::Stay,
    }
}

/// The threads in the order in which they were visited last, and those that were not at the end.
fn order(visits: &[String], group: &[String]) -> Vec<String> {
    let visited = visits.iter().filter(|thread| group.contains(thread));
    let others = group.iter().filter(|thread| !visits.contains(thread));
    visited.chain(others).take(MOST).cloned().collect()
}

impl App {
    /// Notes that this thread came to the screen.
    pub fn note_thread(&mut self, thread: &str) {
        self.recent.retain(|known| known != thread);
        self.recent.insert(0, thread.to_owned());
        self.recent.truncate(200);
    }

    /// Opens the list, or goes on in it. Gives whether there is another thread.
    pub fn switch_threads(&mut self, ui: &Ui, back: bool) -> bool {
        if let Some(list) = &mut self.switcher {
            let count = list.threads.len();
            list.marked = (list.marked + if back { count - 1 } else { 1 }) % count;
            list.moved = true;
            return true;
        }
        let Some(project) = self.project_id() else { return false };
        let ids = |group| self.shell.in_group(&project, group).iter().map(|it| it.id.clone()).collect::<Vec<_>>();
        let group = self.open_thread().map_or(Group::Done, |thread| thread.group());
        let own = ids(group);
        // With nowhere to go in the group, the threads of all groups are there.
        let inside = own.iter().any(|thread| Some(thread) != self.open.as_ref());
        let all = if inside { own } else { Group::ALL.into_iter().flat_map(ids).collect() };
        let threads = order(&self.recent, &all);
        let on_first = threads.first().is_some_and(|first| Some(first) == self.open.as_ref());
        if threads.len() < if on_first { 2 } else { 1 } {
            return false;
        }
        let marked = match (on_first, back) {
            (false, _) => 0,
            (true, false) => 1,
            (true, true) => threads.len() - 1,
        };
        let heading = if inside { group.name() } else { "Recent threads" };
        let from_page_at = self.key_came_from_page().then_some(self.now);
        self.switcher = Some(Switcher { threads, marked, on_first, heading, moved: true, from_page_at });
        ui.ctx().request_repaint();
        true
    }

    /// Before anything else listens to the keys, because all of them belong to the list while it is open.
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
        self.choose_thread(&list, list.marked);
    }

    fn choose_thread(&mut self, list: &Switcher, place: usize) {
        if let Some(thread) = list.threads.get(place).filter(|_| place > 0 || !list.on_first) {
            self.show_thread(thread);
        }
    }

    pub fn switcher_window(&mut self, ui: &mut Ui) {
        let Some(mut list) = self.switcher.take() else { return };
        list.threads.retain(|thread| self.shell.threads.contains_key(thread));
        if list.marked >= list.threads.len() {
            return;
        }
        let window = ui.ctx().content_rect();
        let rows = list.threads.len() as f32 * ROW;
        let sheet = room::width(ui.ctx(), 574.0);
        let height = room::list_height(ui.ctx(), rows.min(window.height() * 0.6), 84.0);
        let top = room::list_top(ui.ctx());
        let area =
            egui::Modal::default_area(egui::Id::unique("switcher")).anchor(egui::Align2::CENTER_TOP, vec2(0.0, top));
        let modal = egui::Modal::new(egui::Id::unique("switcher")).frame(sheet_frame(12)).area(area);
        let moved = std::mem::take(&mut list.moved);
        let mut chosen = None;
        let shown = modal.backdrop_color(SCRIM).show(ui.ctx(), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(sheet, 36.0 + height + 48.0), Sense::hover());
            let painter = ui.painter().clone();
            xs(MUTED).weight(500.0).at(&painter, rect.min + vec2(16.0, 14.0), list.heading);
            let place = Rect::from_min_size(rect.min + vec2(8.0, 36.0), vec2(sheet - 16.0, height));
            let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(place));
            egui::ScrollArea::vertical().id_salt("switcher").auto_shrink(false).show(&mut inside, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (place, thread) in list.threads.iter().enumerate() {
                    let (row, response) = ui.allocate_exact_size(vec2(sheet - 16.0, ROW), Sense::click());
                    if place == list.marked {
                        theme::row(ui.painter(), row, 8.0, true);
                        if moved {
                            ui.scroll_to_rect(row, None);
                        }
                    }
                    if ui.is_rect_visible(row) {
                        self.switcher_row(ui, row, thread, place == 0 && list.on_first, place == list.marked);
                    }
                    if response.clicked() {
                        chosen = Some(place);
                    }
                }
            });
            let foot = rect.bottom() - 40.0;
            theme::rule(&painter, rect.left(), rect.right(), foot, theme::BORDER);
            let mut x = rect.left() + 16.0;
            for (key, words) in [("Ctrl", "Release to open"), ("Esc", "Cancel")] {
                x = key_cap(ui, pos2(x, foot + 10.0), key, TEXT) + 4.0;
                x += sm(MUTED).weight(500.0).at(&painter, pos2(x, foot + 10.0), words) + 12.0;
            }
        });
        match chosen {
            Some(place) => self.choose_thread(&list, place),
            None if shown.backdrop_response.clicked() => {}
            None => self.switcher = Some(list),
        }
    }

    fn switcher_row(&self, ui: &Ui, row: Rect, id: &str, current: bool, lit: bool) {
        let Some(thread) = self.shell.threads.get(id) else { return };
        let painter = ui.painter();
        let mark = square(row.left() + 8.0, row.center().y - 8.0, 16.0);
        self.project_icon_in(ui, mark, &thread.project_id, theme::row_icon(lit));
        let small = theme::row_small(lit);
        let (words, color) = match thread.status() {
            Status::Approval => ("Approval".to_owned(), TEXT),
            Status::Input => ("Input".to_owned(), TEXT),
            Status::Action => ("Action".to_owned(), TEXT),
            Status::Request => ("Request".to_owned(), TEXT),
            Status::Failed => ("Failed".to_owned(), theme::ERROR_TEXT),
            Status::Limited => ("Limited".to_owned(), theme::WARNING_TEXT),
            Status::Waiting => ("Waiting".to_owned(), small),
            Status::Preparing => ("Preparing".to_owned(), theme::INFO_TEXT),
            Status::Working => ("Working".to_owned(), theme::INFO_TEXT),
            Status::Ready if current => ("Current".to_owned(), small),
            Status::Ready => (clock::ago(thread.active_at(), self.now), small),
        };
        let words = xs(color).lay(painter, &words, 120.0);
        let end = row.right() - 8.0 - words.size().x;
        painter.galley(pos2(end, row.top() + 8.0), words, color);
        let left = row.left() + 34.0;
        sm(TEXT).weight(500.0).within(painter, pos2(left, row.top() + 6.0), &thread.title, end - left - 8.0);
        let project = self.project_name(&thread.project_id);
        let line = row.top() + 26.0;
        let mut x = left + xs(MUTED).within(painter, pos2(left, line), &project, 200.0) + 6.0;
        if !self.config.machine.is_empty() {
            x += xs(MUTED).at(painter, pos2(x, line), "·") + 6.0;
            icons::SERVER.at(painter, pos2(x, line + 1.0), 14.0, tint(MUTED, 0.7));
            xs(MUTED).within(painter, pos2(x + 20.0, line), &self.config.machine, 200.0);
        }
        self.provider_mark(painter, pos2(row.right() - 16.0, line + 8.0), 14.0, &thread.provider_instance_id, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;
    use eframe::egui::Modifiers;

    fn draw(app: &mut App, mut events: Vec<Event>, modifiers: Modifiers) {
        events.insert(0, Event::ModifiersChanged(modifiers));
        let ctx = app.ctx.clone();
        let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0)));
        let input = egui::RawInput { screen_rect, events, focused: true, ..Default::default() };
        ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
    }

    fn tab(app: &mut App, modifiers: Modifiers) {
        let key = Event::Key { key: Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers };
        draw(app, vec![key], modifiers);
    }

    fn window() -> (App, fake::Wire) {
        let (mut app, wire) = fake::window();
        crate::theme::install(&app.ctx);
        // A third thread in the first project.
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
    fn the_list_waits_for_the_keyboard_only_after_a_key_in_a_page() {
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
        assert_eq!((app.open.as_deref(), app.switcher.is_some()), (Some("a"), true), "nothing opens while it is held");
        draw(&mut app, Vec::new(), Modifiers::NONE);
        assert_eq!((app.open.as_deref(), app.switcher.is_some()), (Some("b"), false));
        // And back again.
        tab(&mut app, Modifiers::CTRL);
        draw(&mut app, Vec::new(), Modifiers::NONE);
        assert_eq!(app.open.as_deref(), Some("a"));
        // Two steps go to the one before that, and with Shift the other way around.
        tab(&mut app, Modifiers::CTRL);
        tab(&mut app, Modifiers::CTRL);
        draw(&mut app, Vec::new(), Modifiers::NONE);
        assert_eq!(app.open.as_deref(), Some("d"));
        tab(&mut app, Modifiers::CTRL | Modifiers::SHIFT);
        draw(&mut app, Vec::new(), Modifiers::NONE);
        assert_eq!(app.open.as_deref(), Some("b"));
    }

    #[test]
    fn escape_and_other_keys_change_nothing_behind_the_list() {
        let (mut app, _wire) = window();
        tab(&mut app, Modifiers::CTRL);
        draw(&mut app, vec![Event::Text("x".into())], Modifiers::CTRL);
        let escape = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL,
        };
        draw(&mut app, vec![escape], Modifiers::CTRL);
        draw(&mut app, Vec::new(), Modifiers::NONE);
        assert_eq!((app.open.as_deref(), app.stored.draft("a")), (Some("a"), ""));
        // The message box has the keyboard again.
        draw(&mut app, vec![Event::Text("y".into())], Modifiers::NONE);
        assert_eq!(app.stored.draft("a"), "y");
    }

    #[test]
    fn what_was_visited_comes_first() {
        let all = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
        assert_eq!(order(&all(&["x", "c", "a"]), &all(&["a", "b", "c"])), all(&["c", "a", "b"]));
        let (mut app, _wire) = fake::window();
        crate::theme::install(&app.ctx);
        app.show_thread("c");
        draw(&mut app, Vec::new(), Modifiers::NONE);
        app.stored.active = Some("q".into());
        // The only thread of its project has no other to go to.
        tab(&mut app, Modifiers::CTRL);
        assert!(app.switcher.is_none());
    }
}
