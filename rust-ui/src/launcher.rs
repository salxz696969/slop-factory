//! What can be opened beside and below the chat: the buttons in its heading, and what the panel
//! beside the chat shows while nothing is open in it, each with a letter as its key.

use crate::app::{App, HEADER};
use crate::bar::{icon_control, square};
use crate::log::Area;
use crate::motion;
use crate::palette::key_cap;
use crate::peek::Keyed;
use crate::reader::Hint;
use crate::theme::{self, Icon, icons, sm, tint};
use crate::viewers::View;
use eframe::egui::{self, Event, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};

#[derive(Clone, Copy, PartialEq)]
enum Opens {
    Browser,
    Files,
    Diff,
    Repo,
    Side,
    /// Below the chat, so only the heading has it.
    Terminal,
}

const ALL: [(Opens, Icon, &str, &str); 5] = [
    (Opens::Files, icons::FOLDER, "Files", "F"),
    (Opens::Diff, icons::FILE_DIFF, "Changes", "D"),
    (Opens::Repo, icons::GIT_BRANCH, "Repo", "G"),
    (Opens::Browser, icons::GLOBE, "Browser", "B"),
    (Opens::Side, icons::MESSAGES_SQUARE, "Side chat", "S"),
];
const WIDTH: f32 = 320.0;
/// How high the line is that names the agent of the panel.
const OWNER: f32 = 36.0;

/// What the menu in the heading opens, with the commands whose keys do the same.
const LINES: [(Opens, Icon, &str, &str); 6] = [
    (Opens::Files, icons::FOLDER, "Files", "layout.files"),
    (Opens::Diff, icons::FILE_DIFF, "Changes", "diff.toggle"),
    (Opens::Repo, icons::GIT_BRANCH, "Repo", "repo.toggle"),
    (Opens::Browser, icons::GLOBE, "Browser", "preview.toggle"),
    (Opens::Terminal, icons::SQUARE_TERMINAL, "Terminal", "terminal.toggle"),
    (Opens::Side, icons::MESSAGES_SQUARE, "Side chat", "side.toggle"),
];

impl App {
    /// Why something cannot be opened now.
    fn is_missing(&self, what: Opens) -> Option<&'static str> {
        match what {
            // Changes and Repo say themselves what a folder without Git needs.
            Opens::Files | Opens::Diff | Opens::Repo if self.view_folder().is_empty() => {
                Some("Available when a project is open.")
            }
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

    /// The tools at the right of the old top bar: shortcuts, ideas, then what opens beside the chat.
    /// Gives where they begin.
    pub fn old_tools(&mut self, ui: &Ui, area: Rect) -> f32 {
        const ROW: [(Opens, Icon, &str, &str); 6] = [
            (Opens::Files, icons::FOLDER, "Files", "layout.files"),
            (Opens::Browser, icons::GLOBE, "Browser", "preview.toggle"),
            (Opens::Diff, icons::FILE_DIFF, "Diff", "diff.toggle"),
            (Opens::Repo, icons::GIT_BRANCH, "Repo", "repo.toggle"),
            (Opens::Terminal, icons::SQUARE_TERMINAL, "Terminal", "terminal.toggle"),
            (Opens::Side, icons::MESSAGES_SQUARE, "Side chat", "side.toggle"),
        ];
        let top = area.top() + 9.0;
        let begin = area.right() - 10.0 - ROW.len() as f32 * 32.0;
        let shortcuts = square(begin - 64.0, top, 28.0);
        let shortcuts_hit = icon_control(
            ui,
            shortcuts,
            "Keyboard shortcuts",
            icons::MESSAGE_CIRCLE_QUESTION_MARK,
            16.0,
            theme::muted(),
        );
        if shortcuts_hit.keys(self, "Keyboard shortcuts", "shortcuts.open").clicked() {
            self.log_command("shortcuts.open", None);
            self.open_shortcut_page();
        }
        let ideas = square(begin - 32.0, top, 28.0);
        let lit = self.shades().on;
        if self.idea.open {
            theme::fill(ui.painter(), ideas, 8.0, lit);
        }
        let color = if self.idea.open { theme::text() } else { theme::muted() };
        let ideas_hit = icon_control(ui, ideas, "Ideas", icons::LIGHTBULB, 16.0, color);
        if ideas_hit.keys(self, "Ideas", "idea.write").clicked() {
            self.log_command("idea.write", None);
            self.open_idea_box();
        }
        let mut pressed = None;
        for (number, (what, icon, name, command)) in ROW.into_iter().enumerate() {
            let place = square(begin + number as f32 * 32.0, top, 28.0);
            let (missing, on) = (self.is_missing(what), self.is_open_now(what));
            if on {
                theme::fill(ui.painter(), place, 8.0, lit);
            }
            if let Some(why) = missing.filter(|_| !on) {
                icon.draw(ui.painter(), place.center(), 16.0, tint(theme::muted(), 0.5));
                let response = ui.interact(place, ui.scope_id().with(("missing", name)), Sense::hover());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, false, name));
                let _shown = response.hint(format!("{name}\n{why}"));
                continue;
            }
            let color = if on { theme::text() } else { theme::muted() };
            if icon_control(ui, place, name, icon, 16.0, color).keys(self, name, command).clicked() {
                pressed = Some((what, command));
            }
        }
        if let Some((what, command)) = pressed {
            self.press_button(what, command);
        }
        shortcuts.left()
    }

    /// The one button for all that stands beside the chat. The panel then offers what there is, or has it again.
    pub fn panel_button(&mut self, ui: &Ui, place: Rect) {
        let on = self.browser_shown() || self.viewers.shown();
        if on {
            theme::fill(ui.painter(), place, 8.0, tint(theme::text(), 0.13));
        }
        let name = if on { "Hide the side panel" } else { "Show the side panel" };
        let color = if on { theme::text() } else { theme::muted() };
        let button = icon_control(ui, place, name, icons::PANEL_RIGHT, 16.0, color);
        if button.keys(self, name, "rightPanel.toggle").clicked() {
            self.log_command("rightPanel.toggle", None);
            self.toggle_panel();
        }
    }

    /// Opens the side panel with what was in it, or puts it away.
    pub fn toggle_panel(&mut self) {
        if self.browser_shown() || self.viewers.shown() {
            self.close_panel();
        } else {
            self.viewers.chat_first = false;
            if self.panel_browser && !self.browser.order.is_empty() {
                self.show_browser();
            } else {
                self.viewers.show_empty_or_again();
            }
        }
    }

    pub fn close_panel(&mut self) {
        if self.viewers.shown() {
            self.close_views();
        }
        if self.browser_shown() {
            self.hide_browser();
        }
    }

    /// The panel holds the views or the browser. What was opened last takes the place of the other.
    pub fn settle_panel(&mut self) {
        let (browser, views) = (self.browser_shown(), self.viewers.shown());
        if browser && views && self.panel_browser {
            self.viewers.full |= self.browser.full;
            (self.browser.open, self.browser.full) = (false, false);
            self.browser.keep_out();
        } else if browser && views {
            self.browser.full |= self.viewers.full;
            self.close_views();
            self.area = Area::Browser;
        }
        if browser != views {
            self.panel_browser = browser;
        } else if browser {
            self.panel_browser ^= true;
        }
    }

    /// What the panel can show, as tabs at its top, with the buttons for the panel itself at the right end. Gives where
    /// what is below begins, or nothing when the panel was put away.
    pub fn panel_head(&mut self, ui: &mut Ui, area: Rect, browser: bool) -> Option<f32> {
        let painter = ui.painter().clone();
        let mut right = area.right() - 10.0;
        let full = self.views_cover_chat();
        let narrow = self.is_narrow();
        let close = square(right - 28.0, area.top() + 12.0, 28.0);
        right -= 32.0;
        if icon_control(ui, close, "Hide the side panel", icons::PANEL_RIGHT, 16.0, theme::text())
            .keys(self, "Hide the side panel", "rightPanel.toggle")
            .clicked()
        {
            self.log_command("rightPanel.toggle", None);
            self.close_panel();
            return None;
        }
        // Where the chat has no room beside the panel, that has the full width anyway.
        if !narrow {
            let name = if full { "Show the chat" } else { "Full width" };
            let icon = if full { icons::MINIMIZE_2 } else { icons::MAXIMIZE_2 };
            let place = square(right - 28.0, area.top() + 12.0, 28.0);
            right -= 32.0;
            if icon_control(ui, place, name, icon, 15.0, theme::muted())
                .keys(self, name, "rightPanel.toggleMaximized")
                .clicked()
            {
                self.log_command("rightPanel.toggleMaximized", None);
                self.toggle_full_views();
            }
        }
        if browser {
            let place = square(right - 28.0, area.top() + 12.0, 28.0);
            right -= 32.0;
            self.new_page_button(ui, place);
        }

        let there: Vec<_> = LINES.iter().filter(|it| !matches!(it.0, Opens::Terminal | Opens::Side)).collect();
        let look = sm(theme::text()).weight(550.0);
        let widths: Vec<f32> = there.iter().map(|it| look.lay(&painter, it.2, 120.0).size().x + 42.0).collect();
        let left = area.left() + 12.0;
        let named = widths.iter().sum::<f32>() <= right - left - 8.0;
        let on = there.iter().position(|it| self.is_open_now(it.0));
        let mut x = left;
        let places: Vec<Rect> = widths
            .iter()
            .enumerate()
            .map(|(number, wide)| {
                // With little room only the one in front has its name.
                let wide = if named || on == Some(number) { *wide } else { 34.0 };
                let rect = Rect::from_min_size(pos2(x, area.top() + 11.0), vec2(wide, 30.0));
                x = rect.right() + 2.0;
                rect
            })
            .collect();
        if let Some(on) = on {
            let mark = motion::glide(ui, ui.scope_id().with("tab of the panel"), area.min, places[on]);
            crate::key::still(&painter, mark, 9.0, tint(theme::text(), 0.12));
        }
        for (number, ((what, icon, name, command), rect)) in there.into_iter().zip(places).enumerate() {
            let response = ui.interact(rect, ui.scope_id().with(("panel tab", *name)), Sense::click());
            let on = on == Some(number);
            let near = motion::lit(ui, &response, response.hovered());
            if !on {
                theme::fill(&painter, rect, 9.0, theme::hover().gamma_multiply(near));
            }
            let color = if on { theme::text() } else { motion::blend(theme::muted(), theme::text(), near) };
            icon.draw(&painter, pos2(rect.left() + 17.0, rect.center().y), 15.0, color);
            if named || on {
                let look = sm(color).weight(if on { 650.0 } else { 550.0 });
                look.within(&painter, pos2(rect.left() + 30.0, rect.top() + 5.0), name, rect.width() - 34.0);
            }
            crate::keyboard::ring(&painter, &response, 9.0);
            let enabled = ui.is_enabled();
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, enabled, on, *name));
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).keys(self, name, command);
            if response.clicked() && !on {
                self.open_surface(*what);
            }
        }
        let below = area.top() + HEADER;
        if !self.is_multi_chat() {
            return Some(below);
        }
        self.panel_owner(ui, Rect::from_min_size(pos2(area.left(), below), vec2(area.width(), OWNER)));
        Some(below + OWNER)
    }

    /// Whose files and changes the panel has while several agents are on the screen, and a menu to take another one.
    fn panel_owner(&mut self, ui: &mut Ui, row: Rect) {
        let painter = ui.painter().clone();
        let title = |app: &App, id: &str| app.shell.threads.get(id).map_or("New thread".into(), |it| it.title.clone());
        let Some(now) = self.open.clone() else { return };
        let most = row.width() - 62.0;
        let words = sm(theme::text()).weight(600.0).lay(&painter, &title(self, &now), most);
        let place = Rect::from_min_size(row.min + vec2(12.0, 0.0), vec2(words.size().x + 38.0, 28.0));
        let response = ui.interact(place, ui.scope_id().with("agent of the panel"), Sense::click());
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
        let near = motion::lit(ui, &response, response.hovered() || open);
        theme::fill(&painter, place, 9.0, theme::hover().gamma_multiply(near));
        painter.galley(pos2(place.left() + 10.0, place.center().y - words.size().y / 2.0), words, theme::text());
        icons::CHEVRON_DOWN.draw(&painter, pos2(place.right() - 15.0, place.center().y), 14.0, theme::muted());
        crate::keyboard::named(ui, &response, "Agent of the side panel");
        crate::keyboard::ring(&painter, &response, 9.0);
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        let mut chosen = None;
        egui::Popup::menu(&response).frame(crate::title_menu::frame()).gap(4.0).show(|ui| {
            ui.set_width(260.0);
            for id in self.split().map_or_else(|| self.main_threads(), |split| split.chats()) {
                let icon = (id == now).then_some(icons::CHECK);
                if crate::bar::menu_choice(ui, icon, &title(self, &id), id == now).clicked() {
                    chosen = Some(id);
                    ui.close();
                }
            }
        });
        if let Some(id) = chosen {
            self.give_panel(&id);
        }
    }

    /// Gives the side panel to another agent on the screen. What was in front in it stays in front, and no chat moves.
    pub fn give_panel(&mut self, id: &str) {
        let shown = self.viewers.shown().then(|| {
            let front = [Opens::Files, Opens::Diff, Opens::Repo].into_iter().find(|what| self.is_open_now(*what));
            (front, self.viewers.full)
        });
        if !self.lead_with(id) {
            return;
        }
        let Some((front, full)) = shown else { return };
        match front {
            Some(what) if self.is_open_now(what) => {}
            Some(Opens::Files) => self.toggle_view(View::Files),
            Some(Opens::Diff) => self.open_view(View::Changes),
            Some(Opens::Repo) => self.open_view(View::Repo),
            _ => self.viewers.show_empty_or_again(),
        }
        self.viewers.full = full;
    }

    /// What does not stand in the side panel, as lines of a menu.
    pub fn surface_lines(&mut self, ui: &mut Ui) {
        for (what, icon, name, command) in LINES {
            if matches!(what, Opens::Terminal | Opens::Side)
                && self.is_missing(what).is_none()
                && crate::title_menu::line(ui, icon, name, &self.shortcuts.label(command), false)
            {
                self.press_button(what, command);
                ui.close();
            }
        }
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
        let title = sm(theme::text()).weight(500.0).lay(&painter, "Side panel", width);
        painter.galley(pos2(area.center().x - title.size().x / 2.0, corner.y), title, theme::text());
        if area.height() > height + 64.0 && width >= 220.0 {
            let at = corner + vec2(10.0, height + 12.0);
            let x = key_cap(ui, at, "↑ ↓", theme::muted());
            crate::theme::xs(theme::muted()).at(&painter, pos2(x + 6.0, at.y + 2.0), "Move");
            let x = key_cap(ui, pos2(x + 60.0, at.y), "Enter", theme::muted());
            crate::theme::xs(theme::muted()).at(&painter, pos2(x + 6.0, at.y + 2.0), "Open");
        }
        let mut number = 0;
        let mut chosen = None;
        for (place, (what, icon, name, key)) in ALL.into_iter().enumerate() {
            let row = Rect::from_min_size(corner + vec2(0.0, 32.0 + place as f32 * 34.0), vec2(width, 32.0));
            let missing = self.is_missing(what);
            let response = ui.interact(row, ui.scope_id().with(("surface", name)), Sense::click());
            let color = if missing.is_some() { tint(theme::muted(), 0.5) } else { theme::muted() };
            let look = if missing.is_some() { tint(theme::text(), 0.5) } else { theme::text() };
            if missing.is_none() {
                if response.hovered() && ui.input(|input| input.pointer.is_moving()) {
                    self.viewers.marked = Some(number);
                }
                if self.viewers.marked == Some(number) {
                    theme::fill(&painter, row, 8.0, theme::hover());
                }
                number += 1;
            }
            icon.at(&painter, row.min + vec2(10.0, 8.0), 16.0, color);
            sm(look).at(&painter, row.min + vec2(36.0, 6.0), name);
            key_cap(ui, pos2(row.right() - 30.0, row.top() + 6.0), key, color);
            match missing {
                Some(why) => drop(response.hint(why)),
                None if response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .hint(crate::shortcuts::key_hint(name, key))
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
            pos: pos2(1200.0, 700.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        draw(&mut app, vec![Event::PointerMoved(pos2(1200.0, 700.0)), click(true), click(false)]);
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
    fn one_button_of_the_heading_opens_and_puts_away_the_panel() {
        let (mut app, _wire) = fake::window();
        crate::theme::install(&app.ctx);
        let ctx = app.ctx.clone();
        // `right` is where the chat ends.
        let click = |app: &mut App, right: f32| {
            let at = pos2(right - 44.0 - 34.0 + 14.0, 26.0);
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
        app.stored.chat_width = Some(500.0);
        click(&mut app, 1400.0);
        assert!(app.viewers.is_launcher(), "it offers what there is");
        app.open_view(View::File("a.rs".into()));
        app.close_views();
        // The file is there again.
        click(&mut app, 1400.0);
        assert_eq!((app.viewers.shown(), app.viewers.tabs.as_slice()), (true, [View::File("a.rs".into())].as_slice()));
        app.press_button(Opens::Terminal, "terminal.toggle");
        assert!(app.terminals.shown && app.viewers.shown());
        app.press_button(Opens::Terminal, "terminal.toggle");
        assert!(!app.terminals.shown);
        // The browser goes and comes with it when there is nothing else.
        app.close_views();
        app.viewers.tabs.clear();
        app.show_browser();
        // The head of the panel has the button now, at its right end.
        click(&mut app, 1400.0 + 40.0);
        assert!(!app.browser_shown() && app.browser.order.len() == 1);
        click(&mut app, 1400.0);
        assert!(app.browser_shown() && !app.viewers.shown());
    }

    #[test]
    fn the_panel_goes_to_another_agent_and_no_chat_moves() {
        let (mut app, _wire) = fake::window();
        crate::theme::install(&app.ctx);
        for id in ["t1", "t2", "t3"] {
            let thread = serde_json::json!({
                "id": id, "projectId": "p1", "title": id, "createdAt": "2026-12-29T00:00:00Z", "worktreePath": format!("/{id}"),
            });
            app.shell.threads.insert(id.into(), serde_json::from_value(thread).unwrap());
        }
        app.shell.loaded = true;
        app.show_thread("t1");
        assert!(!app.lead_with("t2"), "it is not on the screen");
        app.split_thread("t2", Some("t1"), crate::split::Side::Right);
        app.split_thread("t3", Some("t2"), crate::split::Side::Below);
        app.open_view(View::Changes);
        app.stored.set_draft("t1", "half a thought".into());
        let places = app.split();
        let ctx = app.ctx.clone();
        let draw = |app: &mut App| {
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1700.0, 900.0)));
            let input = egui::RawInput { screen_rect, ..Default::default() };
            ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        };
        draw(&mut app);
        assert_eq!(app.view_folder(), "/t1");
        app.pane_apps.get_mut("t3").unwrap().stored.set_draft("t3", "another".into());
        app.give_panel("t3");
        draw(&mut app);
        assert_eq!((app.view_folder().as_str(), app.open.as_deref()), ("/t3", Some("t3")));
        assert!(app.viewers.shown() && app.is_open_now(Opens::Diff));
        assert_eq!((app.split(), app.focused_thread()), (places, Some("t3")));
        assert_eq!(app.stored.draft("t3"), "another");
        assert_eq!(app.pane_apps["t1"].stored.draft("t1"), "half a thought");
        // Back again, its own views are still there.
        app.give_panel("t1");
        assert!(app.is_open_now(Opens::Diff) && app.view_folder() == "/t1");
    }
}
