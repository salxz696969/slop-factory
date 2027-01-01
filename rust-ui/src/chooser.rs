//! The window behind "+": the projects there are, and the ways to a new one.

use crate::app::App;
use crate::composer::button;
use crate::keyboard::field_id;
use crate::palette::{scrim, sheet_frame};
use crate::reader::Hint;
use crate::split::Side;
use crate::theme::{self, icons, sm, xs};
use eframe::egui::{self, Align2, CursorIcon, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};

const WIDE: f32 = 500.0;
const HEAD: f32 = 104.0;
const ROW: f32 = 48.0;
const FOOT: f32 = 58.0;

#[derive(Default)]
pub struct Chooser {
    text: String,
    /// The line that Enter opens.
    place: usize,
}

struct Choice {
    id: String,
    name: String,
    folder: String,
    is_open: bool,
}

impl App {
    /// The projects with these words, the one that was used last first.
    fn projects_to_choose(&self) -> Vec<Choice> {
        let words = self.chooser.text.to_lowercase();
        let home = self.config.home.trim_end_matches(['/', '\\']);
        let choice = |id: String| {
            let project = self.shell.project(&id)?;
            let folder = project.workspace_root.as_str();
            let short = folder.strip_prefix(home).filter(|rest| !home.is_empty() && rest.starts_with(['/', '\\']));
            let choice = Choice {
                name: project.title.clone(),
                folder: short.map_or_else(|| folder.to_owned(), |rest| format!("~{rest}")),
                is_open: self.stored.tabs.iter().any(|tab| tab.project == id),
                id,
            };
            let all = format!("{} {}", choice.name, choice.folder).to_lowercase();
            words.split_whitespace().all(|word| all.contains(word)).then_some(choice)
        };
        self.projects_by_use().into_iter().filter_map(choice).collect()
    }

    fn can_be_beside(&self, project: &str) -> bool {
        self.project_id().is_some_and(|front| front != project) && !self.is_together(project)
    }

    /// Goes to the project where it is open, or opens it.
    fn choose_this(&mut self, project: &str) {
        self.choosing = false;
        if self.stored.tabs.iter().any(|tab| tab.project == project) {
            self.show_project(Some(project.to_owned()));
        } else {
            self.open_new_project_tab(project.to_owned(), None, None);
        }
        self.show_all_projects(false);
    }

    pub fn choose_project(&mut self, ui: &Ui) {
        if !self.choosing {
            self.chooser = Chooser::default();
            return;
        }
        let choices = self.projects_to_choose();
        let screen = ui.ctx().content_rect().size();
        let (wide, rows) = (WIDE.min(screen.x - 32.0), choices.len().max(1) as f32 * ROW);
        let list = rows.min((screen.y - HEAD - FOOT - 80.0).clamp(ROW, ROW * 7.0));
        let (mut chosen, mut beside) = (None, false);
        let mut leaves = None;
        let area =
            egui::Modal::default_area(egui::Id::unique("open a project")).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0));
        let modal = egui::Modal::new(egui::Id::unique("open a project")).frame(sheet_frame(16)).area(area);
        let shown = modal.backdrop_color(scrim()).show(ui.ctx(), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(wide, HEAD + list + FOOT), Sense::hover());
            theme::title(theme::text()).size(18.0, 24.0).label(ui, rect.min + vec2(20.0, 16.0), "Open a project");
            let field = Rect::from_min_size(rect.min + vec2(16.0, 52.0), vec2(wide - 32.0, 36.0));
            theme::fill(ui.painter(), field, 9.0, theme::popup_field());
            icons::SEARCH.draw(ui.painter(), pos2(field.left() + 17.0, field.center().y), 14.0, theme::muted());
            let edit = egui::TextEdit::singleline(&mut self.chooser.text).id(field_id(ui, "project"));
            let edit = edit.frame(egui::Frame::NONE).margin(egui::Margin::ZERO);
            let edit = edit.hint_text("Search").font(sm(theme::text()).format().font_id);
            // The keys of the list go before those of the field.
            let take = |ui: &Ui, modifiers, key| ui.input_mut(|input| input.consume_key(modifiers, key));
            let last = choices.len().saturating_sub(1);
            let mut place = self.chooser.place.min(last);
            let mut follows = false;
            for (key, next) in [(Key::ArrowDown, (place + 1).min(last)), (Key::ArrowUp, place.saturating_sub(1))] {
                if take(ui, Modifiers::NONE, key) {
                    (place, follows) = (next, true);
                }
            }
            let to_side = take(ui, Modifiers::COMMAND, Key::Enter);
            if to_side || take(ui, Modifiers::NONE, Key::Enter) {
                chosen = choices.get(place).map(|choice| choice.id.clone());
                beside = to_side;
            }
            let inside = Rect::from_min_max(field.min + vec2(32.0, 8.0), field.max - vec2(10.0, 8.0));
            let edit = ui.put(inside, edit);
            crate::keyboard::named(ui, &edit, "Search projects");
            if edit.changed() {
                place = 0;
            }
            if ui.memory(|memory| memory.focused()).is_none() {
                edit.request_focus();
            }

            let room = Rect::from_min_size(rect.min + vec2(8.0, HEAD - 8.0), vec2(wide - 16.0, list + 8.0));
            if choices.is_empty() {
                let words = if self.chooser.text.is_empty() { "No projects yet" } else { "No project with this name" };
                let words = sm(theme::muted()).lay(ui.painter(), words, wide - 40.0);
                ui.painter().galley(room.center() - words.size() / 2.0, words, theme::muted());
            }
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(room));
            egui::ScrollArea::vertical().id_salt("projects to open").auto_shrink(false).show(&mut inner, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (number, choice) in choices.iter().enumerate() {
                    let (row, response) = ui.allocate_exact_size(vec2(room.width(), ROW), Sense::click());
                    let row = row.shrink2(vec2(0.0, 1.0));
                    if response.hovered() && ui.input(|input| input.pointer.is_moving()) {
                        place = number;
                    }
                    if number == place {
                        theme::fill(ui.painter(), row, 10.0, theme::hover());
                        if follows {
                            ui.scroll_to_rect(row, None);
                        }
                    }
                    let icon = Rect::from_center_size(pos2(row.left() + 26.0, row.center().y), vec2(26.0, 26.0));
                    self.project_tile(ui, icon, &choice.id);
                    let mut end = row.right() - 12.0;
                    if number == place && self.can_be_beside(&choice.id) {
                        let spot = crate::bar::square(end - 24.0, row.center().y - 14.0, 28.0);
                        let button =
                            crate::bar::icon_button(ui, spot, "Open beside", icons::COLUMNS_2, 15.0, theme::icon());
                        if button.hint("Open beside").clicked() {
                            (chosen, beside) = (Some(choice.id.clone()), true);
                        }
                        end = spot.left() - 8.0;
                    }
                    if choice.is_open {
                        let words = xs(theme::muted()).lay(ui.painter(), "Open", 60.0);
                        end -= words.size().x;
                        ui.painter().galley(pos2(end, row.center().y - words.size().y / 2.0), words, theme::muted());
                        end -= 10.0;
                    }
                    let left = row.left() + 50.0;
                    let name = sm(theme::text()).weight(600.0);
                    name.within(ui.painter(), pos2(left, row.top() + 5.0), &choice.name, end - left);
                    xs(theme::muted()).within(ui.painter(), pos2(left, row.top() + 25.0), &choice.folder, end - left);
                    let enabled = ui.is_enabled();
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &choice.name));
                    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() && chosen.is_none() {
                        chosen = Some(choice.id.clone());
                    }
                }
            });
            self.chooser.place = place;

            let mut left = rect.left() + 16.0;
            let top = rect.bottom() - FOOT + 12.0;
            let ways =
                [("Open folder\u{2026}", 118.0), ("Clone from Git\u{2026}", 134.0), ("New project\u{2026}", 118.0)];
            let count = if self.config.new_projects.is_empty() { 2 } else { 3 };
            for (number, (name, width)) in ways.into_iter().take(count).enumerate() {
                let place = Rect::from_min_size(pos2(left, top), vec2(width, 32.0));
                if button(ui, place, name, name, false).clicked() {
                    leaves = Some(number);
                }
                left = place.right() + 8.0;
            }
        });
        if let Some(way) = leaves {
            self.choosing = false;
            match way {
                0 => self.open_folder(),
                1 => self.open_clone(),
                _ => self.open_new_project(),
            }
        } else if let Some(project) = chosen {
            if beside && self.can_be_beside(&project) {
                let at = self.focused_thread().map(str::to_owned);
                self.add_project_beside(&project, at.as_deref(), Side::Right);
            } else {
                self.choose_this(&project);
            }
        } else if shown.should_close() {
            self.choosing = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_finds_projects_by_name_and_folder_and_opens_one_only_once() {
        let (mut app, _wire) = crate::app::fake::window();
        app.config.home = "/".into();
        app.close_tab("q");
        let names =
            |app: &App| app.projects_to_choose().into_iter().map(|it| (it.name, it.is_open)).collect::<Vec<_>>();
        assert_eq!(names(&app).len(), 2);
        app.chooser.text = "/q".into();
        assert_eq!(names(&app), [("q".to_owned(), false)]);
        app.new_tab();
        assert!(app.choosing && app.is_covered(&app.ctx) && app.can_be_beside("q") && !app.can_be_beside("p"));
        app.choose_this("q");
        app.choose_this("p");
        assert_eq!((app.stored.tab_projects().len(), app.stored.active_project(), app.choosing), (2, Some("p"), false));
    }
}
