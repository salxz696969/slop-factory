//! What can be done with the open thread, behind its title, and with a project, behind its tab.

use crate::actions::Question;
use crate::app::App;
use crate::bar::menu_label;
use crate::reader::Hint;
use crate::theme::{self, Icon, icons, sm, tint, xs};
use eframe::egui::{self, Color32, Rect, Response, Sense, Ui, pos2, vec2};
use serde_json::json;

/// The frame of a menu in the web app.
pub fn frame() -> egui::Frame {
    theme::frame(12).inner_margin(4)
}

/// A line of a menu with an icon and perhaps the keys that do the same.
pub fn line(ui: &mut Ui, icon: Icon, text: &str, keys: &str, danger: bool) -> bool {
    let line = line_of(ui, icon, text, keys, danger);
    crate::keyboard::line(ui, line).clicked()
}

fn line_of(ui: &mut Ui, icon: Icon, text: &str, keys: &str, danger: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    let response = crate::keyboard::light(ui, response);
    crate::keyboard::named(ui, &response, text);
    let lit = response.hovered();
    theme::row(ui.painter(), rect, 8.0, lit);
    let (mark, color) = match (danger, lit) {
        (true, _) => (theme::error_text(), theme::error_text()),
        (_, true) => (theme::popup_row_icon(), theme::text()),
        _ => (tint(theme::muted(), 0.8), theme::text()),
    };
    icon.at(ui.painter(), rect.min + vec2(8.0, 6.0), 16.0, mark);
    let hint = crate::shortcuts::key_hint(text, keys);
    let keys = xs(theme::row_small(lit)).lay(ui.painter(), keys, 120.0);
    sm(color).within(ui.painter(), rect.min + vec2(32.0, 4.0), text, rect.width() - 48.0 - keys.size().x);
    ui.painter().galley(pos2(rect.right() - 8.0 - keys.size().x, rect.top() + 6.0), keys, theme::muted());
    response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(hint)
}

/// A line of a menu to choose from, with something small at its end.
pub fn option(ui: &mut Ui, text: &str, detail: &str, chosen: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    let response = crate::keyboard::light(ui, response);
    crate::keyboard::named(ui, &response, text);
    let lit = response.hovered() || chosen;
    theme::row(ui.painter(), rect, 8.0, lit);
    let detail = xs(theme::row_small(lit)).lay(ui.painter(), detail, 120.0);
    sm(theme::text()).within(ui.painter(), rect.min + vec2(8.0, 4.0), text, rect.width() - 24.0 - detail.size().x);
    ui.painter().galley(pos2(rect.right() - 8.0 - detail.size().x, rect.top() + 6.0), detail, theme::muted());
    response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(text)
}

/// A line that opens another menu beside this one.
pub fn more(ui: &mut Ui, text: &str, inside: impl FnOnce(&mut Ui)) {
    let line = option(ui, text, "", false);
    icons::CHEVRON_RIGHT.at(ui.painter(), line.rect.right_top() + vec2(-22.0, 7.0), 14.0, theme::muted());
    egui::containers::menu::SubMenu::new().show(ui, &line, inside);
}

pub fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    theme::rule(ui.painter(), rect.left() + 8.0, rect.right() - 8.0, rect.top() + 4.0, theme::border());
}

fn heading() -> theme::Type {
    sm(theme::text()).size(15.0, 20.0).weight(700.0)
}

impl App {
    /// The title of the open thread in the heading, with its menu.
    pub fn thread_title(&mut self, ui: &mut Ui, at: egui::Pos2, width: f32) {
        let look = if crate::look::current().old_chrome {
            let mut look = sm(theme::text());
            look.weight = 500.0;
            look
        } else {
            heading()
        };
        let Some(thread) = self.open_thread().cloned() else {
            let title = (self.is_launching() || self.open.is_some())
                .then_some(self.conversation.thread.title.as_str())
                .filter(|title| !title.is_empty())
                .unwrap_or("New thread");
            look.within(ui.painter(), at, title, width);
            return;
        };
        let words = look.lay(ui.painter(), &thread.title, width);
        let place = Rect::from_min_size(at - vec2(8.0, 1.0), words.size() + vec2(16.0, 2.0));
        let response = ui.interact(place, ui.scope_id().with(("title", &thread.id)), Sense::click_and_drag());
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
        let near = response.hovered() || open;
        let end = pos2(place.right() - 4.0, at.y + 3.0);
        if near {
            theme::fill(ui.painter(), place.with_max_x(end.x + 20.0), 6.0, theme::hover());
        }
        let shown = crate::motion::lit(ui, &response, near);
        if shown > 0.0 {
            icons::CHEVRON_DOWN.at(ui.painter(), end, 14.0, tint(theme::muted(), shown));
        }
        egui::text_selection::LabelSelectionState::label_text_selection(
            ui,
            &response,
            at,
            words,
            theme::text(),
            egui::Stroke::NONE,
        );
        egui::Popup::menu(&response).frame(frame()).gap(4.0).show(|ui| self.title_menu(ui));
        response.hint("Click for the thread menu, or drag to select the title");
    }

    pub fn title_menu(&mut self, ui: &mut Ui) {
        let Some(thread) = self.open_thread().cloned() else { return };
        ui.set_width(240.7);
        if line(ui, icons::TEXT_SEARCH, "Find in thread", &self.shortcuts.label("chat.find"), false) {
            self.log_command("chat.find", None);
            self.open_find();
        }
        if let Some(branch) = self.branch_of(&thread)
            && line(ui, icons::MESSAGE_SQUARE_PLUS, &format!("New thread on {branch}"), "", false)
        {
            self.draft_beside(&thread);
        }
        let pin = if thread.pinned_at.is_some() { "Unpin thread" } else { "Pin thread" };
        if line(ui, icons::PIN, pin, &self.shortcuts.label("thread.pin"), false) {
            self.log_command("thread.pin", None);
            self.toggle_pin();
        }
        let settled = thread.is_archived();
        let settle = if settled { "Take out of Archive" } else { "Move to Archive" };
        if line(ui, icons::ARCHIVE, settle, &self.shortcuts.label("thread.settle"), false) {
            self.log_command("thread.settle", None);
            self.settle_open();
        }
        divider(ui);
        if line(ui, icons::PENCIL, "Rename thread", &self.shortcuts.label("thread.rename"), false) {
            self.show_list();
            self.rename_open();
        }
        if line(ui, icons::REFRESH_CW, "Regenerate title", "", false) {
            let command = json!({ "type": "thread.metadata.update", "threadId": thread.id, "regenerateTitle": true });
            self.command("The title was not made again", command);
        }
        divider(ui);
        if line(ui, icons::MESSAGE_SQUARE, "Copy link", &self.shortcuts.label("thread.copyReference"), false) {
            self.log_command("thread.copyReference", None);
            ui.copy_text(self.thread_link(&thread.id));
        }
        if thread.outside.is_none() && line(ui, icons::DOWNLOAD, "Save as a file", "", false) {
            self.save_chat(&thread.id);
        }
        let more = line_of(ui, icons::COPY, "Copy other", "", false);
        icons::CHEVRON_RIGHT.at(ui.painter(), more.rect.right_top() + vec2(-22.0, 7.0), 14.0, theme::muted());
        self.copy_menu(ui, &more, &thread);
        divider(ui);
        if line(ui, icons::TRASH_2, "Delete", "", true) {
            self.question = Some(Question::DeleteThread { id: thread.id.clone(), title: thread.title });
        }
    }

    /// The menu of a project tab: its color, duplicating, another window, removing and closing it.
    pub fn tab_menu(&mut self, ui: &mut Ui, tab_id: &str) {
        ui.set_width(246.0);
        let Some(project) = self.stored.tab(tab_id).map(|tab| tab.project.clone()) else { return };
        let Some(known) = self.shell.project(&project).cloned() else { return };
        menu_label(ui, "Colour");
        let (colors, _) = ui.allocate_exact_size(vec2(246.0, 88.0), Sense::hover());
        let now = self.project_color(&known);
        for (place, (name, light, color)) in theme::PROJECT_COLORS.into_iter().enumerate() {
            let middle = vec2(21.0 + (place % 7) as f32 * 34.0, 14.0 + (place / 7) as f32 * 28.0);
            let hit = Rect::from_center_size(colors.min + middle, vec2(34.0, 28.0));
            let response = ui.interact(hit, ui.scope_id().with(("color", name)), Sense::click());
            let response = crate::keyboard::line(ui, response);
            theme::row(ui.painter(), hit, 8.0, response.hovered());
            ui.painter().circle_filled(hit.center(), 9.0, color);
            if light == now {
                icons::CHECK.draw(ui.painter(), hit.center(), 12.0, Color32::WHITE);
            }
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(name).clicked() {
                self.color_project(&project, name);
            }
        }
        if line(ui, icons::IMAGE, "Choose an icon…", "", false) {
            self.open_icon_picker(&project);
        }
        divider(ui);
        if self.is_together(&project) {
            if line(ui, icons::SQUARE, "Show only this project", "", false) {
                self.show_project_alone(&project);
            }
            if line(ui, icons::X, "Take out of the split", "", false) {
                self.put_project_away(&project);
            }
        } else if self.project_id().is_some_and(|front| front != project)
            && line(ui, icons::COLUMNS_2, "Open beside", "", false)
        {
            let at = self.focused_thread().map(str::to_owned);
            self.add_project_beside(&project, at.as_deref(), crate::split::Side::Right);
        }
        if line(ui, icons::FOLDER_OPEN, "Change folder…", "", false) {
            self.find_moved_folder(&known.workspace_root);
        }
        if line(ui, icons::COPY, "Duplicate tab", "", false) {
            self.duplicate_tab(tab_id);
        }
        if line(ui, icons::APP_WINDOW, "Open in a new window", "", false) {
            self.open_window(Some(project.clone()));
        }
        if line(ui, icons::TRASH_2, "Remove project", "", true) {
            self.question = Some(Question::RemoveProject { id: project, title: known.title });
        }
        divider(ui);
        // The key closes the tab in front.
        let front = self.stored.active.as_deref() == Some(tab_id);
        let close = if front { self.shortcuts.label("project.close") } else { String::new() };
        if line(ui, icons::X, "Close tab", &close, false) {
            self.log_command("project.close", None);
            self.close_tab_by_id(tab_id);
        }
        if self.stored.tabs.len() > 1 && line(ui, icons::FOLDER, "Close other tabs", "", false) {
            self.close_other_tabs(tab_id);
        }
    }
}
