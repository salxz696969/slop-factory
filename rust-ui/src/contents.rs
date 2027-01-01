//! Looking for words in the files of the project, over the whole window, as Ctrl+Shift+F does.

use crate::app::{App, Topic};
use crate::file_icons;
use crate::highlight;
use crate::keyboard::field_id;
use crate::mascot::Scene;
use crate::palette::{foot, sheet_frame};
use crate::reader::Hint;
use crate::room;
use crate::theme::{self, icons, sm, tint, xs};
use eframe::egui::{self, Color32, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::time::Duration;

/// So long the typing must rest before the server looks.
const REST: i64 = 150;
const MOST: usize = 500;

/// What is looked for, and how.
#[derive(Clone, Default, PartialEq)]
struct Wanted {
    text: String,
    /// Upper and lower case, whole words, and a regular expression.
    ways: [bool; 3],
}

struct Match {
    path: String,
    line: usize,
    text: String,
    /// Where the words stand in the text, in bytes.
    places: Vec<(usize, usize)>,
}

#[derive(Default)]
pub struct Contents {
    /// The field, which is written in, and its three buttons.
    wanted: Wanted,
    typed: Wanted,
    since: i64,
    asked: bool,
    /// The number of the last question, so that an old answer is not taken for a new one.
    number: u64,
    waits: bool,
    /// What the matches were found with.
    found: Option<Wanted>,
    matches: Vec<Match>,
    truncated: bool,
    bad_pattern: bool,
    problem: Option<String>,
    place: usize,
    fresh: bool,
    /// Escape goes back to the list of commands, where this was chosen.
    pub from_list: bool,
}

impl Contents {
    pub fn new(from_list: bool) -> Self {
        Contents { fresh: true, from_list, ..Contents::default() }
    }

    #[cfg(all(test, not(windows)))]
    pub fn text(&self) -> &str {
        &self.wanted.text
    }

    fn files(&self) -> usize {
        let mut files: Vec<&str> = self.matches.iter().map(|found| found.path.as_str()).collect();
        files.sort_unstable();
        files.dedup();
        files.len()
    }

    /// The line over the matches, and whether it is about something wrong.
    fn status(&self) -> Option<(String, bool)> {
        let blank = self.wanted.text.trim().is_empty();
        if let Some(problem) = self.problem.as_ref().filter(|_| !blank) {
            return Some((problem.clone(), true));
        }
        if blank {
            return None;
        }
        if self.waits {
            return Some(("Searching…".into(), false));
        }
        if self.bad_pattern {
            return Some(("Invalid regular expression".into(), true));
        }
        let (count, files) = (self.matches.len(), self.files());
        let file = if files == 1 { "file" } else { "files" };
        let results = match (self.truncated, count) {
            (true, _) => "+ results",
            (_, 1) => " result",
            _ => " results",
        };
        Some((format!("{count}{results} in {files} {file}"), false))
    }
}

/// The byte where so many units of UTF-16 end, in which the server counts.
fn byte_at(text: &str, units: usize) -> usize {
    let mut left = units;
    for (at, letter) in text.char_indices() {
        if left == 0 {
            return at;
        }
        left = left.saturating_sub(letter.len_utf16());
    }
    text.len()
}

fn matches(answer: &Value) -> Vec<Match> {
    let read = |found: &Value| {
        let text = found["lineContent"].as_str()?.to_owned();
        let at = |range: &Value, name: &str| byte_at(&text, range[name].as_u64().unwrap_or(0) as usize);
        let ranges = found["matchRanges"].as_array().into_iter().flatten();
        let mut places: Vec<_> = ranges.map(|range| (at(range, "start"), at(range, "end"))).collect();
        places.sort_unstable();
        let line = found["lineNumber"].as_u64()? as usize;
        Some(Match { path: found["path"].as_str()?.to_owned(), line, places, text })
    };
    answer["matches"].as_array().into_iter().flatten().filter_map(read).collect()
}

/// A line of code in its colors, with a mark behind the words that were looked for.
fn line_job(found: &Match) -> egui::text::LayoutJob {
    let name = found.path.rsplit(['.', '/']).next().unwrap_or_default();
    let mut job = egui::text::LayoutJob::default();
    for (range, color, slanted) in highlight::colors(&found.text, name) {
        let mut at = range.start;
        while at < range.end {
            let inside = found.places.iter().find(|(from, to)| *from <= at && at < *to);
            let next = match inside {
                Some((_, to)) => *to,
                None => found.places.iter().map(|(from, _)| *from).filter(|from| *from > at).min().unwrap_or(range.end),
            };
            let end = next.min(range.end);
            let mut look = xs(color).mono().size(12.0, 16.0).format();
            look.italics = slanted;
            look.background = if inside.is_some() { tint(theme::primary(), 0.25) } else { Color32::TRANSPARENT };
            job.append(&found.text[at..end], 0.0, look);
            at = end;
        }
    }
    job
}

impl App {
    /// Opens the search in the files, or nothing when no project is there.
    pub fn open_contents(&mut self, from_list: bool) {
        if !from_list {
            self.open_palette();
        }
        self.palette.contents = Some(Contents::new(from_list));
    }

    /// Asks once the typing rests. The old matches stay until the answer is there.
    fn look_in_files(&mut self) {
        let now = self.now;
        let folder = self.view_folder();
        let Some(contents) = &mut self.palette.contents else { return };
        if contents.typed != contents.wanted {
            contents.typed.clone_from(&contents.wanted);
            (contents.since, contents.asked, contents.waits) = (now, false, true);
            contents.number += 1;
            contents.problem = None;
            if contents.found.as_ref().is_some_and(|found| found.ways != contents.wanted.ways) {
                contents.matches.clear();
            }
        }
        if contents.wanted.text.trim().is_empty() || folder.is_empty() {
            (contents.waits, contents.found) = (false, None);
            contents.matches.clear();
            return;
        }
        if contents.asked {
            return;
        }
        let rest = REST - (now - contents.since);
        if rest > 0 {
            return self.ctx.request_repaint_after(Duration::from_millis(rest.unsigned_abs()));
        }
        contents.asked = true;
        let [case, word, pattern] = contents.wanted.ways;
        let payload = json!({
            "cwd": folder, "query": contents.wanted.text, "limit": MOST,
            "caseSensitive": case, "wholeWord": word, "useRegex": pattern,
        });
        let topic = Topic::Contents(contents.number);
        self.ask("projects.searchContents", payload, topic);
    }

    pub fn hear_contents(&mut self, number: u64, outcome: Result<Value, String>) {
        let contents = self.palette.contents.as_mut().filter(|contents| contents.number == number);
        let Some(contents) = contents else { return };
        contents.waits = false;
        contents.found = Some(contents.typed.clone());
        contents.place = 0;
        match outcome {
            Ok(answer) => {
                contents.matches = matches(&answer);
                contents.truncated = answer["truncated"] == true;
                contents.bad_pattern = answer["regexFallbackError"].is_string();
            }
            Err(problem) => {
                contents.matches.clear();
                contents.problem = Some(problem);
            }
        }
    }

    pub fn contents_window(&mut self, ui: &mut Ui) {
        self.look_in_files();
        let project = self.project_id().map(|id| self.project_name(&id)).unwrap_or_default();
        let any_folder = !self.view_folder().is_empty();
        let Some(contents) = &mut self.palette.contents else { return };
        let count = contents.matches.len();
        let key = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        let (down, up) = (key(Key::ArrowDown), key(Key::ArrowUp));
        let (enter, mut close) = (key(Key::Enter), key(Key::Escape));
        if count > 0 {
            let step = if down {
                1
            } else if up {
                count - 1
            } else {
                0
            };
            contents.place = (contents.place.min(count - 1) + step) % count;
        }
        let sheet = room::width(ui.ctx(), 574.0);
        let top = crate::palette::top_of(ui.ctx());
        let high =
            egui::Modal::default_area(egui::Id::unique("palette")).anchor(egui::Align2::CENTER_TOP, vec2(0.0, top));
        let modal = egui::Modal::new(egui::Id::unique("palette")).frame(sheet_frame(12)).area(high);
        let mut chosen = None;
        let shown = modal.backdrop_color(crate::palette::scrim()).show(ui.ctx(), |ui| {
            let (rect, _) =
                ui.allocate_exact_size(vec2(sheet, 88.0 + room::list_height(ui.ctx(), 330.0, 88.0)), Sense::hover());
            let painter = ui.painter().clone();
            icons::SEARCH.at(&painter, rect.min + vec2(19.0, 16.0), 16.0, theme::muted());
            let field = Rect::from_min_size(rect.min + vec2(41.0, 14.0), vec2(sheet - 189.0, 20.0));
            let edit = egui::TextEdit::singleline(&mut contents.wanted.text).frame(egui::Frame::NONE);
            let edit = edit.id(field_id(ui, "contents"));
            let edit = ui.put(field, edit.margin(egui::Margin::ZERO).font(sm(theme::text()).format().font_id));
            if contents.wanted.text.is_empty() {
                sm(theme::muted()).within(&painter, field.min, &format!("Search in {project}"), sheet - 194.0);
            }
            if std::mem::take(&mut contents.fresh) || !edit.has_focus() {
                edit.request_focus();
            }
            let group = Rect::from_min_size(pos2(rect.right() - 135.0, rect.top() + 9.0), vec2(125.0, 30.0));
            theme::fill(&painter, group, 8.0, theme::popup_control());
            let ways = [("Aa", "Match case"), ("ab", "Match whole word"), (".*", "Use regular expression")];
            for (place, (sign, name)) in ways.into_iter().enumerate() {
                let spot = Rect::from_min_size(group.min + vec2(3.0 + place as f32 * 41.0, 3.0), vec2(37.0, 24.0));
                let response = ui.interact(spot, ui.scope_id().with(name), Sense::click());
                let on = contents.wanted.ways[place];
                if on || response.hovered() {
                    theme::fill(&painter, spot, 6.0, if on { theme::popup_row() } else { tint(theme::text(), 0.07) });
                }
                let color = if on { theme::text() } else { theme::muted() };
                let words = sm(color).mono().lay(&painter, sign, 30.0);
                let at = spot.center() - words.size() / 2.0;
                if place == 1 {
                    let line = at + vec2(0.0, words.size().y - 1.0);
                    painter.hline(line.x..=line.x + words.size().x, line.y, egui::Stroke::new(1.0, color));
                }
                painter.galley(at, words, color);
                let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(name);
                if response.clicked() {
                    contents.wanted.ways[place] = !on;
                }
            }
            foot(ui, rect, "", "Open file", "Back");
            let mut list = Rect::from_min_max(rect.min + vec2(0.0, 48.0), pos2(rect.right(), rect.bottom() - 40.0));
            if let Some((words, wrong)) = contents.status() {
                let color = if wrong { theme::error_text() } else { theme::muted() };
                xs(color).within(&painter, list.min + vec2(12.0, 10.0), &words, sheet - 24.0);
                theme::rule(&painter, rect.left(), rect.right(), list.top() + 35.0, theme::border());
                list.min.y += 36.0;
            }
            if contents.matches.is_empty() {
                let words = match contents.status() {
                    _ if !any_folder => "Open a project first",
                    None => "Search all files",
                    Some((_, false)) if !contents.waits => "Nothing found",
                    _ => "",
                };
                let of = if any_folder { Scene::Search } else { Scene::Folder };
                if !words.is_empty() {
                    crate::mascot::state(ui, list, of, words, "");
                }
                return;
            }
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(list));
            egui::ScrollArea::vertical().id_salt("contents").auto_shrink(false).show(&mut inner, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(8.0);
                let numbers = contents.matches.iter().map(|found| found.line).max().unwrap_or(0).to_string();
                let column = 40f32.max(numbers.len() as f32 * 7.2);
                let matches = &contents.matches;
                for (number, found) in matches.iter().enumerate() {
                    if number == 0 || matches[number - 1].path != found.path {
                        if number > 0 {
                            ui.add_space(8.0);
                        }
                        let (head, _) = ui.allocate_exact_size(vec2(sheet, 32.0), Sense::hover());
                        if ui.is_rect_visible(head) {
                            let count = matches.iter().filter(|it| it.path == found.path).count();
                            file_line(ui, head, &found.path, count);
                        }
                    }
                    let (row, response) = ui.allocate_exact_size(vec2(sheet, 28.0), Sense::click());
                    if number == contents.place && (down || up) {
                        let edge = if number == 0 { 60.0 } else { 8.0 };
                        ui.scroll_to_rect(row.expand2(vec2(0.0, edge)), None);
                    }
                    if response.hovered() && ui.input(|input| input.pointer.is_moving()) {
                        contents.place = number;
                    }
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                        || (enter && !contents.waits && number == contents.place)
                    {
                        chosen = Some((found.path.clone(), found.line));
                    }
                    if !ui.is_rect_visible(row) {
                        continue;
                    }
                    theme::row(ui.painter(), row, 0.0, number == contents.place);
                    let dim = theme::row_small(number == contents.place);
                    let count = xs(dim).mono().lay(ui.painter(), &found.line.to_string(), 90.0);
                    let at = pos2(row.left() + 12.0 + column - count.size().x, row.top() + 6.0);
                    ui.painter().galley(at, count, dim);
                    let left = row.left() + 24.0 + column;
                    let mut job = line_job(found);
                    job.wrap = egui::text::TextWrapping {
                        max_width: row.right() - 12.0 - left,
                        max_rows: 1,
                        break_anywhere: true,
                        overflow_character: Some('…'),
                    };
                    let words = ui.painter().layout_job(job);
                    ui.painter().galley(pos2(left, row.top() + 6.0), words, theme::text());
                }
                ui.add_space(8.0);
            });
        });
        close |= shown.backdrop_response.clicked();
        if let Some((path, line)) = chosen {
            self.palette.open = false;
            self.open_file_at(path, Some(line));
        } else if close {
            let from_list = contents.from_list;
            self.palette.contents = None;
            if !from_list || shown.backdrop_response.clicked() {
                self.palette.open = false;
                self.composer.focus = true;
            }
        }
    }
}

/// The name of a file over its matches, with their number.
fn file_line(ui: &Ui, row: Rect, path: &str, count: usize) {
    let painter = ui.painter();
    file_icons::draw(painter, row.min + vec2(12.0, 9.0), 14.0, path);
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    let end = xs(theme::text()).weight(500.0).within(painter, row.min + vec2(34.0, 8.0), name, 250.0);
    xs(theme::muted()).within(painter, row.min + vec2(42.0 + end, 8.0), folder, row.width() - 114.0 - end);
    let words = xs(theme::muted()).size(10.0, 14.0).lay(painter, &count.to_string(), 40.0);
    let size = vec2((words.size().x + 12.0).max(18.0), 18.0);
    let mark = Rect::from_min_size(pos2(row.right() - 12.0 - size.x, row.top() + 7.0), size);
    theme::fill(painter, mark, 9.0, theme::popup_control());
    painter.galley(mark.center() - words.size() / 2.0, words, theme::muted());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake::window;

    #[test]
    fn words_in_files_are_found_and_opened_at_their_line() {
        let (mut app, mut wire) = window();
        app.open_contents(false);
        app.palette.contents.as_mut().unwrap().wanted.text = "price".into();
        app.look_in_files();
        app.now += REST;
        app.look_in_files();
        let (id, payload) = wire.asked("projects.searchContents");
        assert_eq!((payload["cwd"].as_str(), payload["query"].as_str()), (Some("/p"), Some("price")));
        let range = json!([{ "start": 3, "end": 8 }]);
        let found = json!({ "path": "src/a.ts", "lineNumber": 7, "lineContent": "😀 price", "matchRanges": range });
        app.finish(id, Ok(json!({ "matches": [found], "truncated": false })));
        let contents = app.palette.contents.as_ref().unwrap();
        assert_eq!(contents.status(), Some(("1 result in 1 file".into(), false)));
        assert_eq!(&contents.matches[0].text[contents.matches[0].places[0].0..], "price");
        // The answer to words that were changed since then is not shown.
        app.palette.contents.as_mut().unwrap().wanted.text = "prices".into();
        app.look_in_files();
        app.now += REST;
        app.look_in_files();
        let (old, _) = wire.asked("projects.searchContents");
        app.palette.contents.as_mut().unwrap().wanted.text = "x".into();
        app.look_in_files();
        app.finish(old, Ok(json!({ "matches": [], "truncated": false })));
        assert_eq!(app.palette.contents.as_ref().unwrap().matches.len(), 1);
    }
}
