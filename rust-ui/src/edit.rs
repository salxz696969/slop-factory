//! Changing a text file beside the chat. Nothing is written before the person saves it.

use crate::app::{App, Topic};
use crate::bar::{icon_button, square};
use crate::client;
use crate::composer::take_shortcut;
use crate::highlight;
use crate::theme::{self, MUTED, TEXT, Type, icons, sm, tint, xs};
use eframe::egui::{
    self, Color32, Galley, Key, Modifiers, Rect, Ui, pos2,
    text::{LayoutJob, TextFormat},
    vec2,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// Larger files are only shown.
const MOST: usize = 300_000;
const LINE: f32 = 20.0;

/// A file as the person changes it, with line feeds only.
pub struct Edit {
    text: String,
    /// What the file held when it was read or saved last.
    saved: String,
    windows_lines: bool,
    saving: Option<String>,
    /// Another program changed the file, and the person was told. The next save replaces it.
    replace: bool,
    /// The text that was laid out last, so that it is done once for each change.
    drawn: Option<(String, Arc<Galley>)>,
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
        (known && contents.len() <= MOST).then(|| {
            let text = contents.replace("\r\n", "\n");
            let windows_lines = windows > 0;
            Edit { saved: text.clone(), text, windows_lines, saving: None, replace: false, drawn: None }
        })
    }

    pub fn is_changed(&self) -> bool {
        self.text != self.saved
    }

    fn on_disk(&self, text: &str) -> String {
        if self.windows_lines { text.replace('\n', "\r\n") } else { text.to_owned() }
    }

    fn lay_out(&mut self, ui: &Ui, text: &str, name: &str, look: Type) -> Arc<Galley> {
        if let Some((_, galley)) = self.drawn.as_ref().filter(|(drawn, _)| drawn == text) {
            return galley.clone();
        }
        let galley = ui.painter().layout_job(job(text, name, look));
        self.drawn = Some((text.to_owned(), galley.clone()));
        galley
    }
}

fn job(text: &str, name: &str, look: Type) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    for (piece, color, slanted) in highlight::colors(text, name) {
        job.append(&text[piece], 0.0, TextFormat { italics: slanted, ..Type { color, ..look }.format() });
    }
    job
}

impl App {
    /// The file was read again. What the person changed and did not save stays.
    pub fn refresh_edit(&mut self, path: &str, contents: Option<&str>) {
        if self.viewers.edits.get(path).is_some_and(Edit::is_changed) {
            return;
        }
        match contents.and_then(Edit::new) {
            Some(edit) => self.viewers.edits.insert(path.to_owned(), edit),
            None => self.viewers.edits.remove(path),
        };
    }

    fn save_file(&mut self, path: &str) {
        let folder = self.view_folder();
        let Some(edit) = self.viewers.edits.get_mut(path).filter(|edit| edit.is_changed()) else { return };
        if edit.saving.is_some() {
            return;
        }
        let mut payload = json!({ "cwd": folder, "relativePath": path, "contents": edit.on_disk(&edit.text) });
        if !std::mem::take(&mut edit.replace) {
            payload["ifRevisions"] = json!([revision(&edit.on_disk(&edit.saved))]);
        }
        edit.saving = Some(edit.text.clone());
        self.ask("projects.writeFile", payload, Topic::Saved(path.to_owned()));
    }

    pub fn file_saved(&mut self, path: &str, outcome: Result<Value, String>) {
        let Some(edit) = self.viewers.edits.get_mut(path) else { return };
        let saving = edit.saving.take();
        match outcome {
            Ok(_) => {
                edit.saved = saving.unwrap_or_default();
                self.reload_file(path);
            }
            Err(problem) => {
                edit.replace = problem == client::CHANGED_ON_DISK;
                let more = if edit.replace { " Save again to replace it with your text." } else { "" };
                self.say(format!("{path} was not saved. {problem}{more}"));
            }
        }
    }

    /// The buttons over a file and, if it can be changed, the file as a field. Gives whether it was drawn.
    pub fn edit_view(&mut self, ui: &mut Ui, area: Rect, path: &str) -> bool {
        let Some(mut edit) = self.viewers.edits.remove(path) else { return false };
        let painter = ui.painter().clone();
        let changed = edit.is_changed();
        let save = square(area.right() - 36.0, area.top() + 2.0, 24.0);
        let color = if changed { theme::PRIMARY } else { tint(MUTED, 0.5) };
        let mut wanted = icon_button(ui, save, "Save file", icons::SAVE, 14.0, color).on_hover_text("Ctrl+S").clicked();
        if changed {
            let words = if edit.saving.is_some() { "Saving…" } else { "Not saved" };
            let words = xs(MUTED).lay(&painter, words, 80.0);
            painter.galley(pos2(save.left() - 38.0 - words.size().x, area.top() + 6.0), words, MUTED);
        }
        let body = area.with_min_y(area.top() + 32.0);
        let look = sm(TEXT).size(13.0, LINE).mono();
        let lines = edit.text.matches('\n').count() + 1;
        let side = lines.to_string().len().max(2) as f32 * 7.8 + 28.0;
        let name = path.rsplit(['.', '/']).next().unwrap_or_default().to_owned();
        let id = ui.scope_id().with(("edit", path));
        if ui.memory(|memory| memory.has_focus(id)) {
            wanted |= ui.input_mut(|input| take_shortcut(input, Modifiers::COMMAND, Key::S));
        }
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(body));
        egui::ScrollArea::both().id_salt(("edit", path)).auto_shrink(false).show(&mut inside, |ui| {
            let corner = ui.max_rect().min;
            let mut text = std::mem::take(&mut edit.text);
            let mut layouter =
                |ui: &Ui, text: &dyn egui::TextBuffer, _: f32| edit.lay_out(ui, text.as_str(), &name, look);
            let wide = ui.clip_rect().width() - side;
            ui.horizontal_top(|ui| {
                ui.add_space(side);
                egui::TextEdit::multiline(&mut text)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .code_editor()
                    .desired_width(wide)
                    .min_size(vec2(0.0, body.height()))
                    .layouter(&mut layouter)
                    .show(ui);
            });
            edit.text = text;
            // The numbers stay where they are when the text is scrolled sideways.
            let clip = ui.clip_rect();
            theme::fill(ui.painter(), clip.with_max_x(clip.left() + side - 6.0), 0.0, theme::CANVAS);
            let first = ((clip.top() - corner.y) / LINE).floor().max(0.0) as usize;
            let last = (((clip.bottom() - corner.y) / LINE).ceil().max(0.0) as usize).min(lines);
            for line in first..last {
                let number = Type { color: tint(MUTED, 0.6), ..look }.lay(ui.painter(), &(line + 1).to_string(), 90.0);
                let at = pos2(clip.left() + side - 16.0 - number.size().x, corner.y + line as f32 * LINE);
                ui.painter().galley(at, number, Color32::PLACEHOLDER);
            }
        });
        self.viewers.edits.insert(path.to_owned(), edit);
        if wanted {
            self.save_file(path);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
