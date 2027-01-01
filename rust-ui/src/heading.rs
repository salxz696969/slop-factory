//! The heading over the chat: who works here, on what and where, with the buttons for everything that opens beside it.

use crate::app::App;
use crate::bar::{icon_control, square};
use crate::peek::Keyed;
use crate::reader::Hint;

use crate::theme::{self, icons, sm, tint, xs};
use eframe::egui::{self, Rect, Sense, Ui, pos2};

/// From one button to the next.
const STEP: f32 = 34.0;

impl App {
    pub fn header(&mut self, ui: &mut Ui, area: Rect) {
        self.drags_window(ui, area);
        let Some(project) = self.project_id() else { return };
        if crate::look::current().old_chrome && !self.is_side {
            self.old_heading(ui, area, &project);
            return;
        }
        let mut left = area.left() + 16.0;
        let studio = self.is_studio();
        if !self.sees_list() && !self.is_side && !studio {
            let place = square(left - 4.0, area.top() + 12.0, 28.0);
            if icon_control(ui, place, "Show the agents", icons::PANEL_LEFT_OPEN, 16.0, theme::muted())
                .keys(self, "Show the agents", "sidebar.toggle")
                .clicked()
            {
                self.log_command("sidebar.toggle", None);
                self.show_list();
            }
            left += 34.0;
        }
        let right = if self.is_side { area.right() - 12.0 } else { self.header_tools(ui, area, left) };

        let thread = self.open_thread().cloned();
        let several = self.is_multi_chat();
        let left = left + 4.0;
        let line = area.top() + 27.0;
        if several {
            let count = self.main_threads().len();
            let words = format!("{count} agents side by side");
            theme::title(theme::text()).size(15.0, 20.0).within(
                ui.painter(),
                pos2(left, area.top() + 6.0),
                &words,
                right - left,
            );
        } else {
            self.thread_title(ui, pos2(left, area.top() + 6.0), right - left);
        }

        // Where it works, below the title.
        let small = xs(theme::muted()).size(12.0, 16.0);
        let name = match &thread {
            Some(thread) if !several => self.place_name(thread),
            _ if self.has_projects_together() => {
                let names = self.list_projects().into_iter().map(|id| self.project_name(&id));
                names.collect::<Vec<_>>().join(" \u{b7} ")
            }
            _ => self.project_name(&project),
        };
        let mut x = left + small.within(ui.painter(), pos2(left, line), &name, (right - left) * 0.5) + 12.0;
        let branch = match &thread {
            Some(thread) => self.branch_of(thread),
            None => self.root_of(&project).and_then(|root| self.branches.current_of(&root)),
        };
        if let Some(branch) = branch.filter(|_| !several)
            && right - x > 50.0
        {
            icons::GIT_BRANCH.draw(ui.painter(), pos2(x + 5.0, line + 8.0), 11.0, theme::muted());
            x += 14.0;
            x += small.within(ui.painter(), pos2(x, line), &branch, right - x) + 12.0;
        }
        // A copy names the thread it came from, and a click goes there.
        let source = self.open_thread().filter(|it| it.lineage.relationship_to_parent.as_deref() == Some("fork"));
        let source = source.filter(|it| !it.lineage.side_chat).and_then(|it| it.lineage.parent_thread_id.as_ref());
        if let Some((id, title)) = source.and_then(|id| Some((id.clone(), self.shell.threads.get(id)?.title.clone())))
            && right - x > 60.0
        {
            let words = small.lay(ui.painter(), &format!("from {title}"), right - x);
            let place = Rect::from_min_size(pos2(x, line), words.size());
            let response = ui.interact(place, ui.scope_id().with("source"), Sense::click());
            let color = if response.hovered() { theme::text() } else { theme::muted() };
            ui.painter().galley_with_override_text_color(place.min, words, color);
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.hint(format!("Forked from {title}")).clicked() {
                self.go_to_thread(&id);
            }
        }
    }

    /// The buttons at the right end: the panel beside the chat, and a menu with the rest. Gives where they begin.
    fn header_tools(&mut self, ui: &mut Ui, area: Rect, left: f32) -> f32 {
        let folder = self.repo_folder();
        if !folder.is_empty() && self.repo.folder != folder && self.connected {
            self.inspect_repo();
        }
        let top = area.top() + 12.0;
        let more = square(area.right() - 44.0, top, 28.0);
        let mut begin = more.left();
        // The head of the panel has the same button. Where they have no room beside the chat, this brings them back.
        let hidden = self.is_narrow() && (!self.viewers.tabs.is_empty() || self.has_hidden_column());
        if (!(self.viewers.shown() || self.browser_shown()) || hidden) && begin - left > 48.0 + STEP {
            begin -= STEP;
            self.panel_button(ui, square(begin, top, 28.0));
        }
        let response = icon_control(ui, more, "More", icons::ELLIPSIS, 17.0, theme::muted());
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
        if open {
            theme::fill(ui.painter(), more, 8.0, tint(theme::text(), 0.1));
            icons::ELLIPSIS.draw(ui.painter(), more.center(), 17.0, theme::text());
        }
        let menu = egui::Popup::menu(&response).frame(crate::title_menu::frame()).gap(4.0);
        menu.align(egui::RectAlign::BOTTOM_END).show(|ui| {
            ui.set_width(240.7);
            self.surface_lines(ui);
            self.talk_line(ui);
            crate::title_menu::divider(ui);
            if self.open_thread().is_some() {
                self.title_menu(ui);
                crate::title_menu::divider(ui);
            }
            self.app_lines(ui);
        });
        if !open {
            response.hint("More");
        }
        begin - 10.0
    }

    /// One line: the project, a slash, and the thread. The tools live in the top bar.
    fn old_heading(&mut self, ui: &mut Ui, area: Rect, project: &str) {
        // Home had a flat gray bar. A project mixes its color into the page, as the old band did.
        self.shades().paint_old_band(ui.painter(), area);
        let views = !self.viewers.shown() && !self.viewers.tabs.is_empty();
        let mut right = area.right() - 12.0;
        if self.is_narrow() && (views || self.has_hidden_column()) {
            let place = square(area.right() - 40.0, area.top() + 12.0, 28.0);
            self.panel_button(ui, place);
            right = place.left() - 8.0;
        }
        let line = area.top() + 16.0;
        self.project_icon(ui, square(area.left() + 20.0, area.top() + 19.0, 14.0), project);
        let mut x = area.left() + 40.0;
        let name = self.project_name(project);
        let room = (area.width() * 0.3).min(240.0);
        let mut name_look = sm(theme::muted());
        name_look.weight = 500.0;
        x += name_look.within(ui.painter(), pos2(x, line), &name, room) + 12.0;
        x += sm(theme::muted()).at(ui.painter(), pos2(x, line), "/") + 12.0;
        let forked = self.open_thread().filter(|it| it.lineage.relationship_to_parent.as_deref() == Some("fork"));
        let source = forked.filter(|it| !it.lineage.side_chat).and_then(|it| it.lineage.parent_thread_id.clone());
        if let Some(id) = source
            && let Some(title) = self.shell.threads.get(&id).map(|it| it.title.clone())
            && right - x > 80.0
        {
            let shown = if right - x < 340.0 { "...".to_owned() } else { title.clone() };
            let wide = ((right - x) * 0.4).min(240.0);
            let mut fork = sm(theme::muted());
            fork.weight = 500.0;
            let words = fork.lay(ui.painter(), &shown, wide);
            let place = Rect::from_min_size(pos2(x, line), words.size());
            let response = ui.interact(place, ui.scope_id().with("source"), Sense::click());
            let color = if response.hovered() { theme::text() } else { theme::muted() };
            ui.painter().galley_with_override_text_color(place.min, words, color);
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.hint(format!("Forked from {title}")).clicked() {
                self.go_to_thread(&id);
            }
            x = place.right() + 12.0;
            x += sm(theme::muted()).at(ui.painter(), pos2(x, line), "/") + 12.0;
        }
        self.thread_title(ui, pos2(x, line), (right - x).max(40.0));
    }

    /// Where the strips at the left end.
    #[cfg(test)]
    pub fn left_room(&self) -> f32 {
        self.rail_width() + if self.has_list() { self.list_width() } else { 0.0 }
    }
}
