//! Changes line by line: under each other or side by side, with comments that go to the agent.

use crate::app::App;
use crate::bar::square;
use crate::composer::{button, take_shortcut};
use crate::diff::{File, Kind, Line};
use crate::theme::{self, icons, sm, tint, xs};
use eframe::egui::{self, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};

pub const EDITOR: f32 = 122.0;
pub const COMMENT: f32 = 40.0;

/// A comment that is being written, below a line of a file.
pub struct Draft {
    pub path: String,
    pub line: usize,
    /// The number of that line and what it says, to find it again when the changes are read again.
    range: String,
    code: String,
    text: String,
    fresh: bool,
}

/// What a row of a file shows. Numbers are places in its list of lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    One(usize),
    /// Before on the left, after on the right.
    Pair(Option<usize>, Option<usize>),
}

impl Row {
    fn holds(self, line: usize) -> bool {
        match self {
            Row::One(one) => one == line,
            Row::Pair(before, after) => before == Some(line) || after == Some(line),
        }
    }
}

/// The rows of a file. Side by side, what was removed stands beside what came for it.
pub fn rows(file: &File, split: bool) -> Vec<Row> {
    if !split {
        return (0..file.lines.len()).map(Row::One).collect();
    }
    let kind = |place: usize| match file.lines.get(place) {
        Some(Line::Text { kind, .. }) => Some(*kind),
        _ => None,
    };
    let mut rows = Vec::with_capacity(file.lines.len());
    let mut at = 0;
    while at < file.lines.len() {
        match kind(at) {
            None => rows.push(Row::One(at)),
            Some(Kind::Same) => rows.push(Row::Pair(Some(at), Some(at))),
            Some(_) => {
                let run = |from: usize, what: Kind| (from..).take_while(|place| kind(*place) == Some(what)).count();
                let removed = run(at, Kind::Removed);
                let added = run(at + removed, Kind::Added);
                let side = |count: usize, from: usize, row: usize| (row < count).then_some(from + row);
                for row in 0..removed.max(added) {
                    rows.push(Row::Pair(side(removed, at, row), side(added, at + removed, row)));
                }
                at += removed + added;
                continue;
            }
        }
        at += 1;
    }
    rows
}

/// What the agent gets to know about the line of a comment.
fn record(id: &str, path: &str, line: &Line, text: &str, section: &str) -> Option<Value> {
    let Line::Text { kind, old, new, text: code, .. } = line else { return None };
    let (number, range, head) = match kind {
        Kind::Added => (new, format!("+{new}"), format!("@@ -{new},0 +{new},1 @@\n+{code}")),
        Kind::Removed => (old, format!("-{old}"), format!("@@ -{old},1 +{old},0 @@\n-{code}")),
        Kind::Same => (new, format!("{new}"), format!("@@ -{old},1 +{new},1 @@\n {code}")),
    };
    let name = path.rsplit('/').next().unwrap_or(path).replace(['[', ']', '\\', '(', ')'], " ");
    Some(json!({
        "version": 1, "kind": "review-comment", "contextId": id, "label": format!("{} L{number}", name.trim()),
        "sectionId": "branch", "sectionTitle": section, "filePath": path, "startIndex": number, "endIndex": number,
        "rangeLabel": range, "text": text, "diff": head, "fenceLanguage": "diff",
    }))
}

/// The number of a line as a comment names it.
fn range_of(line: &Line) -> Option<String> {
    let Line::Text { kind, old, new, .. } = line else { return None };
    Some(match kind {
        Kind::Added => format!("+{new}"),
        Kind::Removed => format!("-{old}"),
        Kind::Same => new.to_string(),
    })
}

fn code_of(line: &Line) -> &str {
    if let Line::Text { text, .. } = line { text } else { "" }
}

/// What stands below a row: comments of the message box, and the one being written.
pub struct Below<'a> {
    pub comments: Vec<(&'a str, &'a str)>,
    pub writing: bool,
}

impl Below<'_> {
    pub fn height(&self) -> f32 {
        self.comments.len() as f32 * COMMENT + if self.writing { EDITOR } else { 0.0 }
    }
}

/// The comments on the lines of one file: the line, the id and the text of each.
pub fn comments<'a>(records: impl Iterator<Item = &'a Value>, file: &File) -> Vec<(usize, &'a str, &'a str)> {
    let mut found = Vec::new();
    for one in records.filter(|one| one["kind"] == "review-comment" && one["filePath"] == file.path.as_str()) {
        let range = one["rangeLabel"].as_str().unwrap_or_default();
        let line = file.lines.iter().position(|line| range_of(line).as_deref() == Some(range));
        if let (Some(line), Some(id), Some(text)) = (line, one["contextId"].as_str(), one["text"].as_str()) {
            found.push((line, id, text));
        }
    }
    found
}

pub fn below<'a>(row: Row, comments: &[(usize, &'a str, &'a str)], writing: Option<usize>) -> Below<'a> {
    let own = comments.iter().filter(|(line, ..)| row.holds(*line));
    Below {
        comments: own.map(|(_, id, text)| (*id, *text)).collect(),
        writing: writing.is_some_and(|line| row.holds(line)),
    }
}

impl App {
    /// The records of comments whose chip is still in the message box.
    pub fn open_comments(&self) -> impl Iterator<Item = &Value> {
        let draft = self.stored.drafts.get(&self.draft_key()).map(String::as_str).unwrap_or_default();
        let there = move |id: &String| draft.contains(&format!("/{id})"));
        self.stored.records.iter().filter(move |(id, _)| there(id)).map(|(_, record)| record)
    }

    /// Puts the comment into the message box, as one piece.
    pub fn add_comment(&mut self, path: &str, line: &Line, text: &str) {
        let id = format!("review-comment_{}", crate::app::new_id());
        let section = match &self.viewers.compare {
            crate::branches::Compare::Commit(..) => "Commit",
            crate::branches::Compare::Turn(turn) => &format!("Turn {turn}"),
            _ => "Changes",
        };
        let Some(record) = record(&id, path, line, text, section) else { return };
        let label = record["label"].as_str().unwrap_or_default().to_owned();
        self.stored.records.insert(id.clone(), record);
        self.add_reference("review-comment", &id, &label);
    }

    pub fn remove_comment(&mut self, id: &str) {
        self.stored.records.remove(id);
        let key = self.draft_key();
        if let Some(draft) = self.stored.drafts.get_mut(&key) {
            let chip = crate::chips::chips(draft).into_iter().find(|chip| draft[chip.all.clone()].contains(id));
            if let Some(chip) = chip {
                draft.replace_range(chip.all, "");
                *draft = draft.trim().to_owned();
            }
        }
    }
}

/// The plus beside the line under the pointer. Gives whether it was clicked.
pub fn plus(ui: &Ui, row: Rect, id: egui::Id) -> bool {
    if !ui.rect_contains_pointer(row) {
        return false;
    }
    let place = square(row.left() + 23.0, row.top(), 20.0);
    let response = ui.interact(place, id, Sense::click());
    theme::fill(ui.painter(), place, 6.0, if response.hovered() { theme::primary_hover() } else { theme::primary() });
    icons::PLUS.draw(ui.painter(), place.center(), 14.0, theme::on_primary());
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Comment on this line").clicked()
}

/// Shows that a line has no counterpart on this side.
pub fn nothing(ui: &Ui, row: Rect) {
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(row));
    let line = egui::Stroke::new(1.0, tint(theme::text(), 0.07));
    let mut x = row.left() - row.height();
    while x < row.right() {
        painter.line_segment([pos2(x, row.bottom()), pos2(x + row.height(), row.top())], line);
        x += 6.0;
    }
}

/// A comment below its line. Gives whether it shall go.
pub fn comment(ui: &Ui, place: Rect, id: &str, text: &str) -> bool {
    let painter = ui.painter();
    painter.rect_filled(place, 0.0, theme::code());
    painter.rect_filled(place.with_max_x(place.left() + 1.0), 0.0, theme::focus_line());
    icons::MESSAGE_CIRCLE.at(painter, place.min + vec2(12.0, 13.0), 14.0, theme::focus_line());
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (line, color) = if line.is_empty() { ("Quote", theme::muted()) } else { (line.as_str(), theme::text()) };
    let text_id = ui.scope_id().with(("comment", id));
    sm(color).selectable(ui, place.min + vec2(38.0, 10.0), line, place.width() - 80.0, text_id);
    let cross = square(place.right() - 34.0, place.top() + 8.0, 24.0);
    crate::bar::icon_button(ui, cross, &format!("Remove comment {id}"), icons::X, 14.0, theme::muted()).clicked()
}

pub enum Written {
    Nothing,
    Cancelled,
    Done(String),
}

impl Draft {
    pub fn new(path: &str, line: usize, of: &Line) -> Self {
        let (range, code) = (range_of(of).unwrap_or_default(), code_of(of).to_owned());
        Draft { path: path.to_owned(), line, range, code, text: String::new(), fresh: true }
    }

    /// One comment is written at a time, and one with words does not go for a click on another line.
    pub fn is_begun(&self) -> bool {
        !self.text.trim().is_empty()
    }

    pub fn focus(&mut self) {
        self.fresh = true;
    }

    pub fn text(self) -> String {
        self.text
    }

    /// Finds the line in changes that were read again. Gives whether it is still there.
    pub fn follow(&mut self, files: &[File]) -> bool {
        let Some(file) = files.iter().find(|file| file.path == self.path) else { return false };
        let same = file
            .lines
            .iter()
            .enumerate()
            .filter(|(_, line)| matches!(line, Line::Text { .. }) && code_of(line) == self.code);
        let exact = |line: &Line| range_of(line).as_deref() == Some(&self.range);
        let nearest = same.min_by_key(|(place, line)| (!exact(line), place.abs_diff(self.line)));
        let Some((place, line)) = nearest else { return false };
        (self.line, self.range) = (place, range_of(line).unwrap_or_default());
        true
    }

    /// The field for a comment below its line.
    pub fn show(&mut self, ui: &mut Ui, place: Rect) -> Written {
        let painter = ui.painter().clone();
        painter.rect_filled(place, 0.0, theme::code());
        let field = Rect::from_min_size(place.min + vec2(14.0, 12.0), vec2(place.width() - 28.0, 66.0));
        theme::fill(&painter, field, 8.0, theme::field());
        let id = ui.scope_id().with("comment");
        let mut done = false;
        let mut cancelled = false;
        if ui.memory(|memory| memory.has_focus(id)) {
            theme::outline(&painter, field, 8.0, theme::focus_line());
            done = ui.input_mut(|input| take_shortcut(input, Modifiers::COMMAND, Key::Enter));
            cancelled = ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape));
        }
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(field.shrink2(vec2(10.0, 6.0))));
        egui::ScrollArea::vertical().id_salt("comment text").auto_shrink(false).show(&mut inside, |ui| {
            let edit = egui::TextEdit::multiline(&mut self.text).id(id).frame(egui::Frame::NONE);
            let edit = edit.margin(egui::Margin::ZERO).font(sm(theme::text()).format().font_id).desired_rows(2);
            let edit = ui.add(edit.desired_width(f32::INFINITY));
            if std::mem::take(&mut self.fresh) {
                edit.request_focus();
            }
        });
        let line = field.bottom() + 6.0;
        xs(theme::muted()).size(11.0, 16.0).label(ui, pos2(field.left(), line + 4.0), "Ctrl + Enter to send");
        let ready = !self.text.trim().is_empty();
        let send = Rect::from_min_size(pos2(field.right() - 78.0, line), vec2(78.0, 24.0));
        done |= button(ui, send, "Comment", "Comment", ready).clicked();
        let back = Rect::from_min_size(pos2(send.left() - 68.0, line), vec2(60.0, 24.0));
        // The line alone, without words about it.
        let quote = Rect::from_min_size(pos2(back.left() - 64.0, line), vec2(56.0, 24.0));
        let quotes = button(ui, quote, "Quote", "Quote this line", false).clicked();
        cancelled |= button(ui, back, "Cancel", "Cancel comment", false).clicked();
        match (cancelled, done && ready) {
            (true, _) => Written::Cancelled,
            (_, true) => Written::Done(self.text.trim().to_owned()),
            _ if quotes => Written::Done(self.text.trim().to_owned()),
            _ => Written::Nothing,
        }
    }
}

/// The two buttons that choose how changes stand. Gives whether they stand side by side after it.
pub fn layout_buttons(ui: &Ui, right: f32, top: f32, split: bool) -> bool {
    let group = Rect::from_min_size(pos2(right - 68.0, top), vec2(68.0, 28.0));
    theme::fill(ui.painter(), group, 8.0, theme::control_rest());
    let mut chosen = split;
    for (left, name, icon, on, to) in [
        (2.0, "Stacked diff view", icons::ROWS_2, !split, false),
        (34.0, "Split diff view", icons::COLUMNS_2, split, true),
    ] {
        let place = Rect::from_min_size(group.min + vec2(left, 2.0), vec2(32.0, 24.0));
        let response = ui.interact(place, ui.scope_id().with(name), Sense::click());
        if on || response.hovered() {
            theme::fill(ui.painter(), place, 6.0, if on { theme::active() } else { theme::hover() });
        }
        icon.draw(ui.painter(), place.center(), 14.0, if on { theme::text() } else { theme::muted() });
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(name).clicked() {
            chosen = to;
        }
    }
    chosen
}

/// A button that stays pressed while something is on.
pub fn toggle(ui: &Ui, place: Rect, name: &str, icon: theme::Icon, on: bool) -> bool {
    let response = ui.interact(place, ui.scope_id().with(icon.0), Sense::click());
    if on || response.hovered() {
        theme::fill(ui.painter(), place, 8.0, if on { theme::control_rest() } else { theme::hover() });
    }
    icon.draw(ui.painter(), place.center(), 14.0, if on { theme::text() } else { theme::muted() });
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(name).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> File {
        let patch = "diff --git a/x.rs b/x.rs\n--- a/x.rs\n+++ b/x.rs\n@@ -1,3 +1,4 @@\n fn main() {\n-    a\n+    b\n+    c\n }\n";
        crate::diff::read(patch).remove(0)
    }

    #[test]
    fn what_was_removed_stands_beside_what_came() {
        let file = file();
        let pairs = rows(&file, true);
        let wanted = [(Some(0), Some(0)), (Some(1), Some(2)), (None, Some(3)), (Some(4), Some(4))];
        assert_eq!(pairs, wanted.map(|(before, after)| Row::Pair(before, after)));
        assert_eq!(rows(&file, false).len(), 5);
    }

    #[test]
    fn a_comment_follows_its_line() {
        let mut file = file();
        let mut draft = Draft::new("x.rs", 2, &file.lines[2]);
        file.lines.insert(0, Line::Gap("new".into()));
        assert!(draft.follow(std::slice::from_ref(&file)) && draft.line == 3);
        file.lines.remove(3);
        assert!(!draft.follow(&[file]));
    }

    #[test]
    fn a_comment_says_its_line_and_is_found_again() {
        let file = file();
        let made = record("review-comment_1", "x.rs", &file.lines[2], "Why?", "Changes").unwrap();
        assert_eq!((made["rangeLabel"].as_str(), made["startIndex"].as_u64()), (Some("+2"), Some(2)));
        assert_eq!(made["diff"], "@@ -2,0 +2,1 @@\n+    b");
        assert_eq!(made["label"], "x.rs L2");
        assert_eq!(comments([&made].into_iter(), &file), [(2, "review-comment_1", "Why?")]);
        let below = below(Row::Pair(Some(1), Some(2)), &comments([&made].into_iter(), &file), Some(1));
        assert_eq!((below.comments.len(), below.writing), (1, true));
    }
}
