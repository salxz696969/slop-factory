//! The bar at the top of the window in the layout "Studio": the projects as tabs beside each other, with what belongs to
//! the whole window at both ends.

use crate::app::App;
use crate::bar::{HOME, icon_control, square, tab_cross};
use crate::motion;
use crate::peek::Keyed;
use crate::reader::Hint;
use crate::strip::Strip;
use crate::theme::{self, icons, sm, tint};
use eframe::egui::{self, Color32, Rect, Sense, Ui, pos2, vec2};

pub const TABS: f32 = 46.0;
const HIGH: f32 = 32.0;
const GAP: f32 = 4.0;
/// A tab that is only a picture.
const BARE: f32 = 36.0;
/// The most of a name.
const NAME: f32 = 150.0;
/// The three lights of a Mac stand before the first button.
const LIGHTS: f32 = if cfg!(target_os = "macos") { 82.0 } else { 8.0 };

enum What {
    All,
    Home,
    Tab(crate::stored::ProjectTab),
}

struct Item {
    what: What,
    name: String,
    waiting: usize,
    chosen: bool,
    running: bool,
    rect: Rect,
}

impl App {
    fn top_items(&self) -> Vec<Item> {
        let old = crate::look::current().old_chrome;
        let all = !self.stored.one_project;
        let item = |what, name: String, waiting, chosen, running| Item {
            what,
            name,
            waiting,
            chosen,
            running,
            rect: Rect::NOTHING,
        };
        let mut items = Vec::new();
        if !old {
            items.push(item(What::All, "All agents".into(), 0, all, false));
        }
        if let Some(home) = self.laptop.clone().filter(|it| !it.is_empty()) {
            let chosen = self.stored.active.is_none() && (old || !all);
            let running = self.tab_has_running_thread(&home, self.stored.open.get(&home).map(String::as_str));
            items.push(item(What::Home, HOME.into(), self.shell.waiting(&home), chosen, running));
        }
        for tab in &self.stored.tabs {
            let chosen = !all && self.stored.active.as_deref() == Some(tab.id.as_str());
            let thread = if chosen { self.open.as_deref() } else { self.thread_of_tab(tab) };
            let running = self.tab_has_running_thread(&tab.project, thread);
            let waiting = self.shell.waiting(&tab.project);
            items.push(item(What::Tab(tab.clone()), self.tab_label(&tab.id), waiting, chosen, running));
        }
        items
    }

    pub fn top_tabs(&mut self, ui: &mut Ui, area: Rect) {
        if crate::look::current().project_bars {
            let shades = self.shades();
            theme::fill(ui.painter(), area, 0.0, shades.strip);
            let line = if shades.strip == theme::ground() { theme::border() } else { shades.front };
            theme::rule(ui.painter(), area.left(), area.right(), area.bottom() - 1.0, line);
        } else {
            crate::scene::panel(ui.painter(), area);
            theme::rule(ui.painter(), area.left(), area.right(), area.bottom() - 1.0, theme::border());
        }
        self.drags_window(ui, area);
        let old = crate::look::current().old_chrome;
        let mut left = area.left() + LIGHTS;
        if !cfg!(target_os = "macos") && !old {
            self.app_button(ui, square(left, area.top() + 5.0, 36.0));
            left += 42.0;
        }
        let shown = self.sees_list();
        let (icon, name) = if shown {
            (icons::PANEL_LEFT_CLOSE, "Hide the agents")
        } else {
            (icons::PANEL_LEFT_OPEN, "Show the agents")
        };
        let toggle = icon_control(ui, square(left, area.top() + 9.0, 28.0), name, icon, 16.0, theme::muted());
        if toggle.keys(self, name, "sidebar.toggle").clicked() {
            self.log_command("sidebar.toggle", None);
            self.toggle_list();
        }
        left += 36.0;
        let end = if old { self.old_tools(ui, area) } else { self.top_search(ui, area) };
        self.top_strip(ui, area, left, end - if old { 40.0 } else { 44.0 });
    }

    /// The way to everything there is, at the right end. Gives where it begins.
    fn top_search(&mut self, ui: &Ui, area: Rect) -> f32 {
        let keys = self.shortcuts.label("commandPalette.toggle");
        let painter = ui.painter();
        let words = crate::theme::xs(theme::muted()).weight(500.0).lay(painter, &keys, 80.0);
        let wide = if keys.is_empty() { 32.0 } else { words.size().x + 44.0 };
        let rect = Rect::from_min_size(pos2(area.right() - 10.0 - wide, area.top() + 8.0), vec2(wide, 30.0));
        let response = ui.interact(rect, ui.scope_id().with("search everything"), Sense::click());
        crate::key::plain(ui, &response, rect, 9.0);
        icons::SEARCH.draw(ui.painter(), pos2(rect.left() + 16.0, rect.center().y), 15.0, theme::icon());
        ui.painter().galley(pos2(rect.left() + 32.0, rect.center().y - words.size().y / 2.0), words, theme::muted());
        crate::keyboard::named(ui, &response, "Search everything");
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.keys(self, "Search everything", "commandPalette.toggle").clicked() {
            self.log_command("commandPalette.toggle", None);
            self.run_command(ui, "commandPalette.toggle");
        }
        rect.left()
    }

    fn top_strip(&mut self, ui: &mut Ui, area: Rect, from: f32, to: f32) {
        let mut items = self.top_items();
        let room = Rect::from_min_max(pos2(from, area.top() + 4.0), pos2(to.max(from), area.bottom() - 4.0));
        let strip = Strip::begin(ui, "projects at the top", room);
        let start = pos2(strip.left(), area.top() + 7.0);
        let mut left = start.x;
        for item in &mut items {
            let wide = match item.what {
                What::All => BARE,
                What::Home if crate::look::current().old_chrome => {
                    let name = sm(theme::text()).weight(600.0).lay(ui.painter(), &item.name, NAME);
                    name.size().x + 48.0
                }
                What::Home => BARE,
                What::Tab(_) => {
                    let name = sm(theme::text()).weight(600.0).lay(ui.painter(), &item.name, NAME);
                    let mark = if item.waiting > 0 { waiting_room(ui.painter(), item.waiting) } else { 0.0 };
                    name.size().x + 62.0 + mark
                }
            };
            item.rect = Rect::from_min_size(pos2(left, start.y), vec2(wide, HIGH));
            left += wide + GAP;
        }
        let tabs = self.stored.tabs.clone();
        let own: Vec<Rect> = items.iter().filter(|it| matches!(it.what, What::Tab(_))).map(|it| it.rect).collect();
        let centers: Vec<f32> = own.iter().map(|rect| rect.center().x).collect();
        self.note_strip(ui, area, &centers, true);
        self.dragged_tab(ui, &tabs, &centers, room, area);

        let front = items.iter().position(|it| it.chosen).map(|place| (place, items[place].rect));
        if let Some((_, rect)) = front {
            let place = motion::glide(ui, ui.scope_id().with("project in front"), start, rect);
            if crate::look::current().project_bars {
                theme::fill(ui.painter(), place, 9.0, self.shades().front);
            } else {
                crate::key::still(ui.painter(), place, 9.0, tint(theme::text(), 0.14));
            }
        }
        for item in &items {
            self.top_item(ui, item);
        }
        if let Some(slot) = self.drop_slot(ui) {
            let x = own.get(slot).map(|rect| rect.left()).or(own.last().map(|rect| rect.right() + GAP));
            let line = Rect::from_center_size(pos2(x.unwrap_or(left) - GAP / 2.0, start.y + 16.0), vec2(3.0, HIGH));
            theme::fill(ui.painter(), line, 1.5, theme::focus_line());
        }
        let end = strip.end(ui, left, front);
        self.open_project_button(ui, square(end + 2.0, area.top() + 9.0, 28.0));
    }

    fn top_item(&mut self, ui: &mut Ui, item: &Item) {
        let rect = item.rect;
        let (key, sense) = match &item.what {
            What::Tab(tab) => (tab.id.as_str(), Sense::click_and_drag()),
            What::All => ("all", Sense::click()),
            What::Home => ("home", Sense::click()),
        };
        let since = motion::mark(ui);
        let response = ui.interact(rect, ui.scope_id().with(("project", key)), sense);
        let near = ui.rect_contains_pointer(rect);
        let painter = ui.painter().clone();
        if !item.chosen {
            if matches!(&item.what, What::Tab(tab) if self.is_together(&tab.project)) {
                crate::key::still(&painter, rect, 9.0, theme::hover());
            }
            let lit = motion::lit(ui, &response, near);
            theme::fill(&painter, rect, 9.0, theme::hover().gamma_multiply(lit));
        }
        let ink = if item.chosen || near { theme::text() } else { theme::muted() };
        let center = pos2(rect.left() + 18.0, rect.center().y);
        match &item.what {
            What::All => icons::MESSAGE_CIRCLE.draw(&painter, center, 17.0, ink),
            What::Home => {
                icons::LAPTOP.draw(&painter, center, 17.0, ink);
                if crate::look::current().old_chrome {
                    let look = sm(ink).weight(if item.chosen { 650.0 } else { 550.0 });
                    look.within(&painter, pos2(rect.left() + 33.0, rect.top() + 6.0), &item.name, NAME);
                }
            }
            What::Tab(tab) => self.project_tile(ui, Rect::from_center_size(center, vec2(18.0, 18.0)), &tab.project),
        }
        if item.running {
            painter.circle_filled(center + vec2(8.0, 8.0), 3.5, theme::info());
        }
        if matches!(item.what, What::Tab(_)) {
            let look = sm(ink).weight(if item.chosen { 650.0 } else { 550.0 });
            let end = look.within(&painter, pos2(rect.left() + 33.0, rect.top() + 6.0), &item.name, NAME);
            if item.waiting > 0 {
                let at = pos2(rect.left() + 33.0 + end, rect.center().y);
                if crate::look::current().old_chrome {
                    old_badge(&painter, at.x + 6.0, at.y, item.waiting);
                } else {
                    badge(&painter, at + vec2(14.0, 0.0), item.waiting);
                }
            }
        } else if item.waiting > 0 {
            painter.circle_filled(center + vec2(9.0, -8.0), 3.5, theme::meter_warning());
        }
        crate::keyboard::ring(&painter, &response, 9.0);
        motion::press(ui, &response, since);
        let (enabled, chosen, name) = (ui.is_enabled(), item.chosen, item.name.clone());
        response.widget_info(move || egui::WidgetInfo::selected(egui::Role::Tab, enabled, chosen, &name));
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        match &item.what {
            What::All => {
                if response.hint(item.name.as_str()).clicked() {
                    self.show_all_projects(true);
                }
            }
            What::Home => {
                if response.hint(HOME).clicked() {
                    self.press_project(None, false);
                }
            }
            What::Tab(tab) => {
                let shuts = (near || item.chosen).then(|| {
                    let close = format!("Close {}", item.name);
                    let cross = tab_cross(ui, rect, ("project", &tab.id), &close, ink);
                    cross.hint(close).clicked()
                });
                if shuts == Some(true) {
                    self.close_tab_by_id(&tab.id);
                    self.log_command("project.close", None);
                    return;
                }
                let response = response.hint(self.tab_tooltip(tab, &item.name));
                self.tab_pressed(ui, &response, &tab.id, false);
            }
        }
    }
}

/// Room for the count after a project name. The old chip is wider than one digit when the count is.
fn waiting_room(painter: &egui::Painter, count: usize) -> f32 {
    if crate::look::current().old_chrome { (old_count(painter, count).size().x + 8.0).max(16.0) + 6.0 } else { 22.0 }
}

/// The old count: amber letters on a faint amber chip, square enough to read as a label.
fn old_badge(painter: &egui::Painter, left: f32, center_y: f32, count: usize) {
    let words = old_count(painter, count);
    let wide = (words.size().x + 8.0).max(16.0);
    let rect = Rect::from_min_size(pos2(left, center_y - 8.0), vec2(wide, 16.0));
    theme::fill(painter, rect, 4.0, tint(theme::warning(), 0.16));
    painter.galley(rect.center() - words.size() / 2.0, words, theme::warning_text());
}

fn old_count(painter: &egui::Painter, count: usize) -> std::sync::Arc<egui::Galley> {
    let mut look = sm(theme::warning_text()).size(10.0, 10.0);
    look.weight = 500.0;
    look.lay(painter, &count.min(99).to_string(), 40.0)
}

/// How many agents wait for the person.
fn badge(painter: &egui::Painter, center: egui::Pos2, count: usize) {
    let color = theme::meter_warning();
    let ink = if theme::luminance(color) > 0.35 { theme::rgb(0x221500) } else { Color32::WHITE };
    let words = sm(ink).size(10.5, 12.0).weight(700.0).lay(painter, &count.min(99).to_string(), 40.0);
    let rect = Rect::from_center_size(center, vec2((words.size().x + 9.0).max(16.0), 16.0));
    painter.rect_filled(rect, 8.0, color);
    painter.galley(rect.center() - words.size() / 2.0, words, ink);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;
    use eframe::egui::{Event, Modifiers, PointerButton, RawInput};

    fn draw(app: &mut App, events: Vec<Event>) {
        let ctx = app.ctx.clone();
        let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1400.0, 800.0)));
        ctx.run_ui(RawInput { screen_rect, events, ..RawInput::default() }, |ui| app.window(ui)).textures_delta.clear();
    }

    fn click(app: &mut App, x: f32) {
        let pos = pos2(x, 23.0);
        draw(app, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
            draw(app, vec![Event::PointerButton { pos, button, pressed, modifiers }]);
        }
        draw(app, Vec::new());
    }

    #[test]
    fn the_projects_stand_at_the_top_and_open_with_a_click() {
        let (mut app, _wire) = fake::window();
        theme::install(&app.ctx);
        app.stored.look.layout = crate::look::Layout::Studio;
        app.show_project(Some("p".into()));
        app.show_project(Some("q".into()));
        app.show_all_projects(true);
        (0..3).for_each(|_| draw(&mut app, Vec::new()));
        assert_eq!((app.rail_width(), app.top_height()), (0.0, TABS));
        let first = LIGHTS + if cfg!(target_os = "macos") { 36.0 } else { 78.0 };
        let homes = usize::from(app.laptop.is_some()) as f32;
        click(&mut app, first + (1.0 + homes) * (BARE + GAP) + 20.0);
        assert!(app.stored.one_project);
        assert_eq!(app.stored.active.as_deref(), Some(app.stored.tabs[0].id.as_str()));
        click(&mut app, first + 18.0);
        assert!(!app.stored.one_project, "all agents again");
        // The button before them puts the list away.
        click(&mut app, first - 22.0);
        assert!(!app.has_list());
        click(&mut app, first - 22.0);
        assert!(app.has_list());
    }
}
