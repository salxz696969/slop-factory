//! Changing a text file beside the chat. It is written when the person saves it or leaves it. A change that
//! could not be written stays, also over a restart.

use crate::app::{App, Topic};
use crate::bar::{icon_control, square};
use crate::client;
use crate::highlight;
use crate::markdown_edit;
use crate::peek::Keyed;
use crate::pictures::Picture;
use crate::theme::{self, Type, icons, sm, tint, xs};
use crate::viewers::View;
use eframe::egui::{
    self, Color32, Galley, Pos2, Rect, Ui, pos2,
    text::{LayoutJob, TextFormat},
    vec2,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// Larger files are only shown: the server reads and writes no more of one.
const MOST: usize = 1024 * 1024;
/// So are files with a longer line, which is laid out anew as a whole with each letter.
const LONGEST: usize = 300_000;
const LINE: f32 = 20.0;

/// A file as the person changes it, with line feeds only.
pub struct Edit {
    pub text: String,
    /// What the file held when it was read or saved last.
    field: Option<egui::Id>,
    matches: crate::occurrences::Matches,
    saved: String,
    windows_lines: bool,
    saving: Option<String>,
    save_again: bool,
    /// Another program changed the file, and the person was told. The next save replaces it.
    replace: bool,
    /// Contents that this program sent without hearing that they arrived, as the server names them.
    sent: Vec<String>,
    /// The text that was laid out last, so that it is done once for each change.
    drawn: Option<(String, f32, Arc<Galley>)>,
    /// The look that it has the colors of.
    look: u64,
    /// Cached rich Markdown layout and its last screen corner for live `.md` editing.
    rich: Option<Arc<markdown_edit::Laid>>,
    rich_pos: Pos2,
}

/// A changed file as the next start finds it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Unsaved {
    text: String,
    saved: String,
    windows_lines: bool,
}

/// Stands between the folder and the path of a file, because no path has it.
const BETWEEN: char = '\0';

/// A file by its folder and its path in it, because every project has a README.md.
pub fn place_of(folder: &str, path: &str) -> String {
    format!("{folder}{BETWEEN}{path}")
}

/// Whether a key names a file in this way.
pub fn is_place(key: &str) -> bool {
    key.contains(BETWEEN)
}

/// The path of a file in its folder.
pub fn path_in(place: &str) -> &str {
    place.split_once(BETWEEN).map_or(place, |(_, path)| path)
}

/// A place as earlier versions wrote it down, with the end of a line in between.
pub fn from_earlier(place: String) -> String {
    if is_place(&place) { place } else { place.replacen('\n', &BETWEEN.to_string(), 1) }
}

/// How the server names the content of a file.
fn revision(text: &str) -> String {
    let hash: String = Sha256::digest(text).iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}:{hash}", text.encode_utf16().count())
}

impl Edit {
    /// A file that can be changed without touching anything else in it.
    pub fn new(contents: &str) -> Option<Edit> {
        let windows = contents.matches("\r\n").count();
        let all = contents.matches('\n').count();
        // Line ends of two kinds could not be written back as they were.
        let known = (windows == 0 || windows == all) && contents.matches('\r').count() == windows;
        let short = contents.len() <= LONGEST || contents.split('\n').all(|line| line.len() <= LONGEST);
        (known && short && contents.len() <= MOST).then(|| {
            let text = contents.replace("\r\n", "\n");
            let windows_lines = windows > 0;
            Edit::from_unsaved(&Unsaved { saved: text.clone(), text, windows_lines })
        })
    }

    #[cfg(test)]
    pub fn changed(before: &str, now: &str) -> Edit {
        Edit { text: now.into(), ..Edit::new(before).unwrap() }
    }

    pub fn from_unsaved(unsaved: &Unsaved) -> Edit {
        let Unsaved { text, saved, windows_lines } = unsaved.clone();
        Edit {
            field: None,
            matches: Default::default(),
            text,
            saved,
            windows_lines,
            saving: None,
            save_again: false,
            replace: false,
            sent: Vec::new(),
            drawn: None,
            look: 0,
            rich: None,
            rich_pos: Pos2::ZERO,
        }
    }

    pub fn contents(&self) -> String {
        self.on_disk(&self.text)
    }

    pub fn unsaved(&self) -> Unsaved {
        let Edit { text, saved, windows_lines, .. } = self;
        Unsaved { text: text.clone(), saved: saved.clone(), windows_lines: *windows_lines }
    }

    pub fn is_changed(&self) -> bool {
        self.text != self.saved
    }

    fn on_disk(&self, text: &str) -> String {
        if self.windows_lines { text.replace('\n', "\r\n") } else { text.to_owned() }
    }

    fn lay_out(&mut self, ui: &Ui, text: &str, name: &str, look: Type, most: f32) -> Arc<Galley> {
        let worn = crate::look::changes();
        if std::mem::replace(&mut self.look, worn) != worn {
            self.drawn = None;
        }
        if let Some((.., galley)) = self
            .drawn
            .as_ref()
            .filter(|(drawn, wide, it)| drawn == text && *wide == most && it.pixels_per_point == ui.pixels_per_point())
        {
            return galley.clone();
        }
        let galley = ui.painter().layout_job(job(text, name, look, most));
        self.drawn = Some((text.to_owned(), most, galley.clone()));
        galley
    }
}

/// Where each line of the text begins, which can take several rows.
fn tops(galley: &Galley) -> Vec<f32> {
    let ends = galley.rows.iter().map(|row| row.ends_with_newline);
    let begins = std::iter::once(true).chain(ends).zip(&galley.rows);
    begins.filter(|(begins, _)| *begins).map(|(_, row)| row.pos.y).collect()
}

fn job(text: &str, name: &str, look: Type, most: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = most;
    for (piece, color, slanted) in highlight::colors(text, name) {
        job.append(&text[piece], 0.0, TextFormat { italics: slanted, ..Type { color, ..look }.format() });
    }
    job
}

impl App {
    /// The file was read again. What the person changed and did not save stays.
    pub fn refresh_edit(&mut self, path: &str, contents: Option<&str>) {
        let place = place_of(&self.view_folder(), path);
        if self.edits.get(&place).is_some_and(|edit| edit.is_changed() || edit.saving.is_some()) {
            return;
        }
        match contents.and_then(Edit::new) {
            Some(edit) => self.edits.insert(place, edit),
            None => self.edits.remove(&place),
        };
    }

    fn save_file(&mut self, place: &str) {
        let Some((folder, path)) = place.split_once(BETWEEN) else { return };
        let Some(edit) = self.edits.get_mut(place).filter(|edit| edit.is_changed()) else { return };
        if edit.saving.is_some() {
            edit.save_again = true;
            return;
        }
        let contents = edit.on_disk(&edit.text);
        let mut payload = json!({ "cwd": folder, "relativePath": path, "contents": contents });
        if !std::mem::take(&mut edit.replace) {
            let mut known = vec![revision(&edit.on_disk(&edit.saved))];
            known.extend(edit.sent.iter().cloned());
            payload["ifRevisions"] = known.into();
        }
        edit.sent.push(revision(&contents));
        edit.saving = Some(edit.text.clone());
        self.ask("projects.writeFile", payload, Topic::Saved(place.to_owned()));
    }

    fn editor_place(&self) -> Option<String> {
        let View::File(path) = self.viewers.tabs.get(self.viewers.active).filter(|_| self.viewers.shown())? else {
            return None;
        };
        Some(place_of(&self.view_folder(), path))
    }

    /// The page of files says what the person typed there.
    pub fn typed_in_page(&mut self, place: &str, text: &str) {
        let Some(edit) = self.edits.get_mut(place) else { return };
        if edit.text != text {
            edit.text = text.to_owned();
            edit.rich = None;
        }
        // Said after its tab was closed, which saves the file.
        if !self.is_shown(place) {
            self.save_file(place);
        }
    }

    pub fn focused_editor(&self) -> bool {
        if self.files_page.edits_code() {
            return true;
        }
        self.editor_place()
            .and_then(|p| self.edits.get(&p)?.field)
            .is_some_and(|id| self.ctx.memory(|m| m.has_focus(id)))
    }

    pub fn select_matches(&mut self, all: bool) -> bool {
        let same = if all { "editor.action.selectHighlights" } else { "editor.action.addSelectionToNextFindMatch" };
        if self.have_editor_do(same) {
            return true;
        }
        let Some(place) = self.editor_place() else { return false };
        let Some(edit) = self.edits.get_mut(&place) else { return false };
        let Some(id) = edit.field else { return false };
        edit.matches.select(&self.ctx, id, &edit.text, all)
    }

    /// The file in front, if it was changed.
    fn front_file(&self) -> Option<String> {
        let front = self.viewers.tabs.get(self.viewers.active).filter(|_| self.viewers.shown());
        let Some(View::File(path)) = front else { return None };
        let place = place_of(&self.view_folder(), path);
        self.edits.get(&place).is_some_and(Edit::is_changed).then_some(place)
    }

    pub fn has_unsaved_file(&self) -> bool {
        self.front_file().is_some()
    }

    pub fn save_front_file(&mut self) -> bool {
        self.front_file().inspect(|place| self.save_file(place)).is_some()
    }

    pub fn file_saved(&mut self, place: &str, outcome: Result<Value, String>) {
        let shown = self.is_shown(place);
        let Some(edit) = self.edits.get_mut(place) else { return };
        let path = path_in(place);
        let saving = edit.saving.take();
        let again = std::mem::take(&mut edit.save_again);
        match outcome {
            Ok(_) => {
                edit.sent.clear();
                if let Some(saving) = saving {
                    edit.saved = saving;
                }
                if shown && !again {
                    if !edit.is_changed() {
                        self.reload_file(path);
                    }
                } else {
                    // A second save or closing the file may include more changes.
                    self.save_file(place);
                }
            }
            Err(problem) => {
                edit.replace = problem == client::CHANGED_ON_DISK;
                let more = match (edit.replace, shown) {
                    (true, true) => " Save again to replace it with your text.",
                    (_, false) => " Your text is kept. Open the file to save it.",
                    _ => "",
                };
                self.say(format!("{path} was not saved. {problem}{more}"));
            }
        }
    }

    /// Whether this file has a tab beside the open thread.
    fn is_shown(&self, place: &str) -> bool {
        let folder = self.view_folder();
        let tabs = self.viewers.tabs.iter();
        tabs.filter_map(|tab| if let View::File(path) = tab { Some(path) } else { None })
            .any(|path| place_of(&folder, path) == place)
    }

    /// Saves all changed files, as the web app does when their editor closes. One that another program
    /// changed waits for the person, who was told.
    pub fn save_edits(&mut self) {
        let wanted: Vec<String> =
            self.edits.iter().filter(|(_, edit)| !edit.replace).map(|(place, _)| place.clone()).collect();
        for place in wanted {
            self.save_file(&place);
        }
    }

    /// Files without a tab and without a change take no memory.
    pub fn drop_old_edits(&mut self) {
        let unused = |(place, edit): (&String, &Edit)| {
            (!edit.is_changed() && edit.saving.is_none() && !self.is_shown(place)).then(|| place.clone())
        };
        let unused: Vec<String> = self.edits.iter().filter_map(unused).collect();
        for place in unused {
            self.edits.remove(&place);
        }
        // Laid out, a file takes a hundred times the memory of its text, so only the one on the screen is.
        let shown = match self.viewers.tabs.get(self.viewers.active) {
            Some(View::File(path)) => place_of(&self.view_folder(), path),
            _ => String::new(),
        };
        for (_, edit) in self.edits.iter_mut().filter(|(place, _)| **place != shown) {
            edit.drawn = None;
            edit.rich = None;
        }
    }

    fn save_header(&mut self, ui: &mut Ui, area: Rect, right: f32, path: &str, edit: &Edit) -> bool {
        let painter = ui.painter().clone();
        let changed = edit.is_changed();
        let save = square(right - 28.0, area.top() + 2.0, 24.0);
        let color = if changed { theme::primary() } else { tint(theme::muted(), 0.5) };
        let wanted =
            icon_control(ui, save, "Save file", icons::SAVE, 14.0, color).keys(self, "Save", "file.save").clicked();
        if changed {
            // It is more than looked at now, so the next file from the tree gets a tab of its own.
            self.viewers.glance.take_if(|glance| glance == path);
            let words = if edit.saving.is_some() { "Saving…" } else { "Not saved" };
            let words = xs(theme::muted()).lay(&painter, words, 80.0);
            let keys = if edit.saving.is_none() && self.reveals_keys() {
                self.shortcuts.label("file.save")
            } else {
                String::new()
            };
            if !keys.is_empty() {
                let tail = format!(" \u{00b7} {keys}");
                let tail = xs(theme::keys()).lay(&painter, &tail, 90.0);
                let tail_left = save.left() - 8.0 - tail.size().x;
                painter.galley(pos2(tail_left, area.top() + 6.0), tail, theme::keys());
                painter.galley(pos2(tail_left - words.size().x, area.top() + 6.0), words, theme::muted());
            } else {
                painter.galley(pos2(save.left() - 8.0 - words.size().x, area.top() + 6.0), words, theme::muted());
            }
        }
        wanted
    }

    /// Live inline Markdown editor for `.md` files: renders formatting in place while editing directly.
    pub fn markdown_edit_view(&mut self, ui: &mut Ui, area: Rect, right: f32, path: &str) -> bool {
        let file = place_of(&self.view_folder(), path);
        if !self.edits.get(&file).is_some_and(|edit| edit.text.len() <= markdown_edit::MOST) {
            return false;
        }
        let Some(mut edit) = self.edits.remove(&file) else { return false };
        let body = area.with_min_y(area.top() + 32.0);
        if let Some(laid) = &edit.rich
            && laid.click_tasks(ui, body, edit.rich_pos, &mut edit.text)
        {
            edit.rich = None;
        }
        let wanted = self.save_header(ui, area, right, path, &edit);
        let (keys, sizes) = self.markdown_pictures(path, &edit.text);
        let margin = (body.width() * 0.06).clamp(12.0, 40.0);
        let width = (body.width() - margin * 2.0).clamp(1.0, 760.0);
        let left = ((body.width() - width) * 0.5).max(margin);
        let id = ui.scope_id().with(("edit", &file));
        edit.field = Some(id);
        edit.matches.input(ui, id, &mut edit.text);
        if ui.memory(|m| m.has_focus(id)) && !edit.matches.is_active() {
            markdown_edit::keys(ui, id, &mut edit.text);
        }
        let before = egui::TextEdit::load_state(ui.ctx(), id).and_then(|state| state.cursor.char_range());
        let focused = ui.memory(|m| m.has_focus(id));
        let caret = before.map(|range| range.primary.index.0).filter(|_| focused);
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(body));
        let scroll = egui::ScrollArea::vertical().id_salt(("md_edit", &file)).auto_shrink(false);
        let mut cursor_after = None;
        let mut still_focused = false;
        let mut text = std::mem::take(&mut edit.text);
        let mut rich = edit.rich.take();
        let mut rich_pos = edit.rich_pos;
        scroll.show(&mut inside, |ui| {
            ui.add_space(24.0);
            ui.horizontal_top(|ui| {
                ui.add_space(left);
                let behind = ui.painter().add(egui::Shape::Noop);
                let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, _: f32| {
                    markdown_edit::lay_out(ui, &mut rich, text.as_str(), width, caret, &sizes).galley.clone()
                };
                let out = egui::TextEdit::multiline(&mut text)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .lock_focus(true)
                    .desired_width(width)
                    .min_size(vec2(width, (body.height() - 88.0).max(120.0)))
                    .layouter(&mut layouter)
                    .show(ui);
                edit.matches.paint(ui, &out);
                rich_pos = out.galley_pos;
                cursor_after = out.cursor_range.map(|range| range.primary.index.0);
                still_focused = out.response.has_focus();
                if let Some(laid) = &rich {
                    ui.painter().set(behind, laid.extras(ui, out.galley_pos));
                    for (rect, address) in laid.overlay(ui, body, out.galley_pos, id) {
                        if !ui.is_rect_visible(rect) {
                            continue;
                        }
                        let key = keys.get(address).map(|file| self.picture_key(file)).unwrap_or_default();
                        let Some(Picture::Ready(texture)) = self.pictures.get(&key) else { continue };
                        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                        let image = egui::epaint::RectShape::filled(rect, 8.0, Color32::WHITE);
                        ui.painter().add(image.with_texture(texture.id(), whole));
                        theme::outline(ui.painter(), rect, 8.0, tint(theme::border(), 0.4));
                    }
                }
            });
            ui.add_space(64.0);
        });
        edit.text = text;
        edit.rich = rich;
        edit.rich_pos = rich_pos;
        if !edit.matches.is_active() {
            markdown_edit::step_over(ui, id, &edit.text, before.map_or(0, |range| range.primary.index.0));
        }
        if cursor_after != caret && still_focused {
            ui.ctx().request_repaint();
        }
        self.edits.insert(file.clone(), edit);
        if wanted {
            self.save_file(&file);
        }
        true
    }

    /// The buttons over a file and, if it can be changed, the file as a field. Gives whether it was drawn.
    /// `right` is where its own buttons begin.
    pub fn edit_view(&mut self, ui: &mut Ui, area: Rect, right: f32, path: &str) -> bool {
        let file = place_of(&self.view_folder(), path);
        let Some(mut edit) = self.edits.remove(&file) else { return false };
        let wanted = self.save_header(ui, area, right, path, &edit);
        let body = area.with_min_y(area.top() + 32.0);
        if self.show_code(ui, body, path, &edit.text, false) {
            edit.field = None;
            edit.drawn = None;
            self.edits.insert(file.clone(), edit);
            if wanted {
                self.save_file(&file);
            }
            return true;
        }
        let look = sm(theme::text()).size(13.0, LINE).mono();
        let lines = edit.text.matches('\n').count() + 1;
        let side = lines.to_string().len().max(2) as f32 * 7.8 + 28.0;
        let name = path.rsplit(['.', '/']).next().unwrap_or_default().to_owned();
        // What can be undone belongs to the file of this folder, not to all of this name.
        let id = ui.scope_id().with(("edit", &file));
        edit.field = Some(id);
        edit.matches.input(ui, id, &mut edit.text);
        // Long lines go on in the next row, unless the person wants them in one.
        let wraps = !self.stored.long_file_lines;
        let most = if wraps { (body.width() - side - 12.0).max(40.0) } else { f32::INFINITY };
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(body));
        let mut scroll = egui::ScrollArea::new([!wraps, true]).id_salt(("edit", &file)).auto_shrink(false);
        if let Some((_, line)) = self.viewers.goto.take_if(|(file, _)| file == path) {
            let text = edit.text.clone();
            let top = tops(&edit.lay_out(ui, &text, &name, look, most)).get(line.saturating_sub(1)).copied();
            scroll = scroll.vertical_scroll_offset((top.unwrap_or(0.0) - body.height() / 3.0).max(0.0));
        }
        scroll.show(&mut inside, |ui| {
            let corner = ui.max_rect().min;
            let mut text = std::mem::take(&mut edit.text);
            let mut layouter =
                |ui: &Ui, text: &dyn egui::TextBuffer, _: f32| edit.lay_out(ui, text.as_str(), &name, look, most);
            let wide = body.width() - side - if wraps { 12.0 } else { 0.0 };
            let galley = ui.horizontal_top(|ui| {
                ui.add_space(side);
                egui::TextEdit::multiline(&mut text)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .code_editor()
                    .desired_width(wide)
                    .min_size(vec2(0.0, body.height()))
                    .layouter(&mut layouter)
                    .show(ui)
            });
            edit.matches.paint(ui, &galley.inner);
            let tops = tops(&galley.inner.galley);
            edit.text = text;
            // The numbers stay where they are when the text is scrolled sideways.
            let clip = ui.clip_rect().intersect(body);
            theme::fill(ui.painter(), clip.with_max_x(clip.left() + side - 6.0), 0.0, theme::canvas());
            let first = tops.partition_point(|top| corner.y + top + LINE < clip.top());
            for (line, top) in tops.iter().enumerate().skip(first) {
                if corner.y + top > clip.bottom() {
                    break;
                }
                let number =
                    Type { color: tint(theme::muted(), 0.6), ..look }.lay(ui.painter(), &(line + 1).to_string(), 90.0);
                let at = pos2(clip.left() + side - 16.0 - number.size().x, corner.y + top);
                ui.painter().galley(at, number, Color32::PLACEHOLDER);
            }
        });
        self.edits.insert(file.clone(), edit);
        if wanted {
            self.save_file(&file);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_belongs_to_the_file_of_its_folder() {
        let (mut app, mut wire) = crate::app::fake::window();
        let types = |app: &mut App, folder: &str| {
            let edit = Edit::new("old").map(|edit| Edit { text: "new".into(), ..edit }).unwrap();
            app.edits.insert(place_of(folder, "README.md"), edit);
        };
        types(&mut app, "/p");
        app.save_edits();
        let (id, asked) = wire.asked("projects.writeFile");
        assert_eq!((asked["cwd"].as_str(), asked["contents"].as_str()), (Some("/p"), Some("new")));
        app.go_to_thread("c");
        types(&mut app, "/q");
        app.finish(id, Ok(Value::Null));
        assert!(!app.edits["/p\0README.md"].is_changed() && app.edits["/q\0README.md"].is_changed());
        // A file that failed to save stays without a tab, and is written down for the next start.
        app.save_edits();
        let (id, _) = wire.asked("projects.writeFile");
        app.finish(id, Err(client::CHANGED_ON_DISK.into()));
        app.drop_old_edits();
        app.note_unsent();
        assert_eq!(app.stored.edits.keys().collect::<Vec<_>>(), ["/q\0README.md"]);
        // It is not written over the other program's text without the person.
        app.save_edits();
        assert!(!app.waits());
    }

    #[test]
    fn a_folder_can_have_the_end_of_a_line_in_its_name() {
        let (mut app, mut wire) = crate::app::fake::window();
        let place = place_of("/p\nq", "a.txt");
        app.edits.insert(place.clone(), Edit { text: "new".into(), ..Edit::new("old").unwrap() });
        app.save_file(&place);
        let (id, sent) = wire.asked("projects.writeFile");
        assert_eq!((sent["cwd"].as_str(), sent["relativePath"].as_str()), (Some("/p\nq"), Some("a.txt")));
        app.finish(id, Err("No.".into()));
        app.note_unsent();
        assert_eq!(app.stored.edits.keys().next(), Some(&place));
        assert_eq!(from_earlier("/p\na.txt".into()), place_of("/p", "a.txt"));
        assert_eq!(from_earlier(place.clone()), place);
    }

    #[test]
    fn saving_again_while_a_write_is_pending_keeps_the_later_edits() {
        let (mut app, mut wire) = crate::app::fake::window();
        app.open_view(View::File("a.md".into()));
        let place = place_of("/p", "a.md");
        app.edits.insert(place.clone(), Edit::changed("old", "one"));
        app.save_file(&place);
        let (first, _) = wire.asked("projects.writeFile");
        app.edits.get_mut(&place).unwrap().text = "two".into();
        app.save_file(&place);
        app.finish(first, Ok(json!({})));
        assert_eq!(wire.asked("projects.writeFile").1["contents"], "two");
    }

    #[test]
    fn what_was_typed_during_a_save_is_written_when_the_editor_closes() {
        let (mut app, mut wire) = crate::app::fake::window();
        app.open_view(View::File("a.txt".into()));
        let place = place_of("/p", "a.txt");
        app.edits.insert(place.clone(), Edit { text: "one".into(), ..Edit::new("old").unwrap() });
        app.save_file(&place);
        app.edits.get_mut(&place).unwrap().text = "two".into();
        app.close_view(0);
        let (id, sent) = wire.asked("projects.writeFile");
        assert_eq!(sent["contents"], "one");
        app.finish(id, Ok(Value::Null));
        let (id, sent) = wire.asked("projects.writeFile");
        assert_eq!((sent["contents"].as_str(), &sent["ifRevisions"]), (Some("two"), &json!([revision("one")])));
        app.finish(id, Ok(Value::Null));
        assert!(!app.edits[&place].is_changed() && !app.waits());
    }

    /// Draws the file `a.rs` once and gives how long that took.
    fn draw(app: &mut App, events: Vec<egui::Event>) -> std::time::Duration {
        let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 700.0));
        let input = egui::RawInput { screen_rect: Some(area), events, ..Default::default() };
        let start = std::time::Instant::now();
        let ctx = app.ctx.clone();
        ctx.run_ui(input, |ui| {
            app.edit_view(ui, area, area.right(), "a.rs");
        })
        .textures_delta
        .clear();
        start.elapsed()
    }

    #[test]
    fn next_match_and_type_changes_only_the_selected_words() {
        let (mut app, _wire) = crate::app::fake::window();
        crate::theme::install(&app.ctx);
        app.open_view(View::File("a.rs".into()));
        app.refresh_edit("a.rs", Some("foo foo foo"));
        draw(&mut app, vec![]);
        let place = place_of("/p", "a.rs");
        let id = app.edits[&place].field.unwrap();
        app.ctx.memory_mut(|m| m.request_focus(id));
        let mut state = egui::TextEdit::load_state(&app.ctx, id).unwrap();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(1))));
        state.store(&app.ctx, id);
        assert!(app.select_matches(false));
        assert!(app.select_matches(false));
        draw(&mut app, vec![egui::Event::Text("b".into())]);
        draw(&mut app, vec![egui::Event::Text("ar".into())]);
        assert_eq!(app.edits[&place].text, "bar bar foo");
    }

    #[test]
    fn a_file_of_a_megabyte_can_be_changed() {
        let (mut app, mut wire) = crate::app::fake::window();
        crate::theme::install(&app.ctx);
        app.open_view(View::File("a.rs".into()));
        let line = "    let value = call(\"a text\", 42); // and why\n";
        let text = line.repeat(1024 * 1024 / line.len());
        app.refresh_edit("a.rs", Some(&text));
        let place = place_of("/p", "a.rs");
        app.viewers.goto = Some(("a.rs".into(), 20_000));
        let first = draw(&mut app, Vec::new());
        let field = app.ctx.memory(|memory| memory.focused());
        assert!(field.is_none());
        let press = |pressed| egui::Event::PointerButton {
            pos: pos2(500.0, 300.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(&mut app, vec![egui::Event::PointerMoved(pos2(500.0, 300.0)), press(true)]);
        draw(&mut app, vec![press(false)]);
        let typed: Vec<_> = (0..5).map(|_| draw(&mut app, vec![egui::Event::Text("x".into())])).collect();
        let still = draw(&mut app, Vec::new());
        println!("first {first:?}, typed {typed:?}, still {still:?}");
        assert!(app.edits[&place].text.contains("xxxxx"));
        app.save_file(&place);
        let (_, sent) = wire.asked("projects.writeFile");
        assert_eq!(sent["contents"].as_str().map(str::len), Some(text.len() + 5));
        assert!(Edit::new(&"a\n".repeat(MOST / 2 + 1)).is_none());
        assert!(Edit::new(&"a".repeat(LONGEST + 1)).is_none());
    }

    #[test]
    fn a_file_keeps_its_line_ends() {
        let mut edit = Edit::new("a\r\nb\r\n").unwrap();
        assert!(!edit.is_changed());
        edit.text.push('c');
        assert!(edit.is_changed());
        assert_eq!(edit.on_disk(&edit.text), "a\r\nb\r\nc");
        assert!(Edit::new("a\r\nb\n").is_none() && Edit::new("a\rb").is_none());
        assert_eq!(Edit::new("a\nb").unwrap().on_disk("x\ny"), "x\ny");
    }

    #[test]
    fn the_content_is_named_as_the_server_does() {
        let known = "2:8f434346648f6b96df89dda901c5176b10a6d83961dd3c1ac88b59b2dc327aa4";
        assert_eq!(revision("hi"), known);
        assert!(revision("😀").starts_with("2:"));
    }

    #[test]
    fn markdown_file_can_be_edited_inline_and_tasks_toggled_by_click() {
        let (mut app, mut wire) = crate::app::fake::window();
        crate::theme::install(&app.ctx);
        app.open_view(View::File("notes.md".into()));
        app.refresh_edit("notes.md", Some("# Title\n- [ ] task"));
        let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 700.0));
        let run = |app: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(area), events, ..Default::default() };
            let ctx = app.ctx.clone();
            ctx.run_ui(input, |ui| {
                assert!(app.markdown_edit_view(ui, area, area.right(), "notes.md"));
            })
            .textures_delta
            .clear();
        };
        run(&mut app, Vec::new());
        let place = place_of("/p", "notes.md");
        let id = app.edits[&place].field.unwrap();
        app.ctx.memory_mut(|m| m.request_focus(id));
        let mut state = egui::TextEdit::load_state(&app.ctx, id).unwrap();
        let end = app.edits[&place].text.chars().count();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(end))));
        state.store(&app.ctx, id);
        run(&mut app, vec![egui::Event::Text(" done".into())]);
        assert_eq!(app.edits[&place].text, "# Title\n- [ ] task done");
        // Clicking the task checkbox toggles `[ ]` to `[x]`.
        let laid = app.edits[&place].rich.clone().unwrap();
        let pos = app.edits[&place].rich_pos;
        let mark_cursor = egui::text::CCursor::new("# Title\n- [ ] ".chars().count());
        let words = laid.galley.pos_from_cursor(mark_cursor).translate(pos.to_vec2());
        let box_center = pos2(words.left() - 15.0, words.center().y);
        let click = egui::Event::PointerButton {
            pos: box_center,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        };
        run(&mut app, vec![click]);
        assert_eq!(app.edits[&place].text, "# Title\n- [x] task done");
        assert!(app.save_front_file());
        assert_eq!(wire.asked("projects.writeFile").1["contents"], "# Title\n- [x] task done");
    }
}
