//! The strip along the top with a tab for each project, the heading above a thread, and the
//! strip along the bottom.

use crate::app::App;
use crate::model::Project;
use crate::strip::Strip;
use crate::theme::{self, CANVAS, Icon, MUTED, TEXT, icons, mix, sm, tint, xs};
use eframe::egui::{self, Color32, Rect, Response, Sense, Ui, Vec2, pos2, vec2};

/// A square button without a frame, as `ghost` in the web app.
pub fn icon_button(ui: &Ui, rect: Rect, name: &str, icon: Icon, size: f32, color: Color32) -> Response {
    icon_button_with(ui, rect, name, color, |painter, center, color| icon.draw(painter, center, size, color))
}

/// The same with an arrow that points down when `open` is 1 and right when it is 0.
pub fn turning_button(ui: &Ui, rect: Rect, name: &str, size: f32, color: Color32, open: f32) -> Response {
    icon_button_with(ui, rect, name, color, |painter, center, color| {
        crate::motion::chevron(painter, center, size, color, open);
    })
}

fn icon_button_with(
    ui: &Ui,
    rect: Rect,
    name: &str,
    color: Color32,
    draw: impl FnOnce(&egui::Painter, egui::Pos2, Color32),
) -> Response {
    let since = crate::motion::mark(ui);
    let response = ui.interact(rect, ui.scope_id().with(("icon", name)), Sense::click());
    let near = crate::motion::lit(ui, &response, response.hovered());
    if near > 0.0 {
        theme::fill(ui.painter(), rect, 8.0, theme::HOVER.gamma_multiply(near));
    }
    draw(ui.painter(), rect.center(), crate::motion::blend(color, TEXT, near));
    crate::motion::press(ui, &response, since);
    let (enabled, name) = (ui.is_enabled(), name.to_owned());
    response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, &name));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The cross at the right end of a tab, dimmer than its words until the mouse is on it. A click on it is
/// none on the tab, because it is laid over the tab.
pub fn tab_cross(ui: &Ui, tab: Rect, id: impl egui::AsIdSalt, name: &str, color: Color32) -> Response {
    let rect = square(tab.right() - 20.0, tab.center().y - 8.0, 16.0);
    let response = ui.interact(rect, ui.scope_id().with(("cross", id)), Sense::click());
    let near = response.hovered() || response.has_focus();
    if response.hovered() {
        theme::fill(ui.painter(), rect, 4.0, theme::CONTROL);
    }
    icons::X.draw(ui.painter(), rect.center(), 12.0, if near { color } else { tint(color, 0.6) });
    let (enabled, name) = (ui.is_enabled(), name.to_owned());
    response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, &name));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn square(left: f32, top: f32, size: f32) -> Rect {
    Rect::from_min_size(pos2(left, top), Vec2::splat(size))
}

/// The color and the two letters a project without an icon gets from its name.
pub fn identity(project: &Project) -> (Color32, String) {
    let seed = project.title.trim().to_lowercase();
    let seed = if seed.is_empty() { "project" } else { &seed };
    let colors = theme::PROJECT_COLORS;
    let place = seed.chars().fold(0usize, |sum, letter| (sum * 31 + letter as usize) % colors.len());
    let chosen = project.project_icon.as_ref().and_then(|icon| icon["color"].as_str());
    let color = chosen.and_then(|name| colors.iter().find(|(known, ..)| *known == name)).unwrap_or(&colors[place]);
    (color.1, monogram(&project.title))
}

pub fn monogram(name: &str) -> String {
    let words: Vec<Vec<char>> = name
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| word.chars().collect())
        .collect();
    let Some(first) = words.first() else { return "PR".into() };
    let digit = first[1..].iter().find(|letter| letter.is_numeric());
    let last = if words.len() > 1 { &words[words.len() - 1][0] } else { &first[first.len() - 1] };
    [first[0], *digit.unwrap_or(last)].iter().flat_map(|letter| letter.to_uppercase().take(1)).collect()
}

impl App {
    pub fn is_laptop(&self, project: &str) -> bool {
        self.laptop.as_deref() == Some(project)
    }

    pub fn project_name(&self, project: &str) -> String {
        if self.is_laptop(project) {
            return "My laptop".into();
        }
        self.shell.project(project).map(|project| project.title.clone()).unwrap_or_default()
    }

    pub fn project_bar(&mut self, ui: &mut Ui, area: Rect) {
        // A new tab covers the active one until it has a project.
        let choosing = self.choosing;
        let shown = self.stored.active.as_deref().filter(|_| !choosing);
        let color = shown.and_then(|id| self.shell.project(id)).map(|it| self.project_color(it));
        let (fill, line) = match color {
            Some(color) => (mix(color, 0.24, CANVAS), mix(color, 0.45, CANVAS)),
            None => (theme::SIDEBAR, theme::BORDER),
        };
        theme::fill(ui.painter(), area, 0.0, fill);
        theme::rule(ui.painter(), area.left(), area.right(), area.bottom() - 1.0, line);

        let hidden = self.stored.sidebar_hidden;
        let (icon, name) = if hidden {
            (icons::PANEL_LEFT_OPEN, "Show the thread list")
        } else {
            (icons::PANEL_LEFT_CLOSE, "Hide the thread list")
        };
        if icon_button(ui, square(10.0, 9.0, 28.0), name, icon, 16.0, MUTED).clicked() {
            self.stored.sidebar_hidden = !hidden;
        }
        let room = Rect::from_min_max(pos2(46.0, area.top()), pos2(area.right() - 36.0, area.bottom() - 1.0));
        let strip = Strip::begin(ui, "projects", room);
        let mut left = strip.left();
        let laptop = self.laptop.clone().unwrap_or_default();
        let waiting = self.shell.waiting(&laptop);
        let active = self.stored.active.is_none() && !choosing;
        let (response, width) = self.tab(ui, left, None, &laptop, "My laptop", waiting, active);
        if response.clicked() {
            self.show_project(None);
        }
        let place = |left: f32, width: f32| Rect::from_min_size(pos2(left, 8.5), vec2(width, 28.0));
        let mut front = active.then(|| (0, place(left, width)));
        left += width + 4.0;
        for (number, project) in self.stored.tabs.clone().into_iter().enumerate() {
            let name = self.project_name(&project);
            let waiting = self.shell.waiting(&project);
            let active = self.stored.active.as_ref() == Some(&project) && !choosing;
            let (response, width) = self.tab(ui, left, Some(24.0), &project, &name, waiting, active);
            if active {
                front = Some((number + 1, place(left, width)));
            }
            if response.middle_clicked() {
                self.close_tab(&project);
            } else if response.clicked() {
                self.show_project(Some(project.clone()));
            }
            let more = square(left + width - 24.0, 10.5, 24.0);
            let dim = tint(MUTED, 0.6);
            let menu = icon_button(ui, more, &format!("Options for {name}"), icons::CHEVRON_DOWN, 14.0, dim);
            egui::Popup::menu(&menu).frame(crate::title_menu::frame()).show(|ui| self.tab_menu(ui, &project));
            left += width + 4.0;
        }
        if choosing {
            let words = sm(TEXT).weight(600.0).lay(ui.painter(), "New tab", 100.0);
            let tab = place(left, words.size().x + 44.0);
            theme::fill(ui.painter(), tab, 8.0, theme::CONTROL);
            ui.painter().galley(tab.min + vec2(10.0, 4.0), words, TEXT);
            let cross = square(tab.right() - 24.0, 10.5, 24.0);
            if icon_button(ui, cross, "Close new tab", icons::X, 14.0, tint(TEXT, 0.6)).clicked() {
                self.choosing = false;
            }
            front = Some((self.stored.tabs.len() + 1, tab));
            left = tab.right() + 4.0;
        }
        let left = strip.end(ui, left, front);
        let plus = icon_button(ui, square(left, 8.5, 28.0), "Add a project to this window", icons::PLUS, 16.0, MUTED);
        let plus = plus.on_hover_text("Add a project to this window (Ctrl+T)");
        egui::Popup::menu(&plus).show(|ui| self.project_menu(ui));
    }

    #[allow(clippy::too_many_arguments)]
    fn tab(
        &self,
        ui: &mut Ui,
        left: f32,
        menu: Option<f32>,
        project: &str,
        name: &str,
        waiting: usize,
        active: bool,
    ) -> (Response, f32) {
        let painter = &ui.painter().clone();
        let text = sm(TEXT).weight(600.0).lay(painter, name, 240.0);
        let (icon, before, after) = if menu.is_some() { (20.0, 10.0, 6.0) } else { (16.0, 8.0, 4.0) };
        let count = waiting.to_string();
        let count = sm(theme::WARNING_TEXT).size(10.0, 10.0).weight(500.0).lay(painter, &count, 40.0);
        let badge = if waiting > 0 { (count.size().x + 8.0).max(16.0) + 6.0 } else { 0.0 };
        let button = before + icon + after + text.size().x + badge + 10.0;
        let width = button + menu.unwrap_or(0.0);
        let rect = Rect::from_min_size(pos2(left, 8.5), vec2(width, 28.0));
        let hit = Rect::from_min_size(rect.min, vec2(button, 28.0));
        let response = ui.interact(hit, ui.scope_id().with(("tab", project)), Sense::click());
        if active {
            theme::fill(painter, rect, 8.0, theme::CONTROL);
        } else if response.hovered() {
            theme::fill(painter, hit, 8.0, theme::HOVER);
        }
        let mut faded = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        if !active && !response.hovered() {
            faded.set_opacity(0.75);
        }
        let painter = faded.painter();
        self.project_icon(&faded, square(left + before, 22.5 - icon / 2.0, icon), project);
        let mut x = left + before + icon + after;
        painter.galley(pos2(x, 12.5), text.clone(), TEXT);
        x += text.size().x + 6.0;
        if waiting > 0 {
            let badge = Rect::from_min_size(pos2(x, 14.5), vec2(badge - 6.0, 16.0));
            theme::fill(painter, badge, 4.0, tint(theme::WARNING, 0.16));
            painter.galley(badge.center() - count.size() / 2.0, count, theme::WARNING_TEXT);
        }
        (response.on_hover_cursor(egui::CursorIcon::PointingHand), width)
    }

    pub fn close_tab(&mut self, project: &str) {
        let Some(place) = self.stored.tabs.iter().position(|tab| tab == project) else { return };
        self.stored.tabs.remove(place);
        if self.stored.active.as_deref() == Some(project) {
            let next = self.stored.tabs.get(place.min(self.stored.tabs.len().saturating_sub(1))).cloned();
            // The page of a new tab stays in front.
            let choosing = self.choosing;
            self.show_project(next);
            self.choosing = choosing;
        }
    }

    pub fn close_other_tabs(&mut self, project: &str) {
        self.stored.tabs.retain(|tab| tab == project);
        self.show_project(Some(project.to_owned()));
    }

    /// A new tab, which asks which project it is for.
    pub fn new_tab(&mut self) {
        if self.shell.projects.iter().any(|it| it.archived_at.is_none() && !self.is_laptop(&it.id)) {
            self.choosing = true;
        } else {
            self.open_add_project();
        }
    }

    /// How many threads of the tabs in this window need the person.
    pub fn waiting_threads(&self) -> usize {
        let laptop = self.laptop.iter();
        laptop.chain(&self.stored.tabs).map(|project| self.shell.waiting(project)).sum()
    }

    fn project_menu(&mut self, ui: &mut Ui) {
        ui.set_width(248.0);
        let shown = |id: &str| self.is_laptop(id) || self.stored.tabs.iter().any(|tab| tab == id);
        let others: Vec<_> = self
            .shell
            .projects
            .iter()
            .filter(|project| project.archived_at.is_none() && !shown(&project.id))
            .map(|project| (project.id.clone(), project.title.clone()))
            .collect();
        if !others.is_empty() {
            menu_label(ui, "Open a project in this window");
        }
        for (id, title) in others {
            let response = menu_item(ui, None, &title);
            self.project_icon(ui, square(response.rect.left() + 8.0, response.rect.center().y - 8.0, 16.0), &id);
            if response.clicked() {
                self.show_project(Some(id));
            }
        }
        if menu_item(ui, Some(icons::FOLDER_PLUS), "New project…").clicked() {
            self.open_add_project();
        }
        let new = menu_item(ui, Some(icons::APP_WINDOW), "New window");
        let keys = xs(MUTED).lay(ui.painter(), "Ctrl+Shift+N", 100.0);
        ui.painter().galley(new.rect.right_top() + vec2(-8.0 - keys.size().x, 7.0), keys, MUTED);
        if new.clicked() {
            self.open_window(None);
        }
    }

    pub fn header(&mut self, ui: &mut Ui, area: Rect) {
        let Some(project) = self.project_id() else { return };
        let left = area.left();
        self.project_icon(ui, square(left + 20.0, area.top() + 19.0, 14.0), &project);
        let line = area.top() + 16.0;
        let mut x = left + 40.0;
        let name = self.project_name(&project);
        x += sm(MUTED).weight(500.0).within(ui.painter(), pos2(x, line), &name, 240.0) + 12.0;
        x += sm(MUTED).at(ui.painter(), pos2(x, line), "/") + 12.0;
        // A copy names the thread it came from, and a click goes there.
        let source = self.open_thread().filter(|it| it.lineage.relationship_to_parent.as_deref() == Some("fork"));
        let source = source.filter(|it| !it.lineage.side_chat).and_then(|it| it.lineage.parent_thread_id.as_ref());
        if let Some((id, title)) = source.and_then(|id| Some((id.clone(), self.shell.threads.get(id)?.title.clone()))) {
            let room = area.right() - x - 60.0;
            // The own title is more important where there is little room.
            let shown = if room < 340.0 { "..." } else { &title };
            let words = sm(MUTED).weight(500.0).lay(ui.painter(), shown, (room * 0.4).min(240.0));
            let place = Rect::from_min_size(pos2(x, line), words.size());
            let response = ui.interact(place, ui.scope_id().with("source"), Sense::click());
            let color = if response.hovered() { TEXT } else { MUTED };
            ui.painter().galley_with_override_text_color(place.min, words, color);
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.on_hover_text(format!("Forked from {title}")).clicked() {
                self.go_to_thread(&id);
            }
            x = place.right() + 12.0;
            x += sm(MUTED).at(ui.painter(), pos2(x, line), "/") + 12.0;
        }
        self.thread_title(ui, pos2(x, line), area.right() - x - 60.0);
    }

    pub fn footer(&mut self, ui: &mut Ui, area: Rect) {
        let painter = &ui.painter().clone();
        theme::fill(painter, area, 0.0, theme::SURFACE);
        theme::rule(painter, area.left(), area.right(), area.top(), theme::BORDER);
        let line = area.top() + 9.5;
        let mut end = area.left();
        if self.host.total > 0.0 {
            let used = self.host.total - self.host.free;
            let share = (used / self.host.total) as f32;
            let full = (share * 100.0).round() >= 90.0;
            let (bar, number) = if full { (theme::ERROR, theme::ERROR_TEXT) } else { (theme::SUCCESS, TEXT) };
            let mut x = area.left() + 16.0;
            let behind = painter.add(egui::Shape::Noop);
            icons::MEMORY_STICK.at(painter, pos2(x, line), 16.0, if full { theme::ERROR_TEXT } else { MUTED });
            x += 20.0;
            x += xs(TEXT).weight(500.0).at(painter, pos2(x, line), "RAM") + 6.0;
            let track = Rect::from_min_size(pos2(x, line + 5.0), vec2(74.0, 6.0));
            theme::fill(painter, track, 3.0, tint(MUTED, 0.25));
            theme::fill(painter, track.with_max_x(track.left() + 74.0 * share), 3.0, bar);
            x += 80.0;
            let gigabytes = |bytes: f64| format!("{:.1}", bytes / f64::from(1 << 30));
            x += xs(number).weight(600.0).at(painter, pos2(x, line), &gigabytes(used)) + 3.4;
            let total = format!("of {} GB", gigabytes(self.host.total));
            x += xs(MUTED).weight(500.0).at(painter, pos2(x, line), &total) + 14.0;
            if let Some(cpu) = self.host.cpu {
                x += xs(MUTED).weight(500.0).at(painter, pos2(x, line), "CPU") + 3.4;
                x += xs(TEXT).weight(600.0).at(painter, pos2(x, line), &format!("{:.0}%", cpu * 100.0)) + 14.0;
            }
            end = x - 6.0;
            let button = Rect::from_min_max(pos2(area.left() + 8.0, line - 6.0), pos2(end, line + 22.0));
            let response = ui.interact(button, ui.scope_id().with("memory"), Sense::click());
            let enabled = ui.is_enabled();
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, "What uses the memory"));
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            self.memory_menu(&response);
            if response.hovered() || self.memory.is_open() {
                let color = egui::Shape::rect_filled(button, 8.0, theme::HOVER);
                painter.set(behind, color);
            }
        }
        self.plan_rings(ui, area.right() - 16.0, line, end + 16.0);
    }
}

pub fn menu_label(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    xs(MUTED).weight(500.0).within(ui.painter(), rect.min + vec2(8.0, 6.0), text, rect.width() - 16.0);
}

/// One line of a menu. Without an icon its place stays empty for a picture.
pub fn menu_item(ui: &mut Ui, icon: Option<Icon>, text: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let response = crate::keyboard::line(ui, response);
    crate::keyboard::named(ui, &response, text);
    let lit = response.hovered();
    menu_words(ui, rect, icon, text, lit);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// What stands in a line of a menu.
pub fn menu_words(ui: &Ui, rect: Rect, icon: Option<Icon>, text: &str, lit: bool) {
    if lit {
        theme::fill(ui.painter(), rect, 6.0, theme::HOVER);
    }
    if let Some(icon) = icon {
        icon.at(ui.painter(), rect.min + vec2(8.0, 7.0), 16.0, MUTED);
    }
    sm(TEXT).within(ui.painter(), rect.min + vec2(32.0, 5.0), text, rect.width() - 40.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Key, Modifiers};

    fn named(title: &str) -> Project {
        Project { title: title.into(), ..Project::default() }
    }

    #[test]
    fn a_new_tab_covers_the_active_one_until_it_has_a_project() {
        let (mut app, _wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        let ctx = app.ctx.clone();
        let draw = |app: &mut App, key: Option<(Key, Modifiers)>| {
            let event = |(key, modifiers)| egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers,
            };
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 800.0)));
            let input =
                egui::RawInput { screen_rect, events: key.map(event).into_iter().collect(), ..Default::default() };
            ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        };
        app.close_tab("q");
        draw(&mut app, None);
        draw(&mut app, Some((Key::T, Modifiers::CTRL)));
        assert!(app.choosing && app.new_project.is_none());
        draw(&mut app, None);
        draw(&mut app, Some((Key::Escape, Modifiers::NONE)));
        assert_eq!((app.choosing, app.open.as_deref()), (false, Some("a")), "Escape goes back to the thread");
        draw(&mut app, Some((Key::T, Modifiers::CTRL)));
        draw(&mut app, None);
        draw(&mut app, None);
        // The first project has the keyboard.
        draw(&mut app, Some((Key::Enter, Modifiers::NONE)));
        assert_eq!((app.choosing, app.stored.active.as_deref()), (false, Some("q")));
        assert_eq!(app.stored.tabs, ["p", "q"]);
        app.close_other_tabs("p");
        assert_eq!(
            (app.stored.tabs.as_slice(), app.stored.active.as_deref()),
            (["p".to_owned()].as_slice(), Some("p"))
        );
    }

    #[test]
    fn a_project_gets_the_letters_and_color_of_the_web_app() {
        assert_eq!(identity(&named("demo-app")), (theme::rgb(0xa684ff), "DA".into()));
        assert_eq!(identity(&named("notes")), (theme::rgb(0xff6467), "NS".into()));
        assert_eq!(monogram("web2 app"), "W2");
        assert_eq!(monogram("--"), "PR");
    }
}
