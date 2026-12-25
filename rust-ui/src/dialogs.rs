//! Finding words in the open thread, and adding a project from a folder.

use crate::app::{App, Topic, new_id};
use crate::bar::{icon_button, square};
use crate::composer::{button, take_shortcut};
use crate::keyboard::{field_id, pressed_in};
use crate::palette::sheet_frame;
use crate::theme::{self, MUTED, TEXT, icons, rgb, sm, tint, xs};
use eframe::egui::{self, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};

#[derive(Default)]
pub struct Find {
    pub text: String,
    place: usize,
    fresh: bool,
    /// The entry to bring into view in the next picture, by its id: older ones may come before it.
    pub wanted: Option<String>,
    /// The entry that was shown last.
    shown: Option<String>,
    /// The message to show first, which may still have to be loaded.
    message: Option<String>,
}

#[derive(Default)]
pub struct NewProject {
    pub path: String,
    asked: String,
    /// The folders inside the typed one: name and whole path.
    folders: Vec<(String, String)>,
    fresh: bool,
    problem: Option<String>,
}

impl Find {
    fn show(&mut self, place: usize, item: String) {
        self.place = place;
        self.shown = Some(item.clone());
        self.wanted = Some(item);
    }
}

impl App {
    pub fn open_find(&mut self) {
        if self.open.is_some() {
            let find = self.find.get_or_insert_default();
            find.fresh = true;
        }
    }

    /// Looks for words in the open thread, beginning at one message.
    pub fn find_message(&mut self, text: String, message: Option<String>) {
        self.find = Some(Find { text, message, fresh: true, ..Find::default() });
    }

    /// Goes to the message that was asked for as soon as it is here.
    fn show_found(&mut self, matches: &[usize]) {
        let items = &self.conversation.items;
        let Some(find) = &mut self.find else { return };
        let known = |shown: &String| matches.iter().position(|item| items[*item].id == *shown);
        if let Some(place) = find.shown.as_ref().and_then(known) {
            find.place = place;
        }
        let Some(message) = &find.message else { return };
        let is_it = |item: &usize| items[*item].message_id.as_ref() == Some(message);
        if let Some(place) = matches.iter().position(is_it) {
            find.message = None;
            find.show(place, items[matches[place]].id.clone());
        } else if self.conversation.loaded && self.conversation.history.is_none() {
            // The message is not part of the conversation any more, so the newest one is shown.
            find.message = None;
            if let Some(last) = matches.last() {
                find.show(matches.len() - 1, items[*last].id.clone());
            }
        }
    }

    /// The entries that hold the words looked for.
    fn matches(&self) -> Vec<usize> {
        let Some(find) = &self.find else { return Vec::new() };
        let words = find.text.trim().to_lowercase();
        if words.is_empty() {
            return Vec::new();
        }
        let items = self.conversation.items.iter().enumerate();
        let messages = items.filter(|(_, item)| matches!(item.kind.as_str(), "user_message" | "assistant_message"));
        messages.filter(|(_, item)| item.text.to_lowercase().contains(&words)).map(|(place, _)| place).collect()
    }

    pub fn is_match(&self, item: usize) -> bool {
        let Some(find) = &self.find else { return false };
        let words = find.text.trim().to_lowercase();
        !words.is_empty() && self.conversation.items[item].text.to_lowercase().contains(&words)
    }

    pub fn find_bar(&mut self, ui: &mut Ui, area: Rect) {
        if self.find.is_none() {
            return;
        }
        let matches = self.matches();
        self.show_found(&matches);
        let close = ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape));
        let bar = Rect::from_min_size(pos2(area.right() - 336.0, area.top() + 8.0), vec2(320.0, 38.0));
        let layer = egui::UiBuilder::new().layer_id(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("find")));
        let mut ui = ui.new_child(layer.max_rect(bar));
        let painter = ui.painter().clone();
        theme::fill(&painter, bar, 10.0, rgb(0x0c0a0e));
        theme::outline(&painter, bar, 10.0, theme::INPUT);
        let Some(find) = &mut self.find else { return };
        let field = Rect::from_min_size(bar.min + vec2(12.0, 9.0), vec2(170.0, 20.0));
        let edit = egui::TextEdit::singleline(&mut find.text).frame(egui::Frame::NONE).margin(egui::Margin::ZERO);
        let edit = ui.put(field, edit.id(field_id(&ui, "find in thread")).font(sm(TEXT).format().font_id));
        if find.text.is_empty() {
            sm(MUTED).at(&painter, field.min, "Find in thread");
        }
        let mut step = 0;
        if edit.changed() {
            (find.message, find.shown) = (None, None);
            find.place = matches.len().saturating_sub(1);
            step = 1;
        }
        if edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
            step = if ui.input(|input| input.modifiers.shift) { -1 } else { 1 };
            edit.request_focus();
        }
        // A click beside the field, but still in the bar, does not end the writing.
        if std::mem::take(&mut find.fresh) || pressed_in(&ui, bar) {
            edit.request_focus();
        }
        let count = match (find.text.trim().is_empty(), matches.is_empty()) {
            (true, _) => String::new(),
            (_, true) => "No results".into(),
            _ => format!("{} / {}", find.place.min(matches.len() - 1) + 1, matches.len()),
        };
        let words = xs(MUTED).lay(&painter, &count, 80.0);
        painter.galley(pos2(bar.right() - 92.0 - words.size().x, bar.top() + 11.0), words, MUTED);
        let mut shut = close;
        for (left, name, icon, by) in [
            (84.0, "Before", icons::CHEVRON_UP, -1),
            (58.0, "Next", icons::CHEVRON_DOWN, 1),
            (32.0, "Close", icons::X, 0),
        ] {
            if icon_button(&ui, square(bar.right() - left, bar.top() + 7.0, 24.0), name, icon, 14.0, MUTED).clicked() {
                step = by;
                shut |= by == 0;
            }
        }
        if step != 0 && !matches.is_empty() {
            let count = matches.len() as isize;
            let place = (find.place.min(matches.len() - 1) as isize + step).rem_euclid(count) as usize;
            find.show(place, self.conversation.items[matches[place]].id.clone());
        }
        if shut {
            self.find = None;
            self.composer.focus = true;
        }
    }

    pub fn open_add_project(&mut self) {
        let home = self.config.home.clone();
        self.new_project = Some(NewProject {
            path: format!("{}/", home.trim_end_matches(['/', '\\'])),
            fresh: true,
            ..NewProject::default()
        });
    }

    pub fn hear_folders(&mut self, asked: &str, outcome: Result<Value, String>) {
        let Some(dialog) = self.new_project.as_mut().filter(|dialog| dialog.asked == asked) else { return };
        match outcome {
            Ok(answer) => {
                let part = |entry: &Value, name: &str| entry[name].as_str().unwrap_or_default().to_owned();
                let entries = answer["entries"].as_array().into_iter().flatten();
                dialog.folders = entries.map(|entry| (part(entry, "name"), part(entry, "fullPath"))).collect();
                dialog.problem = None;
            }
            Err(problem) => {
                dialog.folders.clear();
                dialog.problem = Some(problem);
            }
        }
    }

    pub fn add_project_window(&mut self, ui: &mut Ui) {
        let Some(dialog) = &mut self.new_project else { return };
        let mut ask = None;
        if dialog.path != dialog.asked {
            dialog.asked.clone_from(&dialog.path);
            ask = Some(dialog.path.clone());
        }
        let mut close = ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape));
        let mut add = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        let modal = egui::Modal::new(egui::Id::unique("new project")).frame(sheet_frame(16));
        let shown = modal.backdrop_color(tint(rgb(0x09090d), 0.64)).show(ui.ctx(), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(574.0, 420.0), Sense::hover());
            let painter = ui.painter().clone();
            let corner = rect.min + vec2(24.0, 22.0);
            sm(TEXT).size(18.0, 26.0).weight(600.0).at(&painter, corner, "Add a project");
            let field = Rect::from_min_size(corner + vec2(0.0, 40.0), vec2(526.0, 34.0));
            theme::fill(&painter, field, 8.0, tint(rgb(0x2c2c3b), 0.32));
            let edit = egui::TextEdit::singleline(&mut dialog.path).frame(egui::Frame::NONE).margin(egui::Margin::ZERO);
            let edit =
                ui.put(field.shrink2(vec2(12.0, 7.0)), edit.id(field_id(ui, "folder")).font(sm(TEXT).format().font_id));
            theme::outline(&painter, field, 8.0, if edit.has_focus() { theme::FOCUS } else { theme::INPUT });
            if std::mem::take(&mut dialog.fresh) || !edit.has_focus() {
                edit.request_focus();
                let end = egui::text::CCursor::new(dialog.path.chars().count());
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), edit.id) {
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                    state.store(ui.ctx(), edit.id);
                }
            }
            let list =
                Rect::from_min_max(field.left_bottom() + vec2(0.0, 8.0), pos2(field.right(), rect.bottom() - 62.0));
            if let Some(problem) = &dialog.problem {
                let words = sm(theme::ERROR_TEXT).wrap(&painter, problem, 520.0);
                painter.galley(list.min + vec2(4.0, 8.0), words, theme::ERROR_TEXT);
            }
            let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(list));
            let mut chosen = None;
            let scroll = egui::ScrollArea::vertical().id_salt("folders").auto_shrink(false);
            scroll.show_rows(&mut inside, 28.0, dialog.folders.len(), |ui, range| {
                for (name, path) in &dialog.folders[range] {
                    let (row, response) = ui.allocate_exact_size(vec2(516.0, 28.0), Sense::click());
                    if response.hovered() {
                        theme::fill(ui.painter(), row, 6.0, tint(TEXT, 0.08));
                    }
                    icons::FOLDER.at(ui.painter(), row.min + vec2(8.0, 7.0), 14.0, MUTED);
                    sm(TEXT).within(ui.painter(), row.min + vec2(30.0, 4.0), name, 470.0);
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        chosen = Some(path.clone());
                    }
                }
            });
            if let Some(path) = chosen {
                let end = if path.contains('\\') { '\\' } else { '/' };
                dialog.path = format!("{}{end}", path.trim_end_matches(end));
                dialog.fresh = true;
            }
            let line = rect.bottom() - 48.0;
            let yes = Rect::from_min_size(pos2(rect.right() - 24.0 - 104.0, line), vec2(104.0, 30.0));
            let no = Rect::from_min_size(pos2(yes.left() - 84.0, line), vec2(76.0, 30.0));
            add |= button(ui, yes, "Add project", "Add project", true).clicked();
            close |= button(ui, no, "Cancel", "Cancel new project", false).clicked();
        });
        let folder = dialog.path.trim().trim_end_matches(['/', '\\']).to_owned();
        if let Some(path) = ask {
            self.ask("filesystem.browse", json!({ "partialPath": path }), Topic::Folders(path.clone()));
        }
        if add && !folder.is_empty() {
            let known = self.shell.projects.iter().find(|project| project.workspace_root == folder);
            let id = known.map(|project| project.id.clone());
            self.new_project = None;
            match id {
                Some(id) => self.show_project(Some(id)),
                None => self.create_project(&folder),
            }
        } else if close || shown.backdrop_response.clicked() {
            self.new_project = None;
            self.composer.focus = true;
        }
    }

    fn create_project(&mut self, folder: &str) {
        let id = new_id();
        let payload = json!({
            "type": "project.create", "commandId": new_id(), "projectId": id,
            "title": folder.rsplit(['/', '\\']).next().unwrap_or(folder), "workspaceRoot": folder,
            "createdAt": crate::clock::iso_now(),
        });
        let page = self.draft_key();
        self.ask("projects.mutate", payload, Topic::NewProject { id, page });
    }

    pub fn remove_project(&mut self, id: &str) {
        self.close_tab(id);
        let threads = self.shell.threads.values().filter(|thread| thread.project_id == id);
        let threads: Vec<&str> = threads.map(|thread| thread.id.as_str()).collect();
        // The question counted these threads, so the server may delete them with the project.
        let payload = json!({
            "type": "project.delete", "commandId": new_id(), "projectId": id,
            "force": true, "expectedThreadIds": threads,
        });
        self.ask("projects.mutate", payload, Topic::Action("The project was not removed"));
    }
}
