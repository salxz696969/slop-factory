//! The heading over the chat: who works here, on what and where, with the buttons for everything that opens beside it.

use crate::app::App;
use crate::bar::{icon_control, square};
use crate::peek::Keyed;

use crate::theme::{self, icons, tint, xs};
use eframe::egui::{self, Rect, Sense, Ui, pos2, vec2};

/// From one button to the next.
const STEP: f32 = 34.0;
/// The title keeps at least this much room.
const TITLE: f32 = 170.0;

impl App {
    pub fn header(&mut self, ui: &mut Ui, area: Rect) {
        self.drags_window(ui, area);
        let Some(project) = self.project_id() else { return };
        let mut left = area.left() + 16.0;
        if !self.sees_list() && !self.is_side {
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
        let mood = thread.as_ref().map_or(crate::pets::Mood::Awake, |thread| self.mood_of(thread));
        let face = Rect::from_min_size(pos2(left, area.top() + 7.0), vec2(38.0, 38.0));
        if self.stored.look.pets && !several {
            let pet = self.pet_here();
            let hat = self.stored.look.hat.clone();
            crate::pets::paint_in(ui, face.center(), 38.0, &pet.kind, &hat, mood);
            crate::pets::pat(ui, face, &pet.name);
        } else {
            self.project_icon(ui, square(left + 7.0, area.top() + 14.0, 24.0), &project);
        }
        let left = face.right() + 10.0;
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
        let name = self.project_name(&project);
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
            if response.on_hover_text(format!("Forked from {title}")).clicked() {
                self.go_to_thread(&id);
            }
        }
    }

    /// The pet of the chat on the screen. A new one has the pet that the person likes best.
    pub fn pet_here(&self) -> crate::pets::Pet {
        match &self.open {
            Some(thread) => self.pet_of(thread),
            None => {
                let kind = crate::pets::kind(&self.stored.look.pet);
                crate::pets::Pet { kind: kind.id.into(), name: kind.name.into() }
            }
        }
    }

    /// The buttons at the right end. Those without room are behind the last one. Gives where they begin.
    fn header_tools(&mut self, ui: &mut Ui, area: Rect, left: f32) -> f32 {
        let folder = self.view_folder();
        if !folder.is_empty() && self.repo.folder != folder && self.connected {
            self.inspect_repo();
        }
        let top = area.top() + 12.0;
        let more = square(area.right() - 44.0, top, 28.0);
        let room = more.left() - left - 48.0 - TITLE;
        // Without room beside the chat this brings the views back.
        let views = !self.viewers.shown() && !self.viewers.tabs.is_empty();
        let shows_views = self.is_narrow() && (views || self.has_hidden_column());
        let fits = ((room / STEP).floor().max(0.0) as usize).min(crate::launcher::HEADED);
        let mut begin = more.left() - fits as f32 * STEP;
        self.surface_buttons(ui, pos2(begin, top), STEP, fits);
        if shows_views {
            begin -= STEP;
            let place = square(begin, top, 28.0);
            if icon_control(ui, place, "Show the views", icons::PANEL_RIGHT, 16.0, theme::muted())
                .keys(self, "Show the views", "rightPanel.toggle")
                .clicked()
            {
                self.log_command("rightPanel.toggle", None);
                self.viewers.chat_first = false;
                if views {
                    self.viewers.show_empty_or_again();
                }
            }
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
            self.surface_lines(ui, fits);
            self.talk_line(ui);
            crate::title_menu::divider(ui);
            if self.open_thread().is_some() {
                self.title_menu(ui);
                crate::title_menu::divider(ui);
            }
            self.app_lines(ui);
        });
        if !open {
            response.on_hover_text("More");
        }
        begin - 10.0
    }

    /// Where the strips at the left end.
    #[cfg(test)]
    pub fn left_room(&self) -> f32 {
        crate::rail::RAIL + if self.has_list() { crate::app::SIDEBAR } else { 0.0 }
    }
}
