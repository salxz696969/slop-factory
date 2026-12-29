//! What can be opened beside and below the chat: the buttons at the right end of the bar at the top, and what the panel
//! beside the chat shows while nothing is open in it, each with a letter as its key.

use crate::app::App;
use crate::bar::{icon_control, square};
use crate::log::Area;
use crate::palette::key_cap;
use crate::theme::{self, Icon, MUTED, TEXT, icons, sm, tint};
use crate::viewers::View;
use eframe::egui::{self, Color32, Event, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};

#[derive(Clone, Copy, PartialEq)]
enum Opens {
    Browser,
    Files,
    Diff,
    Repo,
    Side,
    /// Below the chat, so only the bar has it.
    Terminal,
}

const ALL: [(Opens, Icon, &str, &str); 5] = [
    (Opens::Browser, icons::GLOBE, "Browser", "B"),
    (Opens::Files, icons::FOLDER, "Files", "F"),
    (Opens::Diff, icons::FILE_DIFF, "Diff", "D"),
    (Opens::Repo, icons::GIT_BRANCH, "Repo", "G"),
    (Opens::Side, icons::MESSAGES_SQUARE, "Side chat", "S"),
];
const WIDTH: f32 = 320.0;

/// The buttons in the bar, with the commands whose keys do the same.
const BUTTONS: [(Opens, Icon, &str, &str); 6] = [
    (Opens::Files, icons::FOLDER, "Files", "layout.files"),
    (Opens::Browser, icons::GLOBE, "Browser", "preview.toggle"),
    (Opens::Diff, icons::FILE_DIFF, "Diff", "diff.toggle"),
    (Opens::Repo, icons::GIT_BRANCH, "Repo", "repo.toggle"),
    (Opens::Terminal, icons::SQUARE_TERMINAL, "Terminal", "terminal.toggle"),
    (Opens::Side, icons::MESSAGES_SQUARE, "Side chat", "side.toggle"),
];

impl App {
    /// Why something cannot be opened now.
    fn is_missing(&self, what: Opens) -> Option<&'static str> {
        match what {
            Opens::Files if self.view_folder().is_empty() => Some("Available when a project is open."),
            Opens::Diff if self.view_folder().is_empty() || !self.has_git() => Some("Available for Git repositories."),
            Opens::Repo if !self.has_repo_remote() => Some("Available for Git repositories with a remote URL."),
            Opens::Side if self.open.is_none() => Some("Available after the first message."),
            _ => None,
        }
    }

    /// The letters of this page are no shortcuts that work elsewhere, so they count like a click.
    fn open_surface(&mut self, what: Opens) {
        match what {
            Opens::Browser => self.log_command("preview.toggle", None),
            Opens::Files => self.log_command("layout.files", None),
            Opens::Diff => self.log_command("diff.toggle", None),
            Opens::Repo => self.log_command("repo.toggle", None),
            // It says so itself.
            Opens::Side => {}
            Opens::Terminal => self.log_command("terminal.toggle", None),
        }
        match what {
            Opens::Browser => {
                if self.viewers.is_launcher() {
                    self.viewers.close_empty();
                }
                self.show_browser();
            }
            Opens::Files => self.toggle_view(View::Files),
            Opens::Diff => self.open_view(View::Changes),
            Opens::Repo => self.open_view(View::Repo),
            Opens::Side => self.new_side_chat(false),
            Opens::Terminal => self.toggle_terminals(),
        }
    }

    /// Whether a button of the bar is on: what it opens is on the screen.
    fn is_open_now(&self, what: Opens) -> bool {
        match what {
            Opens::Terminal => return self.terminals.shown,
            Opens::Side => return self.shows_side(),
            Opens::Browser => return self.browser_shown(),
            _ => {}
        }
        let front = self.viewers.tabs.get(self.viewers.active).filter(|_| self.viewers.shown());
        front.is_some_and(|view| match view {
            View::Files | View::File(_) => what == Opens::Files,
            View::Changes => what == Opens::Diff,
            View::Repo => what == Opens::Repo,
            View::Side(_) => what == Opens::Side,
            View::Browser | View::Page(_) => false,
        })
    }

    /// Opens it, or puts it away when it is on the screen. The tabs stay for the next time.
    fn press_button(&mut self, what: Opens, command: &str) {
        if what == Opens::Side {
            return self.toggle_side();
        }
        if what == Opens::Browser {
            if self.browser_shown() {
                if !command.is_empty() {
                    self.log_command(command, None);
                }
                self.hide_browser();
            } else {
                self.open_surface(Opens::Browser);
            }
            return;
        }
        if what != Opens::Terminal && self.is_open_now(what) {
            if !command.is_empty() {
                self.log_command(command, None);
            }
            self.close_views();
            self.composer.focus = true;
            return;
        }
        self.open_surface(what);
    }

    /// The buttons at the right end of the bar at the top. `lit` is the color of one that is on. Gives where they begin.
    pub fn surface_buttons(&mut self, ui: &Ui, area: Rect, lit: Color32) -> f32 {
        let folder = self.view_folder();
        if !folder.is_empty() && self.repo.folder != folder && self.connected {
            self.inspect_repo();
        }
        let begin = area.right() - 6.0 - BUTTONS.len() as f32 * 32.0;
        let shortcuts = square(begin - 64.0, 8.5, 28.0);
        if icon_control(ui, shortcuts, "Keyboard shortcuts", icons::MESSAGE_CIRCLE_QUESTION_MARK, 16.0, MUTED)
            .on_hover_text(self.with_keys("Keyboard shortcuts", "shortcuts.open"))
            .clicked()
        {
            self.log_command("shortcuts.open", None);
            self.open_shortcut_page();
        }
        let ideas = square(begin - 32.0, 8.5, 28.0);
        if self.idea.open {
            theme::fill(ui.painter(), ideas, 8.0, lit);
        }
        let color = if self.idea.open { TEXT } else { MUTED };
        if icon_control(ui, ideas, "Ideas", icons::LIGHTBULB, 16.0, color)
            .on_hover_text(self.with_keys("Ideas", "idea.write"))
            .clicked()
        {
            self.log_command("idea.write", None);
            self.open_ideas();
        }
        let mut pressed = None;
        for (number, (what, icon, name, command)) in BUTTONS.into_iter().enumerate() {
            let place = square(begin + number as f32 * 32.0, 8.5, 28.0);
            let (missing, on) = (self.is_missing(what), self.is_open_now(what));
            if on {
                theme::fill(ui.painter(), place, 8.0, lit);
            }
            if let Some(why) = missing.filter(|_| !on) {
                // It does not light up below the mouse, because a click does nothing.
                icon.draw(ui.painter(), place.center(), 16.0, tint(MUTED, 0.5));
                let response = ui.interact(place, ui.scope_id().with(("missing", name)), Sense::hover());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, false, name));
                response.on_hover_text(format!("{name}\n{why}"));
                continue;
            }
            let hint = self.with_keys(name, command);
            let color = if on { TEXT } else { MUTED };
            if icon_control(ui, place, name, icon, 16.0, color).on_hover_text(hint).clicked() {
                pressed = Some((what, command));
            }
        }
        if let Some((what, command)) = pressed {
            self.press_button(what, command);
        }
        if self.reveals_keys() {
            let mut items = vec![
                (icons::MESSAGE_CIRCLE_QUESTION_MARK, self.shortcuts.label("shortcuts.open")),
                (icons::LIGHTBULB, self.shortcuts.label("idea.write")),
            ];
            for (what, icon, _, command) in BUTTONS {
                if self.is_missing(what).is_none() || self.is_open_now(what) {
                    items.push((icon, self.shortcuts.label(command)));
                }
            }
            crate::bar::key_strip(ui, area.right() - 6.0, shortcuts.bottom() + 4.0, &items);
        }
        shortcuts.left()
    }

    /// The letters, the arrows and Enter, as long as nobody writes and the panel was clicked last.
    pub fn launcher_keys(&mut self, ui: &Ui) {
        let writes = ui.memory(|memory| memory.focused().is_some());
        if !self.viewers.is_launcher() || self.area != Area::View || writes || self.is_covered(ui.ctx()) {
            return;
        }
        let there: Vec<Opens> = ALL.iter().map(|it| it.0).filter(|what| self.is_missing(*what).is_none()).collect();
        let (step, enter) = ui.input_mut(|input| {
            let mut taken = |key| input.consume_key(Modifiers::NONE, key);
            let (down, up) =
                (taken(Key::ArrowDown) | taken(Key::ArrowRight), taken(Key::ArrowUp) | taken(Key::ArrowLeft));
            (isize::from(down) - isize::from(up), taken(Key::Enter))
        });
        let count = there.len() as isize;
        if step != 0 && count > 0 {
            let place = self.viewers.marked.map_or(if step > 0 { -1 } else { 0 }, |place| place as isize);
            self.viewers.marked = Some((place + step).rem_euclid(count) as usize);
        }
        let typed = ui.input(|input| {
            input.events.iter().find_map(|event| match event {
                Event::Text(text) => ALL.iter().find(|it| it.3.eq_ignore_ascii_case(text)).map(|it| it.0),
                _ => None,
            })
        });
        let marked = self.viewers.marked.filter(|_| enter).and_then(|place| there.get(place).copied());
        if let Some(what) = typed.filter(|what| there.contains(what)).or(marked) {
            ui.input_mut(|input| input.events.retain(|event| !matches!(event, Event::Text(_))));
            self.open_surface(what);
        }
    }

    pub fn launcher(&mut self, ui: &mut Ui, area: Rect) {
        let width = WIDTH.min(area.width() - 48.0);
        let height = 32.0 + ALL.len() as f32 * 34.0;
        let corner = pos2(area.center().x - width / 2.0, area.center().y - height / 2.0 - 26.0);
        let painter = ui.painter().clone();
        let title = sm(TEXT).weight(500.0).lay(&painter, "Open a surface", width);
        painter.galley(pos2(area.center().x - title.size().x / 2.0, corner.y), title, TEXT);
        if area.height() > height + 64.0 && width >= 220.0 {
            let at = corner + vec2(10.0, height + 12.0);
            let x = key_cap(ui, at, "↑ ↓", MUTED);
            crate::theme::xs(MUTED).at(&painter, pos2(x + 6.0, at.y + 2.0), "Move");
            let x = key_cap(ui, pos2(x + 60.0, at.y), "Enter", MUTED);
            crate::theme::xs(MUTED).at(&painter, pos2(x + 6.0, at.y + 2.0), "Open");
        }
        let mut number = 0;
        let mut chosen = None;
        for (place, (what, icon, name, key)) in ALL.into_iter().enumerate() {
            let row = Rect::from_min_size(corner + vec2(0.0, 32.0 + place as f32 * 34.0), vec2(width, 32.0));
            let missing = self.is_missing(what);
            let response = ui.interact(row, ui.scope_id().with(("surface", name)), Sense::click());
            let color = if missing.is_some() { tint(MUTED, 0.5) } else { MUTED };
            let look = if missing.is_some() { tint(TEXT, 0.5) } else { TEXT };
            if missing.is_none() {
                if response.hovered() && ui.input(|input| input.pointer.is_moving()) {
                    self.viewers.marked = Some(number);
                }
                if self.viewers.marked == Some(number) {
                    theme::fill(&painter, row, 8.0, theme::HOVER);
                }
                number += 1;
            }
            icon.at(&painter, row.min + vec2(10.0, 8.0), 16.0, color);
            sm(look).at(&painter, row.min + vec2(36.0, 6.0), name);
            key_cap(ui, pos2(row.right() - 30.0, row.top() + 6.0), key, color);
            match missing {
                Some(why) => drop(response.on_hover_text(why)),
                None if response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(crate::shortcuts::key_hint(name, key))
                    .clicked() =>
                {
                    chosen = Some(what)
                }
                None => {}
            }
        }
        if let Some(what) = chosen {
            self.open_surface(what);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;

    #[test]
    fn the_panel_opens_empty_and_a_letter_fills_it() {
        let (mut app, mut wire) = fake::window();
        crate::theme::install(&app.ctx);
        let ctx = app.ctx.clone();
        let draw = |app: &mut App, events: Vec<Event>| {
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0)));
            let input = egui::RawInput { screen_rect, events, ..Default::default() };
            ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        };
        let toggle = || Event::Key {
            key: Key::B,
            physical_key: Some(Key::B),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL | Modifiers::ALT,
        };
        draw(&mut app, Vec::new());
        draw(&mut app, vec![toggle()]);
        assert!(app.viewers.shown() && app.viewers.tabs.is_empty());
        // The message box still has the keyboard, as in the web app.
        draw(&mut app, vec![Event::Text("f".into())]);
        assert_eq!(app.stored.draft("a"), "f");
        draw(&mut app, vec![toggle()]);
        assert!(!app.viewers.shown());
        draw(&mut app, vec![toggle()]);
        // A click on the panel, so quick that both halves of it come at once.
        let click = |pressed| Event::PointerButton {
            pos: pos2(600.0, 700.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        draw(&mut app, vec![Event::PointerMoved(pos2(600.0, 700.0)), click(true), click(false)]);
        draw(&mut app, vec![Event::Text("f".into())]);
        assert_eq!((app.viewers.tabs.as_slice(), app.stored.draft("a")), ([View::Files].as_slice(), "f"));
        // Closed and opened again, everything is still there.
        app.open_view(View::Changes);
        draw(&mut app, vec![toggle()]);
        assert!(!app.viewers.shown());
        draw(&mut app, vec![toggle()]);
        assert_eq!((app.viewers.shown(), app.viewers.tabs.len()), (true, 2));
        drop(wire.asked("review.getDiffPreview"));
    }

    #[test]
    fn a_button_of_the_bar_opens_and_puts_away() {
        let (mut app, _wire) = fake::window();
        crate::theme::install(&app.ctx);
        let ctx = app.ctx.clone();
        let click = |app: &mut App, number: usize| {
            let at = pos2(1400.0 - 6.0 - (BUTTONS.len() - number) as f32 * 32.0 + 14.0, 22.0);
            let press = |pressed| Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)], Vec::new()] {
                let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0)));
                let input = egui::RawInput { screen_rect, events, ..Default::default() };
                ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
            }
        };
        click(&mut app, 0);
        assert!(app.is_open_now(Opens::Files) && app.viewers.tabs == [View::Files]);
        app.open_view(View::File("a.rs".into()));
        click(&mut app, 4);
        assert!(app.terminals.shown && app.is_open_now(Opens::Files));
        click(&mut app, 0);
        assert!(!app.viewers.shown() && app.terminals.shown);
        // The file is there again, and not only the tree.
        click(&mut app, 0);
        assert_eq!((app.viewers.shown(), app.viewers.tabs.as_slice()), (true, [View::File("a.rs".into())].as_slice()));
        click(&mut app, 4);
        assert!(!app.terminals.shown);
        // The browser opens independently of the file views.
        app.close_views();
        click(&mut app, 1);
        assert!(app.is_open_now(Opens::Browser) && app.browser.order.len() == 1 && !app.viewers.shown());
        click(&mut app, 0);
        assert!(app.is_open_now(Opens::Files) && app.is_open_now(Opens::Browser) && app.viewers.tabs.len() == 1);
        click(&mut app, 1);
        assert!(!app.is_open_now(Opens::Browser) && app.is_open_now(Opens::Files));
    }
}
