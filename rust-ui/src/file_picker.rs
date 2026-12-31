//! The box over the window for opening a file by its name (Ctrl+P), as `ProjectFilePicker.tsx` of the web app.

use crate::app::{App, Topic};
use crate::file_icons;
use crate::keyboard::{field_id, list_keys};
use crate::mascot::Scene;
use crate::palette::{foot, scrim, sheet_frame};
use crate::room;
use crate::theme::{self, Type, icons, sm, xs};
use crate::viewers::View;
use eframe::egui::{self, Key, Modifiers, Rect, Sense, Ui, pos2, text::LayoutJob, vec2};
use serde_json::{Value, json};
use std::collections::HashSet;

const MOST: usize = 200;
const ROW: f32 = 32.0;

#[derive(Default)]
pub struct FilePicker {
    pub open: bool,
    pub text: String,
    marked: usize,
    /// What was asked for last, with its folder.
    asked: Option<(String, String)>,
    waits: bool,
    /// Enter came before the answer to the words, and counts for its first file.
    takes_first: bool,
    /// The files for these words.
    matched: String,
    found: Vec<String>,
    problem: Option<String>,
}

/// The letters of the path that were found: all in the name of the file, or anywhere in the path.
fn letters(path: &str, words: &str) -> HashSet<usize> {
    let words = words.trim_start_matches(['@', '/']).trim_start_matches("./").trim_start_matches("../");
    let wanted: Vec<char> = words.chars().filter(|letter| !letter.is_whitespace()).collect();
    let find = |from: usize| {
        let mut letters = path.char_indices().filter(|(place, _)| *place >= from);
        let same = |one: char, other: char| one.to_lowercase().eq(other.to_lowercase());
        let places = wanted.iter().map(|letter| letters.find(|(_, it)| same(*it, *letter)).map(|(place, _)| place));
        places.collect::<Option<HashSet<_>>>()
    };
    find(path.rfind('/').map_or(0, |place| place + 1)).or_else(|| find(0)).unwrap_or_default()
}

/// A text from this place of the path on, with the letters that were found in bold.
fn marked_text(path: &str, from: usize, found: &HashSet<usize>, look: Type, width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (place, letter) in path.char_indices().filter(|(place, _)| *place >= from) {
        let look = match (found.is_empty(), found.contains(&place)) {
            (true, _) => look,
            (_, true) => Type { color: theme::text(), ..look }.weight(600.0),
            // Small words are lighter in a row that is lit, and names step back behind their found letters.
            _ => Type { color: if look.color == theme::text() { theme::muted() } else { look.color }, ..look },
        };
        job.append(letter.encode_utf8(&mut [0; 4]), 0.0, look.format());
    }
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    job
}

impl App {
    pub fn open_file_picker(&mut self) {
        self.file_picker = FilePicker { open: true, ..FilePicker::default() };
    }

    pub fn hear_picked(&mut self, words: &str, outcome: Result<Value, String>) {
        let picker = &mut self.file_picker;
        if !picker.open || picker.asked.as_ref().is_none_or(|(_, asked)| asked != words) {
            return;
        }
        (picker.waits, picker.marked) = (false, 0);
        words.clone_into(&mut picker.matched);
        picker.problem = outcome.as_ref().err().cloned();
        let answer = outcome.unwrap_or_default();
        let files = answer["entries"].as_array().into_iter().flatten().filter(|entry| entry["kind"] != "directory");
        picker.found = files.filter_map(|entry| entry["path"].as_str().map(str::to_owned)).take(MOST).collect();
        if std::mem::take(&mut picker.takes_first)
            && let Some(first) = picker.found.first().cloned()
        {
            self.pick_file(first);
        }
    }

    fn pick_file(&mut self, path: String) {
        self.file_picker = FilePicker::default();
        self.leave_field();
        self.open_view(View::File(path));
    }

    pub fn file_picker_window(&mut self, ui: &mut Ui) {
        if !self.file_picker.open {
            return;
        }
        let folder = self.view_folder();
        let now = (folder.clone(), self.file_picker.text.trim().to_owned());
        if !folder.is_empty() && self.file_picker.asked.as_ref() != Some(&now) {
            let words = now.1.clone();
            (self.file_picker.asked, self.file_picker.waits, self.file_picker.takes_first) = (Some(now), true, false);
            let payload = json!({ "cwd": folder, "query": words, "limit": MOST, "kind": "file" });
            self.ask("projects.searchEntries", payload, Topic::Picked(words));
        }
        let project = self.project_id().map(|id| self.project_name(&id)).unwrap_or_default();
        let picker = &mut self.file_picker;
        let escape = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let (mut moved, enter) = list_keys(ui, &mut picker.marked, picker.found.len());
        picker.takes_first |= enter && picker.waits;
        let mut chosen = picker.found.get(picker.marked).filter(|_| enter && !picker.waits).cloned();
        let sheet = room::width(ui.ctx(), 574.0);
        let most = room::list_height(ui.ctx(), crate::palette::LIST, 88.0);
        let whole = 44.0 + picker.found.len() as f32 * ROW;
        let list_height = if picker.found.is_empty() { 100.0 } else { whole.min(most) };
        // The scroll bar has its own place beside the entries.
        let wide = sheet - if whole > most { 22.0 } else { 16.0 };
        // It begins where the command palette does.
        let top = room::list_top(ui.ctx());
        let area =
            egui::Modal::default_area(egui::Id::unique("file picker")).anchor(egui::Align2::CENTER_TOP, vec2(0.0, top));
        crate::pages::to_front(ui.ctx(), "file picker");
        let modal = egui::Modal::new(egui::Id::unique("file picker")).frame(sheet_frame(12)).area(area);
        let shown = modal.backdrop_color(scrim()).show(ui.ctx(), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(sheet, list_height + 88.0), Sense::hover());
            let painter = ui.painter().clone();
            icons::SEARCH.at(&painter, rect.min + vec2(19.0, 16.0), 16.0, theme::muted());
            let field = Rect::from_min_size(rect.min + vec2(41.0, 14.0), vec2(sheet - 64.0, 20.0));
            let edit = egui::TextEdit::singleline(&mut picker.text).frame(egui::Frame::NONE);
            let edit = edit.id(field_id(ui, "file to open")).margin(egui::Margin::ZERO);
            let edit = ui.put(field, edit.font(sm(theme::text()).format().font_id));
            if picker.text.is_empty() {
                sm(theme::muted()).at(&painter, field.min, "Search files…");
            }
            if edit.changed() {
                (picker.marked, moved) = (0, true);
            }
            if !edit.has_focus() {
                edit.request_focus();
            }
            foot(ui, rect, "", "Open file", "Back");
            let list = Rect::from_min_max(rect.min + vec2(8.0, 48.0), pos2(rect.right() - 6.0, rect.bottom() - 40.0));
            if picker.found.is_empty() {
                let list = list.with_max_y(list.bottom() - 8.0);
                if picker.waits && picker.problem.is_none() && !folder.is_empty() {
                    return crate::light::loading(ui, list, "Looking through the files…");
                }
                let words = match (&picker.problem, picker.waits, picker.text.trim().is_empty()) {
                    _ if folder.is_empty() => "Open a project first",
                    (Some(problem), ..) => problem,
                    (None, _, true) => "No files yet",
                    (None, _, false) => "No file has this name",
                };
                let of = if folder.is_empty() { Scene::Folder } else { Scene::Search };
                match picker.problem.as_deref().filter(|_| !folder.is_empty()) {
                    Some(why) => crate::mascot::state(ui, list, Scene::Oops, "The files could not be read", why),
                    None => crate::mascot::state(ui, list, of, words, ""),
                };
                return;
            }
            let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(list));
            egui::ScrollArea::vertical().id_salt("files to open").auto_shrink(false).show(&mut inside, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(8.0);
                let (head, _) = ui.allocate_exact_size(vec2(sheet - 16.0, 28.0), Sense::hover());
                xs(theme::muted()).weight(500.0).fit(ui, head.min + vec2(8.0, 6.0), &project, sheet - 74.0);
                for (place, path) in picker.found.iter().enumerate() {
                    let (row, response) = ui.allocate_exact_size(vec2(wide, ROW), Sense::click());
                    if response.hovered() && ui.input(|input| input.pointer.is_moving()) {
                        picker.marked = place;
                    }
                    if place == picker.marked {
                        theme::row(ui.painter(), row, 8.0, true);
                        if moved {
                            let edge = if place == 0 { 40.0 } else { 24.0 };
                            ui.scroll_to_rect(row.expand2(vec2(0.0, edge)), None);
                        }
                    }
                    if ui.is_rect_visible(row) {
                        file_icons::draw(ui.painter(), row.min + vec2(8.0, 8.0), 16.0, path);
                        let found = letters(path, &picker.matched);
                        let name = path.rfind('/').map_or(0, |place| place + 1);
                        let name = ui.painter().layout_job(marked_text(path, name, &found, sm(theme::text()), 340.0));
                        let after = row.left() + 38.0 + name.size().x;
                        ui.painter().galley(row.min + vec2(32.0, 6.0), name, theme::text());
                        let room = (row.right() - 8.0 - after).max(20.0);
                        let whole = marked_text(path, 0, &found, xs(theme::row_small(place == picker.marked)), room);
                        let whole = ui.painter().layout_job(whole);
                        ui.painter().galley(pos2(after, row.top() + 8.0), whole, theme::muted());
                    }
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !picker.waits {
                        chosen = Some(path.clone());
                    }
                }
            });
        });
        if let Some(path) = chosen {
            self.pick_file(path);
        } else if escape || shown.backdrop_response.clicked() {
            self.file_picker = FilePicker::default();
            self.composer.focus = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;

    #[test]
    fn letters_are_found_in_the_name_first() {
        let found = |path: &str, words: &str| {
            let mut places: Vec<_> = letters(path, words).into_iter().collect();
            places.sort_unstable();
            places
        };
        assert_eq!(found("car/cart.ts", "CART"), [4, 5, 6, 7]);
        assert_eq!(found("src/cart.ts", "s/ca"), [0, 3, 4, 5]);
        assert_eq!(found("src/cart.ts", "xyz"), [0; 0]);
        assert_eq!(found("ü/Öl.md", "öl"), [3, 5]);
    }

    #[test]
    fn enter_opens_the_file_also_before_the_answer_is_there() {
        let answer =
            || Ok(json!({ "entries": [{ "path": "src/cart.ts", "kind": "file" }, { "path": "b", "kind": "file" }] }));
        let (mut app, mut wire) = fake::window();
        crate::theme::install(&app.ctx);
        let ctx = app.ctx.clone();
        let draw = |app: &mut App, events: Vec<egui::Event>| {
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0)));
            let input = egui::RawInput { screen_rect, events, ..Default::default() };
            ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        };
        let key =
            |key, modifiers| egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers };
        draw(&mut app, Vec::new());
        draw(&mut app, vec![key(Key::P, Modifiers::CTRL)]);
        draw(&mut app, vec![egui::Event::Text("cart".into())]);
        draw(&mut app, vec![key(Key::Enter, Modifiers::NONE)]);
        let all: Vec<_> = wire.open.iter().filter(|(_, tag, _)| *tag == "projects.searchEntries").cloned().collect();
        assert!(all.len() <= 1, "{all:?}");
        let (first, _) = wire.asked("projects.searchEntries");
        app.finish(first, answer());
        assert!(app.file_picker.open, "the answer was for other words");
        let (second, asked) = wire.asked("projects.searchEntries");
        assert_eq!((asked["cwd"].as_str(), asked["query"].as_str()), (Some("/p"), Some("cart")));
        app.finish(second, answer());
        assert!(!app.file_picker.open);
        assert_eq!(app.viewers.tabs, [View::File("src/cart.ts".into())]);
        assert_eq!(app.stored.draft("a"), "");
        // Arrows and Enter once the files are there.
        app.open_file_picker();
        draw(&mut app, Vec::new());
        let (id, _) = wire.asked("projects.searchEntries");
        app.finish(id, answer());
        draw(&mut app, vec![key(Key::ArrowDown, Modifiers::NONE)]);
        draw(&mut app, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(app.viewers.tabs.len(), 2);
    }
}
