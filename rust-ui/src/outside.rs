//! Chats of agents that this app did not start, such as Claude Code in a terminal: below the list of agents, by their
//! folders. They are read here. A message to one starts an agent of this app that goes on from a copy.

use crate::app::{App, Topic, new_id};
use crate::drafts::Unsent;
use crate::model::{ModelSelection, Thread};
use crate::motion;
use crate::reader::Hint;
use crate::theme::{self, icons, sm, xs};
use eframe::egui::{self, CursorIcon, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::collections::HashMap;

const SETTING: &str = "outsideChats";
pub const COMMAND: &str = "outside.toggle";
/// How many chats a folder shows, and how many more a click on the line below them brings.
const FIRST: usize = 5;
const STEP: usize = 25;
pub const HEAD: f32 = 34.0;
pub const LINE: f32 = 30.0;

/// The chats of one folder, the newest first.
struct Folder {
    /// Its path, or that of the project it is in.
    group: String,
    name: String,
    ids: Vec<String>,
}

impl App {
    pub fn shows_outside(&self) -> bool {
        self.config.settings[SETTING] == true
    }

    pub fn toggle_outside(&mut self) {
        let on = self.shows_outside();
        self.change_settings(json!({ SETTING: !on }));
    }

    /// Whether the open chat is one from outside.
    pub fn is_outside_open(&self) -> bool {
        self.open.as_deref().is_some_and(|id| id.starts_with("outside:"))
    }

    /// The project of a thread by its name, or the folder of a chat from outside.
    pub fn place_name(&self, thread: &Thread) -> String {
        match &thread.outside {
            Some(outside) => outside.name.clone(),
            None => self.project_name(&thread.project_id),
        }
    }

    /// The chats that ran in the folder of a project and are in the list, the newest first, and how many are not.
    pub fn outside_of(&self, project: &str) -> (Vec<Thread>, usize) {
        let there = |thread: &&Thread| {
            thread.outside.as_ref().is_some_and(|outside| outside.project.as_deref() == Some(project))
        };
        let mut all: Vec<&Thread> = self.shell.threads.values().filter(there).collect();
        all.sort_by_key(|thread| (-thread.active_at(), &thread.id));
        let (most, count) = (self.outside_shown.get(project).copied().unwrap_or(FIRST), all.len());
        let shows = |(place, thread): &(usize, &Thread)| *place < most || self.is_thread_in_main(&thread.id);
        let shown: Vec<Thread> = all.into_iter().enumerate().filter(shows).map(|(_, thread)| thread.clone()).collect();
        let rest = count - shown.len();
        (shown, rest)
    }

    pub fn has_folders(&self) -> bool {
        !self.outside_folders().is_empty()
    }

    /// The folders that belong to no project of the list, the one with the newest chat first.
    fn outside_folders(&self) -> Vec<Folder> {
        if self.stored.one_project && self.project_id().is_some() {
            return Vec::new();
        }
        let listed = self.list_projects();
        let mut folders: HashMap<&str, Vec<&Thread>> = HashMap::new();
        for thread in self.shell.threads.values() {
            if let Some(outside) = &thread.outside
                && !outside.project.as_ref().is_some_and(|project| listed.contains(project))
            {
                folders.entry(&outside.group).or_default().push(thread);
            }
        }
        let mut all: Vec<_> = folders.into_iter().collect();
        for (_, threads) in &mut all {
            threads.sort_by_key(|thread| (-thread.active_at(), &thread.id));
        }
        all.sort_by_key(|(group, threads)| (-threads[0].active_at(), *group));
        let folder = |(group, threads): (&str, Vec<&Thread>)| Folder {
            group: group.to_owned(),
            name: self.place_name(threads[0]),
            ids: threads.into_iter().map(|thread| thread.id.clone()).collect(),
        };
        all.into_iter().map(folder).collect()
    }

    /// The chats of a folder that are in the list. The open one is there below the first ones too, but a folder that is
    /// closed is closed.
    fn shown_of(&self, folder: &Folder) -> Vec<String> {
        if self.stored.outside_closed.contains(&folder.group) {
            return Vec::new();
        }
        let most = self.outside_shown.get(&folder.group).copied().unwrap_or(FIRST);
        let shows = |(place, id): &(usize, &String)| *place < most || self.is_thread_in_main(id);
        folder.ids.iter().enumerate().filter(shows).map(|(_, id)| id.clone()).collect()
    }

    /// The folders below the list of agents.
    pub fn outside_list(&mut self, ui: &mut Ui, width: f32) {
        let row = self.row_height();
        for folder in self.outside_folders() {
            let closed = self.stored.outside_closed.contains(&folder.group);
            let most = self.outside_shown.get(&folder.group).copied().unwrap_or(FIRST);
            let shown = self.shown_of(&folder);
            let rest = if closed { 0 } else { folder.ids.len().saturating_sub(most) };
            let more = if rest > 0 { LINE } else { 0.0 };
            let size = vec2(width, HEAD + shown.len() as f32 * row + more);
            let (area, _) = ui.allocate_exact_size(size, Sense::hover());
            let line = Rect::from_min_size(area.min + vec2(8.0, 6.0), vec2(width - 15.0, HEAD - 8.0));
            if ui.is_rect_visible(line) {
                self.folder_line(ui, line, &folder, closed);
            }
            let mut top = area.top() + HEAD;
            for id in shown {
                let place = Rect::from_min_size(pos2(line.left(), top + 1.0), vec2(line.width(), row - 2.0));
                top += row;
                if ui.is_rect_visible(place)
                    && let Some(thread) = self.shell.threads.get(&id).cloned()
                {
                    self.row(ui, place, &thread, self.is_thread_in_main(&id));
                }
            }
            let place = Rect::from_min_size(pos2(line.left(), top + 1.0), vec2(line.width(), LINE - 4.0));
            if rest > 0 {
                self.more_line(ui, place, &folder.group, rest);
            }
        }
    }

    /// Brings more chats of a folder or project.
    pub fn more_line(&mut self, ui: &Ui, place: Rect, of: &str, rest: usize) {
        if !ui.is_rect_visible(place) {
            return;
        }
        let response = ui.interact(place, ui.scope_id().with(("more of", of)), Sense::click());
        let color = if response.hovered() { theme::text() } else { theme::muted() };
        let words = format!("{rest} more");
        xs(color).weight(500.0).at(ui.painter(), place.min + vec2(17.0, 5.0), &words);
        crate::keyboard::ring(ui.painter(), &response, 8.0);
        let enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &words));
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            *self.outside_shown.entry(of.to_owned()).or_insert(FIRST) += STEP;
        }
    }

    fn folder_line(&mut self, ui: &Ui, line: Rect, folder: &Folder, closed: bool) {
        let response = ui.interact(line, ui.scope_id().with(("folder", &folder.group)), Sense::click());
        let painter = ui.painter();
        // A closed folder tells that the open chat is in it.
        let holds = closed && folder.ids.iter().any(|id| self.is_thread_in_main(id));
        let color = if holds { theme::text() } else { theme::muted() };
        if response.hovered() {
            theme::fill(painter, line, 8.0, theme::hover());
        }
        crate::keyboard::ring(painter, &response, 8.0);
        icons::FOLDER.draw(painter, pos2(line.left() + 16.0, line.center().y), 14.0, color);
        let words = sm(color).size(13.0, 18.0).weight(600.0);
        let top = line.center().y - 9.0;
        let wide = words.within(painter, pos2(line.left() + 30.0, top), &folder.name, line.width() - 96.0);
        let count = folder.ids.len().to_string();
        xs(theme::muted()).at(painter, pos2(line.left() + 38.0 + wide, top + 1.0), &count);
        let goal = f32::from(u8::from(!closed));
        let share = motion::toward(ui.ctx(), response.id.with("opens"), goal, motion::FOLD);
        motion::chevron(painter, pos2(line.right() - 16.0, line.center().y), 14.0, theme::muted(), share);
        let enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, !closed, &folder.name));
        egui::Popup::context_menu(&response).frame(crate::title_menu::frame()).show(|ui| {
            ui.set_width(210.0);
            if crate::title_menu::line(ui, icons::FOLDER_PLUS, "Open as a project", "", false) {
                self.open_as_project(&folder.group);
            }
            if crate::title_menu::line(ui, icons::FOLDER_OPEN, "Folder moved…", "", false) {
                self.find_moved_folder(&folder.group);
            }
        });
        if response.on_hover_cursor(CursorIcon::PointingHand).hint(&folder.group).clicked()
            && !self.stored.outside_closed.remove(&folder.group)
        {
            self.stored.outside_closed.insert(folder.group.clone());
        }
    }

    /// The menu of such a chat. Nothing here changes it.
    pub fn outside_menu(&self, ui: &mut Ui, thread: &Thread) {
        let native = thread.id.splitn(3, ':').nth(2).unwrap_or_default();
        for (words, copied) in
            [("Copy folder", thread.worktree_path.as_deref().unwrap_or_default()), ("Copy session ID", native)]
        {
            if crate::actions::choice(ui, words, theme::text()).clicked() {
                ui.copy_text(copied.to_owned());
                ui.close();
            }
        }
    }

    /// Starts an agent that goes on from a copy of the open chat.
    pub fn continue_outside(&mut self, unsent: Unsent, model: &ModelSelection, mode: &str, files: &[Value]) {
        let Some(from) = self.open.clone() else { return };
        let thread = new_id();
        let mut payload = json!({
            "commandId": new_id(), "creationSource": "web", "threadId": thread, "outside": from,
            "modelSelection": model, "runtimeMode": mode, "interactionMode": "default",
            "initialMessage": { "messageId": new_id(), "text": unsent.text, "attachments": files },
        });
        if let Some(context) = unsent.context() {
            payload["initialMessage"]["context"] = context;
        }
        self.ask("orchestration.launchThread", payload, Topic::Continued { thread, from, unsent });
    }

    pub fn hear_continued(&mut self, thread: String, from: &str, unsent: Unsent, outcome: Result<Value, String>) {
        match outcome {
            Ok(_) => {
                self.goes_to = Some(thread);
                self.go_to_made();
            }
            Err(problem) => {
                self.put_back(from, unsent);
                self.say(problem);
            }
        }
    }

    /// Opens the thread that was just made, once the list has it.
    pub fn go_to_made(&mut self) {
        let there = |id: &mut String| self.shell.threads.contains_key(id);
        if let Some(thread) = self.goes_to.take_if(there) {
            self.go_to_thread(&thread);
        }
    }

    /// The card in the settings. Gives where it ends.
    pub fn outside_card(&mut self, ui: &Ui, left: f32, width: f32, top: f32) -> f32 {
        let painter = ui.painter().clone();
        icons::FOLDER.at(&painter, pos2(left + 16.0, top + 4.0), 16.0, theme::text());
        sm(theme::text()).size(16.0, 24.0).weight(600.0).label(ui, pos2(left + 40.0, top), "Agents");
        let card = Rect::from_min_size(pos2(left, top + 36.0), vec2(width, 48.0));
        theme::fill(&painter, card, 12.0, theme::popup_card());
        let name = "Show chats from outside Slop Factory";
        sm(theme::text()).weight(500.0).label(ui, pos2(card.left() + 17.0, card.top() + 14.0), name);
        let on = self.shows_outside();
        if crate::pages::switch(ui, pos2(card.right() - 46.0, card.top() + 15.0), name, on).clicked() {
            self.toggle_outside();
        }
        card.bottom()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;

    fn chat(id: &str, group: &str, at: &str, project: Option<&str>) -> Value {
        json!({ "id": format!("outside:claude:{id}"), "projectId": "", "title": id, "latestRunId": "outside",
            "status": "completed", "latestRunCompletedAt": at, "lastVisitedAt": at, "createdAt": at,
            "worktreePath": group, "modelSelection": { "instanceId": "claude", "model": "m" },
            "outside": { "agent": "Claude Code", "group": group, "name": group.trim_start_matches('/'),
                "project": project, "continues": true } })
    }

    fn window() -> (App, fake::Wire) {
        let (mut app, wire) = fake::window();
        theme::install(&app.ctx);
        let chats = [
            chat("old", "/shop", "2026-12-01T00:00:00Z", Some("p1")),
            chat("new", "/shop", "2026-12-30T00:00:00Z", Some("p1")),
            chat("web", "/web", "2026-12-20T00:00:00Z", None),
        ];
        assert!(app.shell.may_have("outside:claude:new"), "the list is still to come");
        app.shell.apply(json!({ "kind": "outside", "threads": chats, "removed": [] }));
        assert!(app.shell.may_have("outside:claude:new") && !app.shell.may_have("outside:claude:none"));
        (app, wire)
    }

    #[test]
    fn they_are_by_folder_and_not_among_the_agents() {
        let (mut app, _wire) = window();
        let folders = app.outside_folders();
        let names: Vec<_> = folders.iter().map(|folder| (folder.name.as_str(), folder.ids.len())).collect();
        assert_eq!(names, [("shop", 2), ("web", 1)]);
        assert_eq!(folders[0].ids[0], "outside:claude:new");
        for group in app.shown_groups().chain([crate::model::Group::Archive]) {
            assert!(app.listed(group).iter().all(|thread| thread.outside.is_none()));
        }
        // A new list of the agents does not take them away, and the switch does.
        app.shell.apply(json!({ "kind": "snapshot", "snapshot": { "projects": [], "threads": [] } }));
        assert_eq!(app.outside_folders().len(), 2);
        let gone = ["outside:claude:web"];
        app.shell.apply(json!({ "kind": "outside", "threads": [], "removed": gone }));
        assert_eq!(app.outside_folders().len(), 1);
    }

    #[test]
    fn those_of_a_project_stand_among_its_agents() {
        let (mut app, _wire) = window();
        let mut chats = Vec::new();
        for number in 0..8 {
            chats.push(chat(&format!("in{number}"), "/p", &format!("2026-12-2{number}T00:00:00Z"), Some("p")));
        }
        app.shell.apply(json!({ "kind": "outside", "threads": chats, "removed": [] }));
        let (shown, rest) = app.outside_of("p");
        assert_eq!((shown.len(), rest, shown[0].id.as_str()), (FIRST, 3, "outside:claude:in7"));
        assert!(app.outside_folders().iter().all(|folder| folder.group != "/p"));
        // Alone the project has them too, and no folder of another place.
        app.show_all_projects(false);
        assert!(app.outside_folders().is_empty() && !app.is_grouped());
        app.go_to_thread("outside:claude:in0");
        assert_eq!((app.outside_of("p").0.len(), app.outside_of("p").1), (FIRST + 1, 2), "the open one is there");
    }

    #[test]
    fn a_closed_folder_hides_the_open_chat_too() {
        let (mut app, _wire) = window();
        app.go_to_thread("outside:claude:new");
        let shown = |app: &App| app.outside_folders().iter().map(|it| app.shown_of(it).len()).collect::<Vec<_>>();
        assert_eq!(shown(&app), [2, 1]);
        app.stored.outside_closed.insert("/shop".into());
        assert_eq!(shown(&app), [0, 1]);
    }

    #[test]
    fn a_message_goes_on_in_a_copy() {
        let (mut app, mut wire) = window();
        app.go_to_thread("outside:claude:new");
        assert!(app.is_outside_open() && !app.ui_busy());
        let key = app.draft_key();
        app.stored.set_draft(&key, "And now?".into());
        app.send(false);
        let (id, sent) = wire.asked("orchestration.launchThread");
        assert_eq!((&sent["outside"], &sent["initialMessage"]["text"]), (&json!(key), &json!("And now?")));
        assert_eq!(app.stored.draft(&key), "");
        let thread = sent["threadId"].as_str().unwrap().to_owned();
        app.finish(id, Ok(json!({})));
        assert_eq!(app.open.as_ref(), Some(&key), "the list does not have it yet");
        let made = json!({ "id": thread, "projectId": "p1", "title": "new", "latestRunId": "r" });
        app.shell.apply(json!({ "kind": "thread.updated", "thread": made }));
        app.go_to_made();
        assert_eq!(app.open, Some(thread));

        // When that did not work, the words are back in the box.
        app.go_to_thread(&key);
        app.stored.set_draft(&key, "Again".into());
        app.send(false);
        let (id, _) = wire.asked("orchestration.launchThread");
        app.finish(id, Err("No".into()));
        assert_eq!(app.stored.draft(&key), "Again");
    }
}
