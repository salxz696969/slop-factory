//! The tree of files at the left of the file that was opened from it, as in VS Code, and the line above that file.

use crate::app::{App, Topic};
use crate::bar::{icon_control, square};
use crate::file_icons;
use crate::keyboard::field_id;
use crate::peek::Keyed;
use crate::theme::{self, icons, sm, tint, xs};
use crate::viewers::View;
use eframe::egui::{self, Rect, Sense, Ui, pos2, vec2};
use serde_json::json;

const ROW: f32 = 22.0;
/// How much further in the files of a folder begin.
const STEP: f32 = 12.0;
/// The width of the tree beside a file, and what it can be.
const USUAL: f32 = 256.0;
const LEAST: f32 = 160.0;
const MOST: f32 = 560.0;
/// A link to a folder above itself would open without an end.
const DEEPEST: usize = 24;
/// A file keeps at least this much room beside the tree.
const FILE: f32 = 256.0;

/// One line of the tree.
struct Row {
    path: String,
    folder: bool,
    depth: usize,
    name: String,
    ignored: bool,
}

/// In a narrow panel the file needs all of it, or the tree as long as no file is open.
pub fn has_tree_room(area: Rect) -> bool {
    area.width() >= FILE + LEAST
}

impl App {
    /// Shows a file from the tree in the tab for files that are only looked at.
    pub fn glance_at(&mut self, path: String) {
        let view = View::File(path.clone());
        if crate::links::audio(&path) || self.viewers.tabs.contains(&view) {
            return self.open_view(view);
        }
        let folder = self.view_folder();
        let changed = |path: &String| {
            let place = crate::edit::place_of(&folder, path);
            self.edits.get(&place).is_some_and(crate::edit::Edit::is_changed)
        };
        let before = self.viewers.glance.take().filter(|before| !changed(before)).map(View::File);
        let place = before.and_then(|before| self.viewers.tabs.iter().position(|tab| *tab == before));
        if let Some(place) = place {
            // Its place goes to the next one, and it is not one that the person closed.
            let count = self.viewers.closed.len();
            self.close_view(place);
            self.viewers.closed.truncate(count);
        }
        self.open_view(view);
        if let Some(place) = place {
            let last = self.viewers.tabs.len() - 1;
            let place = place.min(last);
            self.viewers.tabs[place..].rotate_right(1);
            self.viewers.active = place;
        }
        self.viewers.glance = Some(path);
    }

    /// Opens the folders in the tree that a file is in.
    pub fn reveal_in_tree(&mut self, path: &str) {
        for (end, _) in path.match_indices('/') {
            if self.viewers.open_folders.insert(path[..end].to_owned()) {
                self.list_folder(&path[..end]);
            }
        }
    }

    /// Opens what is in a folder, except what Git leaves out, which can be a hundred thousand files.
    pub fn open_folders_in(&mut self, folder: &str) {
        let Some(Some(entries)) = self.viewers.folders.get(folder) else { return };
        let inside = entries.iter().filter(|entry| entry.folder && !entry.ignored);
        let inside: Vec<String> = inside.map(|entry| entry.path.clone()).collect();
        for path in inside.into_iter().filter(|path| path.matches('/').count() < DEEPEST) {
            self.viewers.open_folders.insert(path.clone());
            match self.viewers.folders.get(&path) {
                Some(Some(_)) => self.open_folders_in(&path),
                Some(None) => {}
                None => self.list_folder(&path),
            }
        }
    }

    pub(crate) fn all_folders_open(&self) -> bool {
        let known = self.viewers.folders.values().flatten().flatten().filter(|entry| entry.folder && !entry.ignored);
        known.clone().next().is_some() && known.into_iter().all(|it| self.viewers.open_folders.contains(&it.path))
    }

    /// Draws the tree at the left of a file unless it is hidden. Without a file it is always there. Gives the room for
    /// the file.
    pub fn tree_beside(&mut self, ui: &mut Ui, area: Rect, path: Option<&str>) -> Rect {
        if (self.stored.tree_hidden && path.is_some()) || !has_tree_room(area) {
            return area;
        }
        let most = (area.width() - FILE).clamp(LEAST, MOST);
        let width = self.stored.tree_width.unwrap_or(USUAL).clamp(LEAST, most);
        let (tree, file) = area.split_left_right_at_x(area.left() + width);
        self.file_tree(ui, tree, path);
        let line = egui::Rangef::new(tree.top() - crate::viewers::BELOW_BAR, tree.bottom());
        ui.painter().vline(tree.right(), line, egui::Stroke::new(1.0, theme::border()));
        let edge = Rect::from_center_size(pos2(tree.right(), tree.center().y), vec2(6.0, tree.height()));
        let edge = ui.interact(edge, ui.scope_id().with("tree edge"), Sense::drag());
        if edge.dragged() {
            self.stored.tree_width = Some((width + edge.drag_delta().x).clamp(LEAST, most));
        }
        edge.on_hover_and_drag_cursor(egui::CursorIcon::ResizeHorizontal);
        file
    }

    /// Where the file is, and what can be done with it. Gives where the buttons begin.
    pub fn file_head(&mut self, ui: &mut Ui, area: Rect, path: &str, has_text: bool, is_source: bool) -> f32 {
        let mut right = area.right() - 8.0;
        let external = crate::links::absolute(path);
        let button = |app: &App, ui: &Ui, name: &str, icon, on: bool, command: &'static str, right: &mut f32| {
            *right -= 28.0;
            let place = square(*right, area.top() + 2.0, 24.0);
            if on {
                theme::fill(ui.painter(), place, 6.0, theme::control_rest());
            }
            icon_control(ui, place, name, icon, 14.0, if on { theme::text() } else { theme::muted() })
                .keys(app, name, command)
                .clicked()
        };
        let shown = !self.stored.tree_hidden;
        let name = if shown { "Hide file explorer" } else { "Show file explorer" };
        if !external
            && has_tree_room(area)
            && button(self, ui, name, icons::FOLDER_TREE, shown, "file.toggleTree", &mut right)
        {
            self.stored.tree_hidden = shown;
        }
        if !external
            && !has_tree_room(area)
            && button(self, ui, "Show the files", icons::FOLDER_TREE, false, "layout.files", &mut right)
        {
            self.open_view(View::Files);
        }
        if has_text && button(self, ui, "Copy contents", icons::COPY, false, "file.copyContents", &mut right) {
            // What was typed and not saved belongs to it.
            let place = crate::edit::place_of(&self.view_folder(), path);
            let text = self.edits.get(&place).map(crate::edit::Edit::contents);
            let text = text.or_else(|| self.viewers.text_of(path).map(str::to_owned));
            ui.copy_text(text.unwrap_or_default());
            self.say("Copied");
        }
        if has_text && is_source {
            let wraps = !self.stored.long_file_lines;
            let name = if wraps { "Disable word wrap" } else { "Enable word wrap" };
            if button(self, ui, name, icons::TEXT_WRAP, wraps, "file.toggleWrap", &mut right) {
                self.stored.long_file_lines = wraps;
            }
        }
        let project = self.project_id().map(|id| self.project_name(&id)).unwrap_or_default();
        let clip = ui.clip_rect();
        ui.shrink_clip_rect(area.with_max_x(
            right - if crate::viewers::is_markdown(path) || self.has_unsaved_file() { 156.0 } else { 32.0 },
        ));
        let painter = ui.painter().clone();
        let id = ui.scope_id().with(("file breadcrumb", path));
        if external {
            let name = path.rsplit('/').next().unwrap_or(path);
            let at = area.min + vec2(16.0, 6.0);
            xs(theme::text()).weight(500.0).selectable(ui, at, name, right - area.left() - 48.0, id);
            ui.set_clip_rect(clip);
            return right;
        }
        let parts: Vec<&str> = std::iter::once(project.as_str()).chain(path.split('/')).collect();
        let mut left = area.left() + 16.0;
        for (place, part) in parts.iter().enumerate() {
            let last = place + 1 == parts.len();
            let look = if last { xs(theme::text()).weight(500.0) } else { xs(theme::muted()) };
            let words = look.lay(&painter, part, 160.0);
            let width = words.size().x;
            theme::selectable(ui, pos2(left, area.top() + 6.0), words, look.color, id.with(place));
            left += width + 4.0;
            if !last {
                icons::CHEVRON_RIGHT.at(&painter, pos2(left, area.top() + 7.0), 14.0, tint(theme::muted(), 0.6));
                left += 18.0;
            }
        }
        ui.set_clip_rect(clip);
        right
    }

    /// The name of the folder that is open, a field to search in, and its files. `shown` is the one beside the tree.
    pub fn file_tree(&mut self, ui: &mut Ui, area: Rect, shown: Option<&str>) {
        if !self.viewers.folders.contains_key("") {
            self.list_folder("");
        }
        let painter = ui.painter().clone();
        let mut end = area.right() - 8.0;
        if self.viewers.folders.get("").is_some_and(|all| all.iter().flatten().any(|entry| entry.folder)) {
            let open = self.viewers.expand_all || self.all_folders_open();
            let (icon, name) = match open {
                true => (icons::CHEVRONS_DOWN_UP, "Collapse all folders"),
                false => (icons::CHEVRONS_UP_DOWN, "Expand all folders"),
            };
            let place = square(end - 24.0, area.top() + 2.0, 24.0);
            if icon_control(ui, place, name, icon, 14.0, theme::muted())
                .keys(self, name, "diff.toggleFoldAll")
                .clicked()
            {
                self.viewers.expand_all = !open;
                match open {
                    true => self.viewers.open_folders.clear(),
                    false => self.open_folders_in(""),
                }
            }
            end -= 26.0;
        }
        let refresh = square(end - 24.0, area.top() + 2.0, 24.0);
        let name = "Read the files again";
        if icon_control(ui, refresh, name, icons::REFRESH_CW, 14.0, theme::muted())
            .keys(self, name, "file.refresh")
            .clicked()
        {
            self.refresh_views();
        }
        let folder = self.view_folder();
        let title = folder.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default().to_uppercase();
        let look = xs(theme::text()).size(11.0, 16.0).weight(700.0);
        look.within(&painter, area.min + vec2(16.0, 6.0), &title, refresh.left() - area.left() - 24.0);
        let field = Rect::from_min_max(area.min + vec2(8.0, 32.0), pos2(area.right() - 8.0, area.top() + 60.0));
        let edit = egui::TextEdit::singleline(&mut self.viewers.search)
            .id(field_id(ui, "files"))
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .font(sm(theme::text()).size(13.0, 20.0).format().font_id);
        theme::fill(&painter, field, 8.0, theme::typing());
        let edit = ui.put(field.shrink2(vec2(9.0, 5.0)), edit);
        if std::mem::take(&mut self.viewers.find_file) {
            edit.request_focus();
            let end = egui::text::CCursor::new(self.viewers.search.chars().count());
            let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), end);
            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), edit.id) {
                state.cursor.set_char_range(Some(all));
                state.store(ui.ctx(), edit.id);
            }
        }
        let first = edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let first = self.viewers.found.first().filter(|_| first && self.viewers.search.trim() == self.viewers.searched);
        if let Some(path) = first.map(|entry| entry.path.clone()) {
            return self.glance_at(path);
        }
        if edit.has_focus() {
            theme::outline(&painter, field, 8.0, theme::focus_line());
        }
        if self.viewers.search.is_empty() {
            sm(theme::muted()).size(13.0, 20.0).at(&painter, field.min + vec2(9.0, 4.0), "Search files");
        }
        let query = self.viewers.search.trim().to_owned();
        if query != self.viewers.searched {
            self.viewers.searched.clone_from(&query);
            if !query.is_empty() {
                let payload = json!({ "cwd": self.view_folder(), "query": query, "limit": 100 });
                self.ask("projects.searchEntries", payload, Topic::Found(query.clone()));
            }
        }
        let mut rows: Vec<Row> = Vec::new();
        if query.is_empty() {
            self.rows_of("", 0, &mut rows);
        } else {
            rows.extend(self.viewers.found.iter().map(|entry| {
                let (path, name) = (entry.path.clone(), entry.path.clone());
                Row { path, folder: false, depth: 0, name, ignored: false }
            }));
        }
        let list = area.with_min_y(area.top() + 66.0);
        if query.is_empty() && matches!(self.viewers.folders.get(""), Some(None)) {
            return crate::light::loading(ui, list.with_max_y(list.top() + 120.0), "Loading files…");
        }
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(list));
        let (mut pressed, mut keeps) = (None, false);
        let scroll = egui::ScrollArea::vertical().id_salt("files").auto_shrink(false);
        scroll.show_rows(&mut inside, ROW, rows.len(), |ui, range| {
            for Row { path, folder, depth, name, ignored } in &rows[range] {
                let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                let is_shown = shown == Some(path.as_str());
                if response.hovered() || is_shown {
                    let place = Rect::from_min_max(row.min + vec2(8.0, 0.0), row.max - vec2(8.0, 0.0));
                    theme::fill(
                        ui.painter(),
                        place,
                        6.0,
                        if is_shown { theme::control_rest() } else { theme::hover() },
                    );
                }
                let left = row.left() + 25.0 + *depth as f32 * STEP;
                // A thin line below each open folder says how far its files go.
                for step in 0..*depth {
                    let x = row.left() + 18.0 + step as f32 * STEP;
                    ui.painter().vline(x, row.y_range(), egui::Stroke::new(1.0, theme::border()));
                }
                if *folder {
                    let open = self.viewers.open_folders.contains(path);
                    let icon = if open { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT };
                    icon.at(ui.painter(), pos2(left - 13.0, row.top() + 5.0), 12.0, theme::muted());
                    file_icons::draw_folder(ui.painter(), pos2(left - 1.0, row.top() + 3.0), 16.0, path, open);
                } else {
                    file_icons::draw(ui.painter(), pos2(left - 1.0, row.top() + 3.0), 16.0, path);
                }
                // What Git leaves out is dimmer.
                sm(if *ignored { tint(theme::text(), 0.5) } else { theme::text() }).size(13.0, 20.0).within(
                    ui.painter(),
                    pos2(left + 20.0, row.top() + 1.0),
                    name,
                    (row.right() - left - 32.0).max(20.0),
                );
                keeps |= is_shown && response.double_clicked();
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    pressed = Some((path.clone(), *folder));
                }
            }
        });
        match pressed {
            Some((path, true)) => {
                if !self.viewers.open_folders.remove(&path) {
                    self.viewers.open_folders.insert(path.clone());
                    self.list_folder(&path);
                }
            }
            _ if keeps => self.viewers.glance = None,
            Some((path, false)) => self.glance_at(path),
            None => {}
        }
    }

    fn rows_of(&self, folder: &str, depth: usize, rows: &mut Vec<Row>) {
        let Some(Some(entries)) = self.viewers.folders.get(folder) else { return };
        for entry in entries {
            let name = entry.path.rsplit('/').next().unwrap_or(&entry.path).to_owned();
            let (path, folder, ignored) = (entry.path.clone(), entry.folder, entry.ignored);
            rows.push(Row { path, folder, depth, name, ignored });
            if entry.folder && self.viewers.open_folders.contains(&entry.path) {
                self.rows_of(&entry.path, depth + 1, rows);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake::window;

    fn file(path: &str) -> View {
        View::File(path.into())
    }

    #[test]
    fn a_file_from_the_tree_takes_the_tab_of_the_one_before() {
        let (mut app, _wire) = window();
        app.open_view(View::Files);
        app.open_view(View::Changes);
        app.glance_at("a.txt".into());
        assert_eq!(app.viewers.tabs, [View::Changes, file("a.txt")], "the tree stands beside the file");
        app.open_view(View::Changes);
        app.glance_at("b.txt".into());
        assert_eq!((app.viewers.tabs.as_slice(), app.viewers.active), ([View::Changes, file("b.txt")].as_slice(), 1));
        assert!(app.viewers.closed.is_empty());
        // One that was opened in another way, or changed, keeps its tab.
        app.open_view(file("c.txt"));
        app.glance_at("d.txt".into());
        assert_eq!(app.viewers.tabs[1..], [file("d.txt"), file("c.txt")]);
        let place = crate::edit::place_of("/p", "d.txt");
        app.edits.insert(place, crate::edit::Edit::changed("old", "new"));
        app.glance_at("e.txt".into());
        assert_eq!(app.viewers.tabs.len(), 4);
        assert_eq!(app.viewers.glance.as_deref(), Some("e.txt"));
        // The folders of a file are open in the tree.
        app.open_view(file("src/deep/f.txt"));
        assert_eq!(app.viewers.open_folders.iter().collect::<Vec<_>>(), ["src", "src/deep"]);
    }
}
