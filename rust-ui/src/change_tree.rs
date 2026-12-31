//! The tree of the changed files beside the changes. A click on a file opens it there and brings it to the screen.

use crate::app::App;
use crate::bar::{icon_button, square};
use crate::diff::{Change, File};
use crate::theme::{self, icons, sm};
use eframe::egui::{self, Color32, Rect, Sense, Ui, pos2, vec2};
use std::collections::BTreeSet;

pub const WIDE: f32 = 256.0;
const ROW: f32 = 24.0;

/// A folder, or a file by its place among the changes.
#[derive(Debug, PartialEq)]
struct Row {
    path: String,
    name: String,
    depth: usize,
    file: Option<usize>,
}

/// By name, as in the web app, and a folder with nothing but another folder in it is one row with that.
fn rows(paths: &[&str], closed: &BTreeSet<String>) -> Vec<Row> {
    let mut rows = Vec::new();
    let all: Vec<(usize, &str)> = paths.iter().copied().enumerate().collect();
    add(&all, "", 0, closed, &mut rows);
    rows
}

fn add(files: &[(usize, &str)], folder: &str, depth: usize, closed: &BTreeSet<String>, rows: &mut Vec<Row>) {
    let rest = |path: &str| path[folder.len()..].to_owned();
    let mut names: Vec<(String, bool)> = files
        .iter()
        .map(|(_, path)| match rest(path).split_once('/') {
            Some((name, _)) => (name.to_owned(), true),
            None => (rest(path), false),
        })
        .collect();
    names.sort_by_key(|(name, _)| name.to_lowercase());
    names.dedup();
    for (name, is_folder) in names {
        if !is_folder {
            let path = format!("{folder}{name}");
            let file = files.iter().find(|(_, known)| *known == path).map(|(place, _)| *place);
            rows.push(Row { path, name, depth, file });
            continue;
        }
        let (mut whole, mut shown) = (format!("{folder}{name}/"), name);
        let inside: Vec<_> = files.iter().filter(|(_, path)| path.starts_with(&whole)).copied().collect();
        while let Some((next, _)) = inside[0].1[whole.len()..].split_once('/') {
            let deeper = format!("{whole}{next}/");
            if !inside.iter().all(|(_, path)| path.starts_with(&deeper)) {
                break;
            }
            shown = format!("{shown}/{next}");
            whole = deeper;
        }
        let is_closed = closed.contains(&whole);
        rows.push(Row { path: whole.clone(), name: shown, depth, file: None });
        if !is_closed {
            add(&inside, &whole, depth + 1, closed, rows);
        }
    }
}

fn look(change: &Change) -> (&'static str, Color32) {
    match change {
        Change::New => ("A", theme::success()),
        Change::Changed => ("M", theme::info_text()),
        Change::Renamed => ("R", theme::warning_text()),
        Change::Deleted => ("D", theme::error_text()),
    }
}

impl App {
    /// Gives the path of the file that was clicked.
    pub fn change_tree(
        &self,
        ui: &mut Ui,
        area: Rect,
        files: &[File],
        closed: &mut BTreeSet<String>,
    ) -> Option<String> {
        let painter = ui.painter().clone();
        painter.rect_filled(area.with_max_x(area.left() + 1.0), 0.0, theme::border());
        sm(theme::text()).size(12.0, 20.0).weight(500.0).at(&painter, area.min + vec2(13.0, 11.0), "Files");
        let count = sm(theme::muted()).size(12.0, 16.0).lay(&painter, &files.len().to_string(), 60.0);
        painter.galley(pos2(area.right() - 36.0 - count.size().x, area.top() + 13.0), count, theme::muted());
        let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
        let folders = |closed: &BTreeSet<String>| {
            let folders = rows(&paths, closed).into_iter().filter(|row| row.file.is_none());
            folders.map(|row| row.path).collect::<BTreeSet<_>>()
        };
        let every = folders(&BTreeSet::new());
        if !every.is_empty() {
            let open = closed.is_empty();
            let (name, icon) = match open {
                true => ("Collapse all folders", icons::CHEVRONS_DOWN_UP),
                false => ("Expand all folders", icons::CHEVRONS_UP_DOWN),
            };
            let fold = square(area.right() - 32.0, area.top() + 9.0, 24.0);
            if icon_button(ui, fold, name, icon, 14.0, theme::muted()).clicked() {
                *closed = if open { every } else { BTreeSet::new() };
            }
        }
        let rows = rows(&paths, closed);
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area.with_min_y(area.top() + 47.0)));
        let mut chosen = None;
        let scroll = egui::ScrollArea::vertical().id_salt("tree of changes").auto_shrink(false);
        scroll.show_rows(&mut inside, ROW, rows.len(), |ui, range| {
            for row in &rows[range] {
                let (place, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                let painter = ui.painter();
                if response.hovered() {
                    theme::fill(painter, place.shrink2(vec2(8.0, 0.0)), 6.0, theme::hover());
                }
                let left = place.left() + 23.0 + row.depth as f32 * 18.0;
                let words = |color| sm(color).size(12.0, 20.0);
                let at = pos2(left + 20.0, place.top() + 2.0);
                let sign = place.right_center() - vec2(29.0, 0.0);
                match row.file {
                    None => {
                        let open = !closed.contains(&row.path);
                        crate::motion::chevron(
                            painter,
                            pos2(left - 6.0, place.center().y),
                            12.0,
                            theme::muted(),
                            f32::from(u8::from(open)),
                        );
                        crate::file_icons::draw_folder(painter, pos2(left, place.top() + 4.0), 16.0, &row.path, open);
                        words(theme::text()).within(painter, at, &row.name, sign.x - at.x - 12.0);
                        painter.circle_filled(sign, 3.0, theme::tint(theme::info_text(), 0.55));
                    }
                    Some(file) => {
                        let (letter, color) = look(&files[file].change);
                        crate::file_icons::draw(painter, pos2(left, place.top() + 4.0), 16.0, &row.path);
                        words(color).within(painter, at, &row.name, sign.x - at.x - 12.0);
                        let letter = words(color).size(12.0, 16.0).weight(600.0).lay(painter, letter, 20.0);
                        painter.galley(sign - letter.size() / 2.0, letter, color);
                    }
                }
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    match row.file {
                        Some(_) => chosen = Some(row.path.clone()),
                        None if !closed.remove(&row.path) => drop(closed.insert(row.path.clone())),
                        None => {}
                    }
                }
            }
        });
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_with_one_folder_are_one_row() {
        let paths = ["notes.txt", "src/cart.ts", "src/deep/er/a.ts", "src/deep/er/b.ts", "standin.txt"];
        let told = |closed: &[&str]| {
            let closed = closed.iter().map(|it| (*it).to_owned()).collect();
            let line = |row: Row| {
                format!("{}{}{}", " ".repeat(row.depth), row.name, if row.file.is_none() { "/" } else { "" })
            };
            rows(&paths, &closed).into_iter().map(line).collect::<Vec<_>>()
        };
        assert_eq!(told(&[]), ["notes.txt", "src/", " cart.ts", " deep/er/", "  a.ts", "  b.ts", "standin.txt"]);
        assert_eq!(told(&["src/"]), ["notes.txt", "src/", "standin.txt"]);
        assert_eq!(told(&["src/deep/er/"]).len(), 5);
    }
}
