//! The strip at the left edge of the window: all agents, a button for each open project, and what belongs to the whole
//! window. A project can be dragged up and down, into another window, or out into a window of its own.

use crate::app::App;
use crate::bar::{HOME, icon_control, square};
use crate::pages::Sheet;
use crate::peek::Keyed;
use crate::reader::Hint;
use crate::stored::ProjectTab;
use crate::tab_drag::{ActiveCrossDrag, PendingDrop, WindowMetrics, to_screen_phys};
use crate::theme::{self, icons, sm, tint, xs};
use eframe::egui::{self, Color32, Rect, Response, Sense, Ui, ViewportId, pos2, vec2};
use std::sync::PoisonError;

pub const RAIL: f32 = 80.0;
/// A button with its picture and its name.
const WIDE: f32 = 64.0;
const HIGH: f32 = 54.0;
const GAP: f32 = 5.0;
/// The buttons at the lower end.
const FOOT: f32 = 128.0;

/// What stands above the first button: the three lights of a Mac, or Stack.
pub const TOP: f32 = if cfg!(target_os = "macos") { 46.0 } else { 56.0 };

struct Entry<'a> {
    id: &'a str,
    name: &'a str,
    about: String,
    waiting: usize,
    chosen: bool,
    running: bool,
    /// The color of the project while several share the chat.
    accent: Option<Color32>,
    moves: bool,
}

/// The last word of a name, as the first ones are often the same in all projects.
fn brief(name: &str) -> &str {
    let last = name.split_whitespace().next_back().unwrap_or(name);
    if last.starts_with('(') || last.chars().count() < 3 { name } else { last }
}

impl App {
    /// Moves the window when an empty part of its upper edge is dragged, where the title bar of a Mac would be.
    pub fn drags_window(&self, ui: &Ui, rect: Rect) {
        if !cfg!(target_os = "macos") {
            return;
        }
        let id = ui.scope_id().with(("window", rect.min.x.round() as i32, rect.min.y.round() as i32));
        let response = ui.interact(rect, id, Sense::click_and_drag());
        if response.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if response.double_clicked() {
            let full = ui.input(|input| input.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!full));
        }
    }

    /// Shows the agents of all projects, or only those of the project in front.
    pub fn show_all_projects(&mut self, all: bool) {
        self.stored.one_project = !all;
        self.choosing = false;
        self.show_list();
    }

    pub fn rail(&mut self, ui: &mut Ui, area: Rect) {
        crate::scene::panel(ui.painter(), area);
        crate::glass::seam(ui.painter(), area.right() - 1.0, area.top(), area.bottom());
        self.drags_window(ui, area);
        if !cfg!(target_os = "macos") {
            self.app_button(ui, Rect::from_min_size(area.min + vec2((RAIL - 40.0) / 2.0, 8.0), vec2(40.0, 40.0)));
        }
        self.rail_foot(ui, area.with_min_y(area.bottom() - FOOT));

        let room = Rect::from_min_max(area.min + vec2(0.0, TOP), pos2(area.right() - 1.0, area.bottom() - FOOT));
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(room));
        egui::ScrollArea::vertical()
            .id_salt("projects")
            .auto_shrink(false)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut inside, |ui| self.projects(ui, area, room));
    }

    /// Without a menu bar the menu of the program is behind Stack.
    pub fn app_button(&mut self, ui: &mut Ui, rect: Rect) {
        let response = ui.interact(rect, ui.scope_id().with("app menu"), Sense::click());
        crate::keyboard::named(ui, &response, "Menu");
        if response.hovered() {
            theme::fill(ui.painter(), rect, 10.0, theme::hover());
        }
        crate::mascot::paint(ui, rect.center(), 34.0, crate::mascot::Scene::Hello);
        crate::keyboard::ring(ui.painter(), &response, 10.0);
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        egui::Popup::menu(&response).frame(crate::title_menu::frame()).show(|ui| {
            ui.set_width(228.0);
            self.app_lines(ui);
        });
    }

    /// What there is for the whole window and has no button of its own.
    pub fn app_lines(&mut self, ui: &mut Ui) {
        let lines = [
            (icons::SEARCH, "Search everything", "commandPalette.toggle"),
            (icons::LIGHTBULB, "Ideas", "idea.write"),
            (icons::MESSAGE_CIRCLE_QUESTION_MARK, "Keyboard shortcuts", "shortcuts.open"),
            (icons::APP_WINDOW, "New window", "window.new"),
        ];
        for (icon, name, command) in lines {
            if crate::title_menu::line(ui, icon, name, &self.shortcuts.label(command), false) {
                self.log_command(command, None);
                self.run_command(ui, command);
                ui.close();
            }
        }
    }

    fn rail_foot(&mut self, ui: &mut Ui, area: Rect) {
        let left = area.center().x - 17.0;
        let limits = square(left, area.top() + 6.0, 34.0);
        self.limits_button(ui, limits);
        for (place, (sheet, icon, command)) in
            [(Sheet::Activity, icons::ACTIVITY, "activity.open"), (Sheet::Settings, icons::SETTINGS, "settings.open")]
                .into_iter()
                .enumerate()
        {
            let rect = square(left, area.top() + 45.0 + place as f32 * 39.0, 34.0);
            if icon_control(ui, rect, sheet.name(), icon, 18.0, theme::icon())
                .keys(self, sheet.name(), command)
                .clicked()
            {
                self.open_sheet(sheet);
            }
            if sheet == Sheet::Settings {
                // A release of T3 Code was reviewed. The settings lead to its page.
                let id = ui.scope_id().with("news");
                let news = crate::motion::shows(ui.ctx(), id, self.has_upstream_news(), crate::motion::NOTE);
                ui.painter().circle_filled(rect.right_top() + vec2(-7.0, 7.0), 3.0, tint(theme::primary(), news));
            }
        }
    }

    fn projects(&mut self, ui: &mut Ui, area: Rect, room: Rect) {
        let all = !self.stored.one_project;
        let tabs = self.stored.tabs.clone();
        let laptop = self.laptop.clone().unwrap_or_default();
        let has_home = !laptop.is_empty();
        let shared = self.main_chat_projects();
        let first = 1 + usize::from(has_home);
        let count = first + tabs.len() + 1;
        let height = count as f32 * (HIGH + GAP) + 10.0;
        let (canvas, _) = ui.allocate_exact_size(vec2(room.width(), height), Sense::hover());
        let place = |number: usize| {
            let top = canvas.top() + 2.0 + number as f32 * (HIGH + GAP);
            Rect::from_min_size(pos2(area.center().x - WIDE / 2.0, top), vec2(WIDE, HIGH))
        };

        let under = ui.painter().add(egui::Shape::Noop);
        let mut front = None;
        let waiting = self.waiting_threads();
        let about = "The agents of all projects".to_owned();
        let entry =
            Entry { id: "all", name: "All", about, waiting, chosen: all, running: false, accent: None, moves: false };
        if self.entry(ui, place(0), entry, None).keys(self, "All agents", "sidebar.toggle").clicked() {
            if all && self.sees_list() {
                self.log_command("sidebar.toggle", None);
                self.toggle_list();
            } else {
                self.show_all_projects(true);
            }
        }
        if all {
            front = Some(place(0));
        }
        if has_home {
            let chosen = self.stored.active.is_none() && !all;
            if chosen {
                front = Some(place(1));
            }
            let entry = Entry {
                id: "home",
                name: HOME,
                about: HOME.into(),
                waiting: self.shell.waiting(&laptop),
                chosen,
                running: self.tab_has_running_thread(&laptop, self.stored.open.get(&laptop).map(String::as_str)),
                accent: None,
                moves: false,
            };
            if self.entry(ui, place(1), entry, Some(&laptop)).clicked() {
                self.press_project(None, chosen);
            }
        }

        let centers: Vec<f32> = (0..tabs.len()).map(|number| place(first + number).center().y).collect();
        self.note_strip(ui, area, &centers, false);
        self.dragged_tab(ui, &tabs, &centers, room, area);

        for (number, tab) in tabs.iter().enumerate() {
            let name = self.tab_label(&tab.id);
            let chosen = !all && self.stored.active.as_deref() == Some(tab.id.as_str());
            let thread = if chosen { self.open.as_deref() } else { self.thread_of_tab(tab) };
            let entry = Entry {
                id: &tab.id,
                name: &name,
                about: self.tab_tooltip(tab, &name),
                waiting: self.shell.waiting(&tab.project),
                chosen,
                running: self.tab_has_running_thread(&tab.project, thread),
                accent: (shared.len() > 1 && shared.contains(&tab.project))
                    .then(|| self.project_accent_color(&tab.project)),
                moves: true,
            };
            let rect = place(first + number);
            if !chosen && self.is_together(&tab.project) {
                crate::key::still(ui.painter(), rect, 11.0, tint(theme::text(), 0.07));
            }
            if chosen {
                front = Some(rect);
            }
            if chosen && self.seen_project.as_deref() != Some(tab.id.as_str()) {
                ui.scroll_to_rect(rect.expand(GAP), None);
                self.seen_project = Some(tab.id.clone());
            }
            let response = self.entry(ui, rect, entry, Some(&tab.project));
            self.tab_pressed(ui, &response, &tab.id, chosen);
        }
        if let Some(front) = front {
            let rect = crate::motion::glide(ui, ui.scope_id().with("project in front"), canvas.min, front);
            crate::motion::lay_under(ui, under, |painter| {
                crate::key::still(painter, rect, 11.0, tint(theme::text(), 0.13));
            });
        }
        if let Some(slot) = self.drop_slot(ui) {
            let above = place(first + slot);
            let line = Rect::from_min_size(pos2(above.left(), above.top() - GAP / 2.0 - 1.5), vec2(WIDE, 3.0));
            theme::fill(ui.painter(), line, 1.5, theme::focus_line());
        }

        let next = first + tabs.len();
        let plus = place(next);
        let plus = square(plus.center().x - 17.0, plus.top() + 4.0, 34.0);
        self.open_project_button(ui, plus);
    }

    pub fn open_project_button(&mut self, ui: &mut Ui, place: Rect) {
        let plus = icon_control(ui, place, "Open a project", icons::PLUS, 18.0, theme::muted());
        let plus = plus.keys(self, "Open a project", "tab.new");
        if plus.clicked() {
            self.log_command("tab.new", None);
            self.new_tab();
        }
        let menu = egui::Popup::context_menu(&plus).frame(crate::title_menu::frame());
        menu.show(|ui| self.project_menu(ui));
    }

    /// What the mouse does with a project: it shows, closes, moves, or opens its menu.
    pub fn tab_pressed(&mut self, ui: &mut Ui, response: &Response, tab: &str, chosen: bool) {
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.tab_drag = Some(tab.to_owned());
            ui.ctx().request_repaint();
        }
        if response.middle_clicked() {
            self.close_tab_by_id(tab);
            self.log_command("project.close", None);
        } else if response.clicked() {
            self.press_project(Some(tab.to_owned()), chosen);
        }
        let menu = egui::Popup::context_menu(response);
        menu.frame(crate::title_menu::frame()).show(|ui| self.tab_menu(ui, tab));
    }

    /// The other windows look here where a project can be put down. `centers` are the middles along the strip.
    pub fn note_strip(&self, ui: &Ui, strip: Rect, centers: &[f32], across: bool) {
        let ppp = ui.ctx().pixels_per_point();
        let (inner, minimized) = ui.input(|input| {
            let viewport = input.viewport();
            (viewport.inner_rect, viewport.minimized.unwrap_or(false))
        });
        let Some(inner) = inner else { return };
        let start = if across { inner.min.x } else { inner.min.y };
        let metrics = WindowMetrics {
            strip_phys: Rect::from_min_max(
                to_screen_phys(inner, strip.min, ppp),
                to_screen_phys(inner, strip.max, ppp),
            ),
            across,
            ppp,
            tab_centers_phys: centers.iter().map(|center| (start + center) * ppp).collect(),
            minimized,
        };
        let mut cross = self.cross_drag.lock().unwrap_or_else(PoisonError::into_inner);
        cross.windows.insert(ui.ctx().viewport_id(), metrics);
    }

    /// Before which project of this window the one under the mouse would be put down.
    pub fn drop_slot(&self, ui: &Ui) -> Option<usize> {
        let cross = self.cross_drag.lock().unwrap_or_else(PoisonError::into_inner);
        let (window, slot) = cross.active.as_ref()?.target?;
        (window == ui.ctx().viewport_id()).then_some(slot)
    }

    /// A second press on the project in front hides the list, as a press on the button of a view does.
    pub fn press_project(&mut self, tab: Option<String>, chosen: bool) {
        let project = tab.as_ref().map(|id| self.stored.tab(id).map(|tab| tab.project.clone()));
        let project = project.unwrap_or_else(|| self.laptop.clone());
        if self.stored.active != tab && project.as_ref().is_some_and(|id| self.show_with_others(id)) {
            return;
        }
        if let Some(project) = project.filter(|id| self.is_together(id)) {
            let focused = self.focused_thread().and_then(|pane| self.project_of_pane(pane));
            if focused.as_ref() != Some(&project) {
                return self.focus_project(&project);
            }
        }
        if chosen && self.sees_list() {
            self.log_command("sidebar.toggle", None);
            return self.toggle_list();
        }
        if self.stored.active != tab {
            self.show_tab(tab);
        }
        self.show_all_projects(false);
    }

    pub fn thread_of_tab<'a>(&'a self, tab: &'a ProjectTab) -> Option<&'a str> {
        let usual = || self.stored.open.get(&tab.project).map(String::as_str);
        tab.thread.as_deref().or_else(|| (!tab.is_distinct()).then(usual).flatten())
    }

    /// What the mouse says on a project, with the thread that opens there.
    pub fn tab_tooltip(&self, tab: &ProjectTab, label: &str) -> String {
        let front = self.stored.active.as_deref() == Some(tab.id.as_str());
        let thread = if front { self.open.as_deref() } else { self.thread_of_tab(tab) };
        let title = thread.and_then(|id| self.shell.threads.get(id)).map(|thread| thread.title.trim());
        let mut words = match title.filter(|title| !title.is_empty()) {
            Some(title) => format!("{label} — {title}"),
            None => label.to_owned(),
        };
        let keys = self.tab_keys();
        if !keys.is_empty() {
            words.push_str(&format!("\n{keys} switch projects"));
        }
        words
    }

    fn entry(&self, ui: &Ui, rect: Rect, entry: Entry, project: Option<&str>) -> Response {
        let sense = if entry.moves { Sense::click_and_drag() } else { Sense::click() };
        let since = crate::motion::mark(ui);
        let response = ui.interact(rect, ui.scope_id().with(("project", entry.id)), sense);
        let painter = ui.painter();
        let near = crate::motion::lit(ui, &response, response.hovered());
        if near > 0.0 && !entry.chosen {
            theme::fill(painter, rect, 11.0, theme::hover().gamma_multiply(near));
        }
        let icon = Rect::from_center_size(pos2(rect.center().x, rect.top() + 21.0), vec2(27.0, 27.0));
        let ink = if entry.chosen { theme::text() } else { theme::muted() };
        match project {
            None if entry.id == "all" => icons::MESSAGE_CIRCLE.draw(painter, icon.center(), 21.0, ink),
            None => icons::PLUS.draw(painter, icon.center(), 21.0, ink),
            Some(project) if self.is_laptop(project) => icons::LAPTOP.draw(painter, icon.center(), 21.0, ink),
            Some(project) => self.project_tile(ui, icon, project),
        }
        if let Some(accent) = entry.accent {
            let bar = Rect::from_min_size(rect.min + vec2(0.0, 12.0), vec2(3.0, rect.height() - 24.0));
            painter.rect_filled(bar, 1.5, accent);
        }
        if entry.running {
            painter.circle_filled(icon.left_bottom() + vec2(1.0, -1.0), 5.0, self.shades().strip);
            painter.circle_filled(icon.left_bottom() + vec2(1.0, -1.0), 3.5, theme::info());
        }
        let name = xs(if entry.chosen { theme::text() } else { theme::muted() }).size(11.0, 14.0).weight(500.0);
        let words = name.lay(painter, brief(entry.name), WIDE - 6.0);
        painter.galley(pos2(rect.center().x - words.size().x / 2.0, rect.top() + 37.0), words, theme::text());
        if entry.waiting > 0 {
            let color = theme::meter_warning();
            let ink = if theme::luminance(color) > 0.35 { theme::rgb(0x221500) } else { Color32::WHITE };
            let count = sm(ink).size(10.5, 12.0).weight(700.0).lay(painter, &entry.waiting.min(99).to_string(), 40.0);
            let wide = (count.size().x + 9.0).max(16.0);
            let badge = Rect::from_center_size(icon.right_top() + vec2(3.0, 1.0), vec2(wide, 16.0));
            painter.rect_filled(badge, 8.0, color);
            painter.galley(badge.center() - count.size() / 2.0, count, ink);
        }
        crate::keyboard::ring(painter, &response, 11.0);
        crate::motion::press(ui, &response, since);
        let (enabled, chosen, name) = (ui.is_enabled(), entry.chosen, entry.name.to_owned());
        response.widget_info(move || egui::WidgetInfo::selected(egui::Role::Tab, enabled, chosen, &name));
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if entry.id == "all" { response } else { response.hint(entry.about) }
    }

    /// Follows a project under the mouse, in this window and over the others.
    pub fn dragged_tab(&mut self, ui: &mut Ui, tabs: &[ProjectTab], centers: &[f32], room: Rect, area: Rect) {
        let across = area.width() > area.height();
        let Some(id) = self.tab_drag.as_ref() else { return };
        let number = tabs.iter().position(|tab| &tab.id == id);
        let (down, mouse, copy, inner_rect) = ui.input(|input| {
            (
                input.pointer.primary_down(),
                input.pointer.latest_pos(),
                input.modifiers.ctrl || input.modifiers.command,
                input.viewport().inner_rect,
            )
        });
        let Some(number) = number else {
            self.clear_cross_drag(ui.ctx());
            self.tab_drag = None;
            return;
        };
        let my_viewport = ui.ctx().viewport_id();
        let ppp = ui.ctx().pixels_per_point();
        if !down {
            self.drop_tab(ui.ctx(), number);
            return;
        }
        // Pointer events can pause outside the source window while Windows still moves the cursor.
        #[cfg(all(windows, not(test)))]
        let mouse = inner_rect
            .zip(crate::webview::cursor_position())
            .map(|(inner, (x, y))| pos2(x as f32 / ppp, y as f32 / ppp) - inner.min.to_vec2())
            .or(mouse);
        let Some(mouse) = mouse else { return };
        ui.ctx().set_cursor_icon(if copy { egui::CursorIcon::Copy } else { egui::CursorIcon::Grabbing });
        let local = area.expand2(vec2(26.0, 16.0)).contains(mouse).then(|| {
            let pull = if across {
                0.0
            } else {
                (mouse.y - room.bottom() + 24.0).max(0.0) - (room.top() + 24.0 - mouse.y).max(0.0)
            };
            if pull != 0.0 {
                let step = vec2(0.0, -pull.clamp(-12.0, 12.0));
                ui.scroll_with_delta_animation(step, egui::style::ScrollAnimation::none());
            }
            (my_viewport, crate::tab_drag::insertion_index(centers, if across { mouse.x } else { mouse.y }))
        });
        let screen_phys =
            inner_rect.map_or(pos2(mouse.x * ppp, mouse.y * ppp), |inner| to_screen_phys(inner, mouse, ppp));
        let screen_points = inner_rect.map_or(mouse, |inner| inner.min + mouse.to_vec2());
        let color =
            self.shell.project(&tabs[number].project).map_or(theme::primary(), |project| self.project_color(project));
        let label = self.tab_label(&tabs[number].id);
        let tab_width = sm(theme::text()).weight(600.0).lay(ui.painter(), &label, 240.0).size().x + 62.0;
        let (target, prev_target) = {
            let mut cross = self.cross_drag.lock().unwrap_or_else(PoisonError::into_inner);
            let prev = cross.active.as_ref().and_then(|a| a.target);
            let target = local.or_else(|| cross.find_target(my_viewport, screen_phys));
            cross.active =
                Some(ActiveCrossDrag { source: my_viewport, label, color, tab_width, copy, screen_points, target });
            (target, prev)
        };
        if let Some((prev, _)) = prev_target
            && target.map(|(v, _)| v) != Some(prev)
        {
            ui.ctx().request_repaint_of(prev);
        }
        if let Some((target_vp, _)) = target {
            ui.ctx().request_repaint_of(target_vp);
        }
        if target != prev_target
            && (target.is_some_and(|(v, _)| v != my_viewport) || prev_target.is_some_and(|(v, _)| v != my_viewport))
        {
            crate::webview::redraw_other_windows();
        }
        ui.ctx().request_repaint();
    }

    fn drop_tab(&mut self, ctx: &egui::Context, number: usize) {
        let Some(tab_id) = self.tab_drag.take() else { return };
        let source = ctx.viewport_id();
        let mut cross = self.cross_drag.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(active) = cross.active.take() else { return };
        let copy = active.copy;
        match active.target {
            Some((target, slot)) if target == source => {
                drop(cross);
                let from = if copy {
                    if self.duplicate_tab(&tab_id).is_none() {
                        return;
                    }
                    number + 1
                } else {
                    number
                };
                let tab = self.stored.tabs.remove(from);
                let at = slot - usize::from(!copy && slot > number);
                self.stored.tabs.insert(at.min(self.stored.tabs.len()), tab);
            }
            Some((target, insert_at)) => {
                cross.pending = Some(PendingDrop::Merge { source, target, tab_id, insert_at, copy });
                ctx.request_repaint_of(target);
                crate::webview::redraw_other_windows();
            }
            None => {
                drop(cross);
                self.tab_drag = Some(tab_id.clone());
                let put = self.drop_project_over_chat(ctx);
                self.tab_drag = None;
                if put {
                    return;
                }
                let mut cross = self.cross_drag.lock().unwrap_or_else(PoisonError::into_inner);
                let pos_points = active.screen_points;
                cross.pending = Some(PendingDrop::Detach { source, tab_id, copy, pos_points });
            }
        }
        ctx.request_repaint_of(ViewportId::ROOT);
    }

    fn clear_cross_drag(&self, ctx: &egui::Context) {
        let my_viewport = ctx.viewport_id();
        let prev_target = {
            let mut cross = self.cross_drag.lock().unwrap_or_else(PoisonError::into_inner);
            if cross.active.as_ref().is_some_and(|a| a.source == my_viewport) {
                cross.active.take().and_then(|a| a.target.map(|(v, _)| v))
            } else {
                None
            }
        };
        if let Some(prev) = prev_target {
            ctx.request_repaint_of(prev);
            if prev != my_viewport {
                crate::webview::redraw_other_windows();
            }
        }
        ctx.request_repaint_of(ViewportId::ROOT);
    }

    pub fn cancel_tab_drag(&mut self) -> bool {
        if self.tab_drag.take().is_none() {
            return false;
        }
        self.clear_cross_drag(&self.ctx);
        true
    }

    fn tab_keys(&self) -> String {
        let back = self.shortcuts.label("project.previous");
        let next = self.shortcuts.label("project.next");
        [back, next].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" / ")
    }

    /// The two ways to a project.
    fn project_menu(&mut self, ui: &mut Ui) {
        ui.set_width(228.0);
        let ways = [
            (icons::FOLDER_OPEN, "Existing project\u{2026}", "project.existing"),
            (icons::FOLDER_PLUS, "Open folder\u{2026}", "project.folder"),
        ];
        for (icon, name, command) in ways {
            if crate::title_menu::line(ui, icon, name, &self.shortcuts.label(command), false)
                && self.run_command(ui, command)
            {
                self.log_command(command, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Project;
    use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2};

    /// Draws the window with these events, and gives the places of the projects.
    fn drawn(app: &mut App, time: &mut f64, events: Vec<Event>) -> Vec<Rect> {
        *time += 0.3;
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0)));
        let input = egui::RawInput { screen_rect, events, time: Some(*time), ..Default::default() };
        let ctx = app.ctx.clone();
        ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        let first = 1 + usize::from(app.laptop.is_some());
        let place = |number: usize| {
            let top = TOP + 2.0 + (first + number) as f32 * (HIGH + GAP);
            Rect::from_min_size(pos2((RAIL - WIDE) / 2.0, top), vec2(WIDE, HIGH))
        };
        (0..app.stored.tabs.len()).map(place).collect()
    }

    fn press(pos: Pos2, button: PointerButton, pressed: bool) -> Vec<Event> {
        let modifiers = Modifiers::NONE;
        vec![Event::PointerMoved(pos), Event::PointerButton { pos, button, pressed, modifiers }]
    }

    fn with_projects() -> App {
        let (mut app, _wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        let first = app.shell.projects[0].clone();
        for id in ["r", "s"] {
            let title = format!("project {id}");
            app.shell.projects.push(Project { id: id.into(), title, ..first.clone() });
        }
        app.stored.tabs = ["p", "q", "r", "s"].map(ProjectTab::of).to_vec();
        app.stored.set_draft("a", "not sent".into());
        app
    }

    #[test]
    fn a_name_is_short_in_the_strip() {
        assert_eq!(["Moon Bakery", "web", "Phase 2", "Shop (2)"].map(brief), ["Bakery", "web", "Phase 2", "Shop (2)"]);
    }

    #[test]
    fn a_project_closes_with_a_middle_click_and_keeps_what_was_written() {
        let (mut app, mut time) = (with_projects(), 0.0);
        let threads = app.shell.threads.len();
        let at = drawn(&mut app, &mut time, Vec::new())[0].center();
        drawn(&mut app, &mut time, vec![Event::PointerMoved(at)]);
        drawn(&mut app, &mut time, press(at, PointerButton::Middle, true));
        drawn(&mut app, &mut time, press(at, PointerButton::Middle, false));
        assert_eq!((app.stored.tabs.len(), app.stored.active_project()), (3, Some("q")));
        assert_eq!((app.shell.threads.len(), app.stored.draft("a")), (threads, "not sent"));
    }

    #[test]
    fn a_press_on_a_project_shows_its_agents_and_all_brings_back_the_others() {
        let (mut app, mut time) = (with_projects(), 0.0);
        let primary = PointerButton::Primary;
        let mut click = |app: &mut App, at: Pos2| {
            for events in [vec![Event::PointerMoved(at)], press(at, primary, true), press(at, primary, false)] {
                drawn(app, &mut time, events);
            }
        };
        let places = drawn(&mut app, &mut 0.0, Vec::new());
        assert_eq!(app.list_projects(), app.sidebar_projects());
        click(&mut app, places[1].center());
        assert_eq!((app.stored.active_project(), app.list_projects().as_slice()), (Some("q"), &["q".to_owned()][..]));
        // Once more hides the list, and again shows it.
        click(&mut app, places[1].center());
        assert!(!app.sees_list());
        click(&mut app, places[1].center());
        assert!(app.sees_list());
        click(&mut app, pos2(RAIL / 2.0, TOP + 20.0));
        assert_eq!((app.stored.active_project(), app.list_projects().len()), (Some("q"), app.sidebar_projects().len()));
    }

    #[test]
    fn projects_keep_their_places_until_drop_and_escape_cancels() {
        let primary = PointerButton::Primary;
        for escapes in [false, true] {
            let (mut app, mut time) = (with_projects(), 0.0);
            let places = drawn(&mut app, &mut time, Vec::new());
            let from = places[0].center();
            drawn(&mut app, &mut time, press(from, primary, true));
            let mut to = |app: &mut App, y: f32| {
                (0..2).for_each(|_| drop(drawn(app, &mut time, vec![Event::PointerMoved(pos2(40.0, y))])));
                assert_eq!(app.stored.tab_projects(), ["p", "q", "r", "s"]);
            };
            // A small movement is still a click.
            to(&mut app, from.y + 3.0);
            to(&mut app, places[1].center().y + 24.0);
            to(&mut app, 790.0);
            to(&mut app, 0.0);
            to(&mut app, places[2].center().y + 5.0);
            if escapes {
                let (key, modifiers) = (Key::Escape, Modifiers::NONE);
                let key = Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
                drawn(&mut app, &mut time, vec![key]);
            }
            drawn(&mut app, &mut time, press(pos2(40.0, places[2].center().y + 5.0), primary, false));
            drawn(&mut app, &mut time, Vec::new());
            let wanted = if escapes { ["p", "q", "r", "s"] } else { ["q", "r", "p", "s"] };
            assert_eq!(
                (app.stored.tab_projects().as_slice(), app.tab_drag.is_none()),
                (&wanted.map(str::to_owned)[..], true)
            );
        }
    }
}
