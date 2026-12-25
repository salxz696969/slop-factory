//! The command list, and the box for writing down an idea.

use crate::app::App;
use crate::composer::{take_enter, take_shortcut};
use crate::keyboard::field_id;
use crate::log::Answer;
use crate::pages::Sheet;
use crate::search::Hit;
use crate::theme::{self, Icon, MUTED, TEXT, icons, rgb, sm, tint, xs};
use crate::viewers::View;
use eframe::egui::{self, Color32, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use serde_json::json;

#[derive(Clone, Debug, PartialEq)]
enum Run {
    NewThread,
    NewLaptopThread,
    Find,
    CopyFolder,
    CopyThread,
    Pin,
    Settle,
    Regenerate,
    Rename,
    Show(View),
    Terminal,
    Sidebar,
    Sheet(Sheet),
    Idea,
    Stop,
    Project(String),
    Thread(String),
    /// A thread where these words were said in this message.
    Hit(Hit),
    AddProject,
}

struct Command {
    icon: Icon,
    text: String,
    detail: String,
    keys: String,
    run: Run,
}

#[derive(Default)]
pub struct Palette {
    pub open: bool,
    pub text: String,
    place: usize,
    fresh: bool,
    pub messages: crate::search::Messages,
}

#[derive(Default)]
pub struct IdeaBox {
    pub open: bool,
    /// Kept when the box closes, so that nothing written is lost.
    pub text: String,
    fresh: bool,
    problem: bool,
    /// What is on its way to the server: whether it is from the page of the ideas, and its text.
    pub saving: Option<(bool, String)>,
}

/// How well the words fit, or nothing when one of them is missing. Lower is better.
fn rank(text: &str, words: &str) -> Option<usize> {
    let text = text.to_lowercase();
    let mut sum = 0;
    for word in words.split_whitespace() {
        let place = text.find(word)?;
        let starts = place == 0 || !text[..place].ends_with(char::is_alphanumeric);
        sum += if starts { place } else { place + 100 };
    }
    Some(sum)
}

impl App {
    pub fn open_palette(&mut self) {
        self.palette = Palette { open: true, fresh: true, ..Palette::default() };
    }

    fn commands(&self) -> Vec<Command> {
        let mut all = Vec::new();
        // `keys` names a command whose keys the person can change, or keys that never change.
        let mut add = |icon, text: &str, detail: String, keys: &str, run| {
            let keys = if keys.contains('.') { self.shortcuts.label(keys) } else { keys.to_owned() };
            all.push(Command { icon, text: text.to_owned(), detail, keys: keys.replace('+', " "), run });
        };
        let none = String::new;
        let project = self.project_id().map(|id| self.project_name(&id)).unwrap_or_default();
        add(icons::SQUARE_PEN, &format!("New thread in {project}"), none(), "chat.new", Run::NewThread);
        add(
            icons::MESSAGE_SQUARE_DASHED,
            "New thread without a project",
            none(),
            "chat.newWithoutProject",
            Run::NewLaptopThread,
        );
        if let Some(thread) = self.open_thread() {
            add(icons::TEXT_SEARCH, "Find in current thread", none(), "chat.find", Run::Find);
            add(icons::LINK, "Copy folder path", self.view_folder(), "", Run::CopyFolder);
            add(icons::LINK, "Copy thread", thread.title.clone(), "thread.copyReference", Run::CopyThread);
            let pin = if thread.pinned_at.is_some() { "Unpin thread" } else { "Pin thread" };
            add(icons::PIN, pin, none(), "thread.pin", Run::Pin);
            let settle = if thread.settled_at.is_some() { "Move out of Archive" } else { "Move to Archive" };
            add(icons::ARCHIVE, settle, none(), "thread.settle", Run::Settle);
            add(icons::REFRESH_CW, "Regenerate title", none(), "", Run::Regenerate);
            add(icons::PENCIL, "Rename…", none(), "", Run::Rename);
            if self.ui_busy() {
                add(icons::CIRCLE_STOP, "Stop the reply", none(), "thread.stop", Run::Stop);
            }
        }
        add(icons::FILES, "Files", none(), "Alt 3", Run::Show(View::Files));
        add(icons::FILE_DIFF, "Changes", none(), "Alt 4", Run::Show(View::Changes));
        add(icons::TERMINAL, "Terminal", none(), "terminal.toggle", Run::Terminal);
        add(icons::PANEL_LEFT_CLOSE, "Show or hide the thread list", none(), "sidebar.toggle", Run::Sidebar);
        add(icons::LIGHTBULB, "Write down an idea", none(), "Alt N", Run::Idea);
        add(icons::FOLDER_PLUS, "Add a project…", none(), "", Run::AddProject);
        add(icons::SETTINGS, "Settings", none(), "", Run::Sheet(Sheet::Settings));
        add(icons::ACTIVITY, "Activity", none(), "", Run::Sheet(Sheet::Activity));
        all
    }

    fn found(&self) -> Vec<(&'static str, Vec<Command>)> {
        let words = self.palette.text.trim().to_lowercase();
        let mut commands: Vec<(usize, Command)> =
            self.commands().into_iter().filter_map(|it| Some((rank(&it.text, &words)?, it))).collect();
        commands.sort_by_key(|(rank, _)| *rank);
        let commands = commands.into_iter().map(|(_, it)| it).collect();
        if words.is_empty() {
            return vec![("Actions", commands)];
        }
        let projects = self.shell.projects.iter().filter(|it| it.archived_at.is_none() && !self.is_laptop(&it.id));
        let mut projects: Vec<_> = projects.filter_map(|it| Some((rank(&it.title, &words)?, it))).collect();
        projects.sort_by_key(|(rank, _)| *rank);
        let projects = projects.into_iter().take(8).map(|(_, it)| Command {
            icon: icons::FOLDER,
            text: it.title.clone(),
            detail: it.workspace_root.clone(),
            keys: String::new(),
            run: Run::Project(it.id.clone()),
        });
        let threads = self.shell.threads.values().filter(|it| it.deleted_at.is_none() && it.archived_at.is_none());
        let mut threads: Vec<_> =
            threads.filter_map(|it| Some((rank(&it.title, &words)?, -it.active_at(), it))).collect();
        threads.sort_by_key(|(rank, time, _)| (*rank, *time));
        let threads = threads.into_iter().take(20).map(|(_, _, it)| Command {
            icon: icons::MESSAGE_CIRCLE,
            text: it.title.clone(),
            detail: self.project_name(&it.project_id),
            keys: String::new(),
            run: Run::Thread(it.id.clone()),
        });
        let in_title = |id: &str| {
            let title = self.shell.threads.get(id).map(|thread| thread.title.as_str());
            title.is_some_and(|title| crate::search::in_title(title, &words))
        };
        let hits = self.palette.messages.hits.iter().filter(|hit| !in_title(&hit.thread));
        let hits = hits.filter_map(|hit| {
            let thread = self.shell.threads.get(&hit.thread).filter(|it| it.is_listed())?;
            Some(Command {
                icon: icons::MESSAGE_SQUARE,
                text: thread.title.clone(),
                detail: self.project_name(&thread.project_id),
                keys: String::new(),
                run: Run::Hit(hit.clone()),
            })
        });
        let (projects, threads, hits) = (projects.collect(), threads.collect(), hits.take(10).collect());
        vec![("Actions", commands), ("Projects", projects), ("Threads", threads), ("In messages", hits)]
    }

    pub fn palette_window(&mut self, ui: &mut Ui) {
        if !self.palette.open {
            return;
        }
        let words = self.palette.text.clone();
        self.look_for(&words, None);
        let groups = self.found();
        let count: usize = groups.iter().map(|(_, commands)| commands.len()).sum();
        let down = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowDown));
        let up = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowUp));
        let enter = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        let escape = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        if down {
            self.palette.place += 1;
        }
        if up {
            self.palette.place = (self.palette.place + count.max(1) - 1) % count.max(1);
        }
        self.palette.place %= count.max(1);
        let mut run = None;
        let high = egui::Modal::default_area(egui::Id::unique("palette"))
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, -15.0));
        let modal = egui::Modal::new(egui::Id::unique("palette")).frame(sheet_frame(12)).area(high);
        let shown = modal.backdrop_color(tint(rgb(0x09090d), 0.64)).show(ui.ctx(), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(574.0, 418.0), Sense::hover());
            let painter = ui.painter().clone();
            icons::SEARCH.at(&painter, rect.min + vec2(19.0, 16.0), 16.0, MUTED);
            let field = Rect::from_min_size(rect.min + vec2(42.0, 14.0), vec2(510.0, 20.0));
            let edit = egui::TextEdit::singleline(&mut self.palette.text).frame(egui::Frame::NONE);
            let edit = edit.id(field_id(ui, "commands"));
            let edit = ui.put(field, edit.margin(egui::Margin::ZERO).font(sm(TEXT).format().font_id));
            if self.palette.text.is_empty() {
                sm(MUTED).at(&painter, field.min, "Search commands, projects, and threads...");
            }
            if edit.changed() {
                self.palette.place = 0;
            }
            if std::mem::take(&mut self.palette.fresh) || !edit.has_focus() {
                edit.request_focus();
            }
            let foot = rect.bottom() - 40.0;
            theme::rule(&painter, rect.left(), rect.right(), foot, theme::BORDER);
            let mut x = rect.left() + 17.0;
            for (key, words) in [("↑↓", "Navigate"), ("Enter", "Select"), ("Esc", "Close")] {
                x = key_cap(ui, pos2(x, foot + 10.0), key) + 6.0;
                x += sm(MUTED).weight(500.0).at(&painter, pos2(x, foot + 10.0), words) + 14.0;
            }
            let list = Rect::from_min_max(rect.min + vec2(9.0, 50.0), pos2(rect.right() - 7.0, foot));
            let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(list));
            egui::ScrollArea::vertical().id_salt("commands").auto_shrink(false).show(&mut inside, |ui| {
                let mut number = 0;
                for (name, commands) in &groups {
                    if commands.is_empty() {
                        continue;
                    }
                    let (head, _) = ui.allocate_exact_size(vec2(558.0, 28.0), Sense::hover());
                    xs(MUTED).weight(500.0).at(ui.painter(), head.min + vec2(8.0, 6.0), name);
                    for command in commands {
                        let height = if matches!(command.run, Run::Hit(_)) { 48.0 } else { 32.0 };
                        let (row, response) = ui.allocate_exact_size(vec2(556.0, height), Sense::click());
                        let chosen = number == self.palette.place;
                        if chosen {
                            theme::fill(ui.painter(), row, 8.0, tint(TEXT, 0.08));
                            if down || up {
                                ui.scroll_to_rect(row, None);
                            }
                        }
                        if response.hovered() && ui.input(|input| input.pointer.is_moving()) {
                            self.palette.place = number;
                        }
                        command_line(ui, row.with_max_y(row.top() + 32.0), command);
                        if let Run::Hit(hit) = &command.run {
                            self.hit_line(ui, row, hit);
                        }
                        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() || (chosen && enter) {
                            run = Some(command.run.clone());
                        }
                        number += 1;
                    }
                }
                if number == 0 {
                    let (row, _) = ui.allocate_exact_size(vec2(556.0, 60.0), Sense::hover());
                    sm(MUTED).at(ui.painter(), row.min + vec2(8.0, 20.0), "Nothing found.");
                }
            });
        });
        if escape || shown.backdrop_response.clicked() || run.is_some() {
            self.palette.open = false;
            self.composer.focus = true;
        }
        if let Some(run) = run {
            self.run(run);
        }
    }

    fn run(&mut self, run: Run) {
        let id = self.open.clone();
        match run {
            Run::NewThread => self.show_draft(),
            Run::NewLaptopThread => {
                self.stored.active = None;
                self.show_draft();
            }
            Run::Find => self.open_find(),
            Run::CopyFolder => self.ctx.copy_text(self.view_folder()),
            Run::CopyThread => self.ctx.copy_text(self.thread_link(&id.unwrap_or_default())),
            Run::Pin => self.toggle_pin(),
            Run::Settle => self.settle_open(),
            Run::Regenerate => {
                let command = json!({ "type": "thread.metadata.update", "threadId": id, "regenerateTitle": true });
                self.command("The title was not made again", command);
            }
            Run::Rename => self.rename_open(),
            Run::Show(view) => self.open_view(view),
            Run::Terminal => self.toggle_terminals(),
            Run::Sidebar => self.stored.sidebar_hidden = !self.stored.sidebar_hidden,
            Run::Sheet(sheet) => self.open_sheet(sheet),
            Run::Idea => self.open_idea_box(),
            Run::Stop => self.stop(),
            Run::Project(id) => self.show_project(Some(id)),
            Run::AddProject => self.open_add_project(),
            Run::Thread(id) => self.go_to_thread(&id),
            Run::Hit(hit) => {
                let query = self.palette.messages.query.clone();
                self.go_to_hit(&hit, &query);
            }
        }
    }

    pub fn open_idea_box(&mut self) {
        (self.idea.open, self.idea.fresh, self.idea.problem) = (true, true, false);
    }

    /// Where the person is, in words, for a note about it.
    fn idea_place(&self) -> String {
        match &self.sheet {
            Some(sheet) => sheet.name().to_lowercase(),
            None => self.project_id().map(|id| self.project_name(&id)).unwrap_or_default(),
        }
    }

    pub fn idea_window(&mut self, ui: &mut Ui) {
        if !self.idea.open {
            return;
        }
        let escape = ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape));
        let enter = ui.input_mut(take_enter).is_some();
        let mut close = escape;
        let modal = egui::Modal::new(egui::Id::unique("idea")).frame(sheet_frame(16));
        let shown = modal.backdrop_color(tint(rgb(0x09090d), 0.64)).show(ui.ctx(), |ui| {
            let height = if self.idea.problem { 240.0 } else { 213.5 };
            let (rect, _) = ui.allocate_exact_size(vec2(512.0, height), Sense::hover());
            let painter = ui.painter().clone();
            let corner = rect.min + vec2(25.0, 25.0);
            sm(TEXT).size(20.0, 27.5).weight(600.0).at(&painter, corner, "Write down an idea");
            let about = "Enter saves it. Shift+Enter makes a new line. Escape closes and keeps the text.";
            let about = sm(MUTED).wrap(&painter, about, 462.0);
            painter.galley(corner + vec2(0.0, 35.5), about, MUTED);
            let field = Rect::from_min_size(corner + vec2(0.0, 91.5), vec2(462.0, 72.0));
            idea_field(ui, field, &mut self.idea.text, std::mem::take(&mut self.idea.fresh));
            if self.idea.problem {
                let words = "It could not be saved. Your text is still here, so try again.";
                xs(theme::ERROR_TEXT).at(&painter, field.left_bottom() + vec2(0.0, 10.0), words);
            }
            let cross = Rect::from_min_size(pos2(rect.right() - 41.0, rect.top() + 9.0), vec2(32.0, 32.0));
            if crate::bar::icon_button(ui, cross, "Close", icons::X, 16.0, MUTED).clicked() {
                close = true;
            }
        });
        if enter && !self.idea.text.trim().is_empty() && self.idea.saving.is_none() {
            self.save_idea(false);
        }
        if close || shown.backdrop_response.clicked() {
            self.idea.open = false;
            self.composer.focus = true;
        }
    }

    /// The words stay in their field until the server has them.
    pub fn save_idea(&mut self, from_page: bool) {
        let (text, place) = match from_page {
            true => (self.pages.new_idea.trim().to_owned(), "activity".to_owned()),
            false => (self.idea.text.trim().to_owned(), self.idea_place()),
        };
        let body = json!({ "op": "idea.add", "text": text, "where": place });
        let sent = self.post_activity(body, |outcome| Some(Answer::Saved(outcome))).is_some();
        self.idea.saving = Some((from_page, text));
        if !sent {
            self.idea_saved(false);
        }
    }

    pub fn idea_saved(&mut self, worked: bool) {
        let Some((from_page, text)) = self.idea.saving.take() else { return };
        if !from_page {
            self.idea.problem = !worked;
        }
        if !worked {
            if from_page || !self.idea.open {
                self.say("The idea could not be saved. Your text is still there, so try again.");
            }
            return;
        }
        // The other field, and words that were typed after Enter, are another idea.
        let field = if from_page { &mut self.pages.new_idea } else { &mut self.idea.text };
        if field.trim() == text {
            field.clear();
            if !from_page && std::mem::take(&mut self.idea.open) {
                self.leave_field();
                self.composer.focus = true;
            }
        }
        self.say("Idea saved");
    }
}

pub fn sheet_frame(radius: u8) -> egui::Frame {
    egui::Frame::NONE.fill(rgb(0x0a0a0c)).stroke(egui::Stroke::new(1.0, tint(TEXT, 0.08))).corner_radius(radius)
}

/// The field for an idea, which is the same in the box and on the page.
pub fn idea_field(ui: &mut Ui, field: Rect, text: &mut String, focus: bool) {
    theme::fill(ui.painter(), field, 8.0, tint(rgb(0x2c2c3b), 0.32));
    let edit = egui::TextEdit::multiline(text)
        .id(field_id(ui, "idea"))
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .desired_rows(2)
        .font(sm(TEXT).format().font_id);
    let edit = ui.put(field.shrink2(vec2(12.0, 8.0)), edit);
    if text.is_empty() {
        sm(MUTED).at(ui.painter(), field.min + vec2(12.0, 7.0), "What should the app do better?");
    }
    theme::outline(ui.painter(), field, 8.0, if edit.has_focus() { theme::FOCUS } else { theme::INPUT });
    if focus {
        edit.request_focus();
    }
}

/// A key as a small cap. Gives where it ends.
pub fn key_cap(ui: &Ui, at: egui::Pos2, key: &str) -> f32 {
    let words = xs(MUTED).weight(500.0).lay(ui.painter(), key, 80.0);
    let cap = Rect::from_min_size(at, vec2((words.size().x + 8.0).max(20.0), 20.0));
    theme::fill(ui.painter(), cap, 4.0, tint(TEXT, 0.07));
    ui.painter().galley(cap.center() - words.size() / 2.0, words, MUTED);
    cap.right()
}

fn command_line(ui: &Ui, row: Rect, command: &Command) {
    let painter = ui.painter();
    command.icon.at(painter, row.min + vec2(8.0, 8.0), 16.0, MUTED);
    let end = sm(TEXT).within(painter, row.min + vec2(32.0, 6.0), &command.text, 340.0);
    if !command.detail.is_empty() {
        let at = row.min + vec2(38.0 + end, 8.0);
        xs(tint(MUTED, 0.7)).within(
            painter,
            at,
            &command.detail,
            (if command.keys.is_empty() { 508.0 } else { 400.0 } - end).max(40.0),
        );
    }
    let mut right = row.right() - 8.0;
    for key in command.keys.split_whitespace().rev() {
        let width = (xs(MUTED).weight(500.0).lay(painter, key, 80.0).size().x + 8.0).max(20.0);
        key_cap(ui, pos2(right - width, row.top() + 6.0), key);
        right -= width + 4.0;
    }
}

/// The dark behind a sheet.
pub const SCRIM: Color32 = Color32::from_rgba_premultiplied(6, 6, 8, 163);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_idea_leaves_only_its_own_field() {
        let (mut app, _wire) = crate::app::fake::window();
        app.stored.sessions.insert(String::new(), "t3_session=x".into());
        app.pages.new_idea = "first ".into();
        app.save_idea(true);
        app.open_idea_box();
        app.idea.text = "second".into();
        app.idea_saved(true);
        assert_eq!((app.pages.new_idea.as_str(), app.idea.text.as_str(), app.idea.open), ("", "second", true));
        // Words that were added after Enter stay, and a closed box is not opened by a failure.
        app.save_idea(false);
        app.idea.text.push_str(" and more");
        app.idea_saved(true);
        assert_eq!((app.idea.text.as_str(), app.idea.open), ("second and more", true));
        app.save_idea(false);
        app.idea.open = false;
        app.idea_saved(false);
        assert_eq!(app.idea.text, "second and more");
        app.save_idea(false);
        app.idea_saved(true);
        assert_eq!(app.idea.text, "");
    }

    #[test]
    fn every_word_must_fit_and_starts_count_more() {
        assert!(rank("Move to Archive", "arch mov").is_some());
        assert!(rank("Move to Archive", "delete").is_none());
        assert!(rank("Terminal", "term") < rank("New determination", "term"));
    }
}
