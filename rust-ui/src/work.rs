//! What an agent left running in the background: the quiet line in the message box that says so, and the list
//! that it opens over the box.

use crate::app::App;
use crate::clock;
use crate::composer::take_shortcut;
use crate::keyboard::named;
use crate::reader::Hint;
use crate::theme::{self, Icon, icons, tint, xs};
use eframe::egui::{self, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use serde_json::Value;

/// The line needs at least this, for its dot and a number.
pub const LEAST: f32 = 34.0;
const ROW: f32 = 28.0;
/// The list is as far in from the sides of the box as the one of the commands.
const INSET: f32 = 22.0;
const MOST_ROWS: usize = 9;

fn of<'a>(task: &'a Value, field: &str) -> Option<&'a str> {
    task[field].as_str().map(str::trim).filter(|text| !text.is_empty())
}

/// What the agent calls it, or else the first line of its command.
fn name_of(task: &Value) -> &str {
    let command = || of(task, "command").and_then(|command| command.lines().next());
    of(task, "description").or_else(command).unwrap_or(match task["kind"].as_str() {
        Some("subagent") => "A helper agent",
        Some("monitor") => "Watching for changes",
        _ => "Background work",
    })
}

/// What stands beside the name: the command, when the name is another one.
fn more_of(task: &Value) -> &str {
    let command = of(task, "command").and_then(|command| command.lines().next()).unwrap_or_default();
    if command == name_of(task) { "" } else { command }
}

fn icon_of(task: &Value) -> Icon {
    match task["kind"].as_str() {
        Some("command") => icons::TERMINAL,
        Some("monitor") => icons::EYE,
        Some("subagent") => icons::BOT,
        _ => icons::CLOCK,
    }
}

/// The words of the line, the longest first.
fn words_of(tasks: &[Value]) -> [String; 2] {
    let count = tasks.len();
    let long = match tasks {
        [one] => name_of(one).to_owned(),
        _ => format!("{count} running in the background"),
    };
    [long, count.to_string()]
}

impl App {
    /// What runs in the background of the open thread.
    pub fn background_work(&self) -> &[Value] {
        self.open_thread().map_or(&[], |thread| &thread.pending_background_tasks)
    }

    /// The line beside the clip, which opens the list.
    pub fn background_line(&mut self, ui: &mut Ui, room: Rect, (works, settles): (bool, bool)) {
        let tasks = self.background_work().to_vec();
        let id = ui.scope_id().with(("background work", self.draft_key()));
        crate::motion::passing(ui, id, (works, settles), (crate::motion::COLORS, 0.0), |ui, _| {
            let painter = ui.painter().clone();
            let look = xs(theme::muted()).weight(500.0);
            let [long, short] = words_of(&tasks);
            // Of a long name the beginning is enough, but not of the number of them.
            let space = (room.width() - 28.0).min(260.0);
            let whole = look.lay(&painter, &long, 1000.0).size().x;
            let fits = whole <= space || (tasks.len() == 1 && space >= 70.0);
            let words = look.lay(&painter, if fits { &long } else { &short }, space.max(12.0));
            let rect = Rect::from_min_size(room.min, vec2(words.size().x + 28.0, room.height()));
            let response = ui.interact(rect, id.with("line"), Sense::click());
            named(ui, &response, &format!("In the background: {long}"));
            let open = self.composer.lists_work.is_some();
            let near = crate::motion::lit(ui, &response, response.hovered() || open);
            theme::fill(&painter, rect, 8.0, tint(theme::composer_hover(), near));
            painter.circle_filled(pos2(rect.left() + 11.0, rect.center().y), 3.0, theme::success());
            let color = crate::motion::blend(theme::muted(), theme::text(), near);
            let at = pos2(rect.left() + 20.0, rect.center().y - words.size().y / 2.0);
            painter.galley_with_override_text_color(at, words, color);
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).hint("Running in the background");
            if response.clicked() {
                let thread = self.open.clone().filter(|_| !open);
                self.composer.lists_work = thread;
            }
        });
    }

    /// The list of it over the box, where the commands are listed too.
    pub fn background_list(&mut self, ui: &mut Ui, frame: Rect, line: Rect) {
        let Some(thread) = self.composer.lists_work.clone() else { return };
        let tasks = self.background_work().to_vec();
        let other = self.open.as_ref() != Some(&thread) || self.menu.is_open() || self.is_covered(ui.ctx());
        if other || tasks.is_empty() || ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape)) {
            self.composer.lists_work = None;
            return;
        }
        let rows = ((frame.top() - 86.0) / ROW).clamp(2.0, MOST_ROWS as f32) as usize;
        let height = tasks.len().min(rows) as f32 * ROW + 16.0;
        let panel = Rect::from_min_max(frame.min + vec2(INSET, -height), pos2(frame.right() - INSET, frame.top()));
        // A click anywhere else closes it. One on the line does so by itself.
        let pressed = ui.input(|input| input.pointer.any_pressed().then(|| input.pointer.interact_pos()).flatten());
        if pressed.is_some_and(|at| !panel.contains(at) && !line.contains(at)) {
            self.composer.lists_work = None;
            return;
        }
        let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("work list"));
        let mut ui = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(panel));
        ui.set_clip_rect(panel);
        let painter = ui.painter().clone();
        let back = panel.with_max_y(panel.bottom() + 16.0);
        theme::fill(&painter, back, 16.0, theme::popup());
        theme::outline(&painter, back, 16.0, theme::popup_line());
        ui.interact(panel, ui.scope_id().with("panel"), Sense::click());
        let now = clock::now();
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        let mut list = ui.new_child(egui::UiBuilder::new().max_rect(panel.shrink(8.0)));
        list.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().id_salt("work").auto_shrink(false).show(&mut list, |ui| {
            for task in &tasks {
                work_row(ui, task, now);
            }
        });
    }
}

/// One of them: its kind, its name, the command, and for how long it runs.
fn work_row(ui: &mut Ui, task: &Value, now: i64) {
    let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let painter = ui.painter().clone();
    let (name, more) = (name_of(task), more_of(task));
    let time = of(task, "startedAt").and_then(clock::parse).map(|from| clock::running(from, now)).unwrap_or_default();
    named(ui, &response, &format!("{name}, {time}"));
    let lit = response.hovered();
    theme::row(&painter, row, 8.0, lit);
    icon_of(task).at(&painter, row.min + vec2(8.0, 6.0), 16.0, theme::row_icon(lit));
    let time = xs(theme::row_small(lit)).lay(&painter, &time, 80.0);
    let end = row.right() - 8.0 - time.size().x;
    painter.galley(pos2(end, row.top() + 6.0), time, theme::muted());
    let space = end - 12.0 - (row.left() + 32.0);
    let most = if more.is_empty() { space } else { space * 0.6 };
    let left = row.left() + 32.0;
    let wide = xs(theme::text()).weight(500.0).within(&painter, pos2(left, row.top() + 6.0), name, most);
    if !more.is_empty() {
        let room = space - wide - 10.0;
        xs(theme::row_small(lit)).mono().within(&painter, pos2(left + wide + 10.0, row.top() + 6.0), more, room);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn background_work_is_named_by_what_is_known_of_it() {
        let named = json!({ "kind": "monitor", "description": "Watch the log", "command": "tail -f log" });
        let plain = json!({ "kind": "command", "command": "npm run dev\necho done" });
        let bare = json!({ "kind": "subagent" });
        assert_eq!((name_of(&named), more_of(&named)), ("Watch the log", "tail -f log"));
        assert_eq!((name_of(&plain), more_of(&plain)), ("npm run dev", ""));
        assert_eq!((name_of(&bare), more_of(&bare)), ("A helper agent", ""));
        assert_eq!(words_of(std::slice::from_ref(&named))[0], "Watch the log");
        assert_eq!(words_of(&[named, plain]), ["2 running in the background", "2"]);
    }

    #[test]
    fn a_click_on_the_line_lists_what_runs_over_the_box() {
        use crate::context::tests::{SIZE, click, draw, place_of};
        use eframe::egui::Event;
        let (mut app, _wire) = crate::app::fake::window();
        app.go_to_thread("a");
        let line = "2 running in the background";
        let shapes = draw(&mut app, SIZE, Vec::new());
        assert!(place_of(&shapes, line).is_none());
        let tasks = [
            json!({ "taskId": "1", "kind": "monitor", "description": "Watch the log", "command": "tail -f log" }),
            json!({ "taskId": "2", "kind": "command", "command": "npm run dev" }),
        ];
        app.shell.threads.get_mut("a").unwrap().pending_background_tasks = tasks.into();
        let shapes = draw(&mut app, SIZE, Vec::new());
        let at = place_of(&shapes, line).expect("the line is in the box");
        assert!(place_of(&shapes, "tail -f log").is_none());
        click(&mut app, at);
        let shapes = draw(&mut app, SIZE, Vec::new());
        let first = place_of(&shapes, "Watch the log").expect("the list is open");
        assert!(first.y < at.y - 60.0 && place_of(&shapes, "npm run dev").is_some());
        assert!(place_of(&shapes, "tail -f log").is_some());
        // A click in the list leaves it there, and a second one on the line closes it.
        click(&mut app, first);
        assert!(app.composer.lists_work.is_some());
        click(&mut app, at);
        assert!(app.composer.lists_work.is_none());
        click(&mut app, at);
        let escape = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        draw(&mut app, SIZE, vec![escape]);
        assert!(app.composer.lists_work.is_none());
        // It goes away with the work.
        click(&mut app, at);
        app.shell.threads.get_mut("a").unwrap().pending_background_tasks.clear();
        draw(&mut app, SIZE, Vec::new());
        assert!(app.composer.lists_work.is_none());
    }
}
