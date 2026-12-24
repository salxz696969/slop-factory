//! The strip along the top with a tab for each project, the heading above a thread, and the
//! strip along the bottom.

use crate::actions::Question;
use crate::app::App;
use crate::model::Project;
use crate::theme::{self, CANVAS, Icon, MUTED, TEXT, icons, mix, sm, tint, xs};
use eframe::egui::{self, Color32, Rect, Response, Sense, Ui, Vec2, pos2, vec2};

/// A square button without a frame, as `ghost` in the web app.
pub fn icon_button(ui: &Ui, rect: Rect, name: &str, icon: Icon, size: f32, color: Color32) -> Response {
    let response = ui.interact(rect, ui.scope_id().with(("icon", name)), Sense::click());
    if response.hovered() {
        theme::fill(ui.painter(), rect, 8.0, theme::HOVER);
    }
    icon.draw(ui.painter(), rect.center(), size, if response.hovered() { TEXT } else { color });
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

fn monogram(name: &str) -> String {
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

    /// The picture of a project: two letters on a tile, or a laptop.
    pub fn project_icon(&self, ui: &Ui, rect: Rect, project: &str) {
        if self.is_laptop(project) {
            icons::LAPTOP.draw(ui.painter(), rect.center(), rect.width(), MUTED);
            return;
        }
        let Some(project) = self.shell.project(project) else { return };
        let (color, letters) = identity(project);
        theme::fill(ui.painter(), rect, rect.width() / 4.0, tint(color, 0.14));
        let size = rect.width() * 0.59;
        let letters = sm(color).size(size, size).weight(700.0).mono().lay(ui.painter(), &letters, f32::INFINITY);
        let at = rect.center() - letters.size() / 2.0;
        ui.painter().galley(at, letters, color);
    }

    pub fn project_name(&self, project: &str) -> String {
        if self.is_laptop(project) {
            return "My laptop".into();
        }
        self.shell.project(project).map(|project| project.title.clone()).unwrap_or_default()
    }

    pub fn project_bar(&mut self, ui: &mut Ui, area: Rect) {
        let color = self.stored.active.as_deref().and_then(|id| self.shell.project(id)).map(|it| identity(it).0);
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
        let mut left = 46.0;
        let laptop = self.laptop.clone().unwrap_or_default();
        let waiting = self.shell.waiting(&laptop);
        let active = self.stored.active.is_none();
        let (response, width) = self.tab(ui, left, None, &laptop, "My laptop", waiting, active);
        if response.clicked() {
            self.show_project(None);
        }
        left += width + 4.0;
        for project in self.stored.tabs.clone() {
            let name = self.project_name(&project);
            let waiting = self.shell.waiting(&project);
            let active = self.stored.active.as_ref() == Some(&project);
            let (response, width) = self.tab(ui, left, Some(24.0), &project, &name, waiting, active);
            if response.middle_clicked() {
                self.close_tab(&project);
            } else if response.clicked() {
                self.show_project(Some(project.clone()));
            }
            let more = square(left + width - 24.0, 10.5, 24.0);
            let dim = tint(MUTED, 0.6);
            let menu = icon_button(ui, more, &format!("Options for {name}"), icons::CHEVRON_DOWN, 14.0, dim);
            egui::Popup::menu(&menu).show(|ui| self.tab_menu(ui, &project));
            left += width + 4.0;
        }
        let plus = icon_button(ui, square(left, 8.5, 28.0), "Add a project to this window", icons::PLUS, 16.0, MUTED);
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
            theme::fill(painter, rect, 8.0, tint(CANVAS, 0.6));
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
            self.show_project(next);
        }
    }

    fn tab_menu(&mut self, ui: &mut Ui, project: &str) {
        ui.set_width(248.0);
        if menu_item(ui, Some(icons::X), "Close tab").clicked() {
            self.close_tab(project);
        }
        if self.stored.tabs.len() > 1 && menu_item(ui, Some(icons::FOLDER), "Close other tabs").clicked() {
            self.stored.tabs = vec![project.to_owned()];
            self.show_project(Some(project.to_owned()));
        }
        if menu_item(ui, Some(icons::TRASH_2), "Remove project").clicked() {
            let title = self.project_name(project);
            self.question = Some(Question::RemoveProject { id: project.to_owned(), title });
        }
    }

    fn project_menu(&mut self, ui: &mut Ui) {
        ui.set_width(248.0);
        if menu_item(ui, Some(icons::FOLDER_PLUS), "New project…").clicked() {
            self.open_add_project();
        }
        let shown = |id: &str| self.is_laptop(id) || self.stored.tabs.iter().any(|tab| tab == id);
        let others: Vec<_> = self
            .shell
            .projects
            .iter()
            .filter(|project| project.archived_at.is_none() && !shown(&project.id))
            .map(|project| (project.id.clone(), project.title.clone()))
            .collect();
        if others.is_empty() {
            return;
        }
        menu_label(ui, "Open a project in this window");
        for (id, title) in others {
            let response = menu_item(ui, None, &title);
            self.project_icon(ui, square(response.rect.left() + 8.0, response.rect.center().y - 8.0, 16.0), &id);
            if response.clicked() {
                self.show_project(Some(id));
            }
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
        let title = match self.open_thread() {
            Some(thread) => thread.title.clone(),
            None => "New thread".into(),
        };
        sm(TEXT).weight(500.0).within(ui.painter(), pos2(x, line), &title, area.right() - x - 60.0);
    }

    pub fn footer(&mut self, ui: &mut Ui, area: Rect) {
        let painter = ui.painter();
        theme::fill(painter, area, 0.0, theme::SURFACE);
        theme::rule(painter, area.left(), area.right(), area.top(), theme::BORDER);
        let line = area.top() + 9.5;
        if self.host.total > 0.0 {
            let used = self.host.total - self.host.free;
            let share = (used / self.host.total) as f32;
            let full = (share * 100.0).round() >= 90.0;
            let (bar, number) = if full { (theme::ERROR, theme::ERROR_TEXT) } else { (theme::SUCCESS, TEXT) };
            let mut x = area.left() + 16.0;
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
                xs(TEXT).weight(600.0).at(painter, pos2(x, line), &format!("{:.0}%", cpu * 100.0));
            }
        }
        if let Some(usage) = self.plan_usage() {
            let text = xs(MUTED).lay(painter, &usage, area.width() / 2.0);
            painter.galley(pos2(area.right() - 16.0 - text.size().x, line), text, MUTED);
        }
    }

    /// What is left of the plan of the account in use, or why it is not known.
    fn plan_usage(&self) -> Option<String> {
        let instance = match self.open_thread() {
            Some(thread) => thread.provider_instance_id.clone(),
            None => self.new_model().instance_id,
        };
        let limits = &self.config.provider(&instance)?["usageLimits"];
        if limits.is_null() {
            return None;
        }
        let name = self.config.account_name(&instance);
        let given = limits["unavailable"]["message"].as_str();
        let windows = limits["windows"].as_array().map(Vec::as_slice).unwrap_or_default();
        let notice = match limits["unavailable"]["reason"].as_str() {
            Some("unsupported") => given.unwrap_or("This account has no subscription limits.").to_owned(),
            Some("probeFailed") => given.unwrap_or("Could not read limits.").to_owned(),
            _ if windows.is_empty() => "No limits reported.".into(),
            _ => {
                let shown = windows.iter().take(2).filter_map(|window| {
                    let used = window["usedPercent"].as_f64()?;
                    Some(format!("{} {used:.0}% used", window["label"].as_str()?))
                });
                shown.collect::<Vec<_>>().join(", ")
            }
        };
        Some(format!("{name}: {notice}"))
    }
}

pub fn menu_label(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    xs(MUTED).weight(500.0).within(ui.painter(), rect.min + vec2(8.0, 6.0), text, rect.width() - 16.0);
}

/// One line of a menu. Without an icon its place stays empty for a picture.
pub fn menu_item(ui: &mut Ui, icon: Option<Icon>, text: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    if response.hovered() {
        theme::fill(ui.painter(), rect, 6.0, theme::HOVER);
    }
    if let Some(icon) = icon {
        icon.at(ui.painter(), rect.min + vec2(8.0, 7.0), 16.0, MUTED);
    }
    sm(TEXT).within(ui.painter(), rect.min + vec2(32.0, 5.0), text, rect.width() - 40.0);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(title: &str) -> Project {
        Project { title: title.into(), ..Project::default() }
    }

    #[test]
    fn a_project_gets_the_letters_and_color_of_the_web_app() {
        assert_eq!(identity(&named("demo-app")), (theme::VIOLET, "DA".into()));
        assert_eq!(identity(&named("notes")), (theme::rgb(0xff6467), "NS".into()));
        assert_eq!(monogram("web2 app"), "W2");
        assert_eq!(monogram("--"), "PR");
    }
}
