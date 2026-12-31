//! Adding a project: a new one from a name, a folder of the computer, or a copy of a repository.

use crate::app::{App, Topic, new_id};
use crate::composer::button;
use crate::keyboard::field_id;
use crate::palette::{foot, sheet_frame};
use crate::reader::Hint;
use crate::room;
use crate::theme::{self, Icon, icons, sm, tint, xs};
use eframe::egui::{self, Color32, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};

#[derive(Clone, Debug, Default, PartialEq)]
enum Step {
    /// Where the project comes from.
    #[default]
    Sources,
    Folder,
    Address,
    /// Where the copy of the repository at this address goes.
    Place(String),
    Name,
}

#[derive(Default)]
pub struct NewProject {
    step: Step,
    /// The steps before this one, with what was typed there.
    before: Vec<(Step, String)>,
    pub text: String,
    asked: String,
    /// The folders inside the typed one: name and whole path.
    folders: Vec<(String, String)>,
    /// The entry that was chosen with the arrows.
    place: Option<usize>,
    fresh: bool,
    problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Do {
    Go(Step),
    /// Another folder in the field.
    Browse(String),
}

struct Row {
    icon: Icon,
    name: String,
    detail: String,
    run: Do,
}

/// The end of a folder's path in the style of this one.
fn slash(path: &str) -> char {
    if path.contains('\\') { '\\' } else { '/' }
}

fn cut_end(path: &str) -> &str {
    let short = path.trim_end_matches(['/', '\\']);
    // The top of a drive keeps its sign.
    if short.is_empty() || short.ends_with(':') { path } else { short }
}

/// The folder that is being looked into, with its last sign, and what is typed after it.
fn split(path: &str) -> (&str, &str) {
    path.split_at(path.rfind(['/', '\\']).map_or(0, |at| at + 1))
}

fn parent(folder: &str) -> Option<String> {
    let short = folder.trim_end_matches(['/', '\\']);
    let (above, name) = split(short);
    (!above.is_empty() && !name.is_empty() && name != "~").then(|| above.to_owned())
}

/// What a person pastes to mean a repository, as an address Git takes: also `owner/name`, and a page of it.
fn address_of(typed: &str) -> String {
    let typed = typed.trim();
    let is_name = |part: &str| {
        !part.is_empty() && part.chars().all(|sign| sign.is_ascii_alphanumeric() || matches!(sign, '.' | '_' | '-'))
    };
    if let Some((owner, name)) = typed.split_once('/')
        && is_name(owner)
        && !owner.starts_with('.')
        && is_name(name)
    {
        return format!("https://github.com/{owner}/{}.git", name.trim_end_matches(".git"));
    }
    let page = typed.strip_prefix("https://github.com/").map(|rest| rest.split(['?', '#']).next().unwrap_or_default());
    let parts: Vec<&str> = page.unwrap_or_default().split('/').filter(|part| !part.is_empty()).collect();
    match parts[..] {
        [owner, name, ..] if is_name(owner) && is_name(name) => {
            format!("https://github.com/{owner}/{}.git", name.trim_end_matches(".git"))
        }
        _ => typed.to_owned(),
    }
}

/// The folder Git would make for this address.
fn name_of(address: &str) -> &str {
    let address = address.split(['?', '#']).next().unwrap_or_default().trim_end_matches(['/', '\\']);
    let name = address.rsplit(['/', '\\', ':']).next().unwrap_or_default();
    name.strip_suffix(".git").unwrap_or(name)
}

/// The folder a new project with this name gets, as the server makes it.
fn folder_name(name: &str) -> String {
    let mut out = String::new();
    for letter in name.to_lowercase().chars() {
        if letter.is_ascii_alphanumeric() {
            out.push(letter);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(64);
    let out = out.trim_end_matches('-');
    if out.is_empty() { "project".into() } else { out.to_owned() }
}

/// Windows knows folders with either sign between their parts, and with capital letters or without.
fn same_folder(one: &str, other: &str) -> bool {
    let plain = |path: &str| {
        let path = cut_end(path);
        let drive = path.as_bytes().get(1) == Some(&b':') || path.starts_with("\\\\");
        if drive { path.replace('\\', "/").to_lowercase() } else { path.to_owned() }
    };
    plain(one) == plain(other)
}

fn project_payload(folder: &str, id: &str) -> Value {
    let (_, name) = split(folder);
    let title = if name.is_empty() { folder } else { name };
    json!({
        "type": "project.create", "commandId": new_id(), "projectId": id,
        "title": title, "workspaceRoot": folder, "createdAt": crate::clock::iso_now(),
    })
}

/// A dialog of Windows that stays in front of its window, which waits for the answer, as in VS Code.
#[cfg(windows)]
pub fn file_dialog(owner: Option<&crate::webview::Owner>) -> rfd::FileDialog {
    let dialog = rfd::FileDialog::new();
    match owner {
        Some(owner) => dialog.set_parent(owner),
        None => dialog,
    }
}

#[cfg(windows)]
fn ask_for_folder(ctx: &egui::Context, start: &str) -> std::sync::mpsc::Receiver<Option<std::path::PathBuf>> {
    let (send, receive) = std::sync::mpsc::channel();
    let (owner, answered) = (crate::webview::owner(), crate::windows::answered(ctx));
    let start = start.replace('/', "\\");
    std::thread::spawn(move || {
        let dialog = file_dialog(owner.as_ref()).set_title("Open folder").set_directory(start);
        let chosen = dialog.pick_folder();
        let _ = send.send(chosen);
        answered();
    });
    receive
}

/// Elsewhere the folders are listed in the window. The tests use that list too.
const HAS_FOLDER_DIALOG: bool = cfg!(any(windows, all(target_os = "macos", not(test))));

#[cfg(target_os = "macos")]
fn ask_for_folder(ctx: &egui::Context, start: &str) -> std::sync::mpsc::Receiver<Option<std::path::PathBuf>> {
    let (send, receive) = std::sync::mpsc::channel();
    let ctx = ctx.clone();
    let start = Some(std::path::Path::new(start)).filter(|start| start.is_dir());
    crate::webview::mac::choose("Open folder", start, true, move |chosen| {
        let _ = send.send(chosen.into_iter().next());
        ctx.request_repaint();
    });
    receive
}

#[cfg(not(any(windows, target_os = "macos")))]
fn ask_for_folder(_: &egui::Context, _: &str) -> std::sync::mpsc::Receiver<Option<std::path::PathBuf>> {
    std::sync::mpsc::channel().1
}

impl NewProject {
    fn go(&mut self, step: Step) {
        let text = match &step {
            Step::Folder => "~/".to_owned(),
            Step::Place(address) => format!("~/{}", name_of(address)),
            _ => String::new(),
        };
        let typed = std::mem::replace(&mut self.text, text);
        self.before.push((std::mem::replace(&mut self.step, step), typed));
        self.begin();
    }

    /// Gives whether there was a step to go back to.
    fn back(&mut self) -> bool {
        let Some((step, text)) = self.before.pop() else { return false };
        (self.step, self.text) = (step, text);
        self.begin();
        true
    }

    fn begin(&mut self) {
        (self.asked, self.place, self.fresh, self.problem) = (String::new(), None, true, None);
        self.folders.clear();
        if self.step == Step::Sources {
            self.place = Some(0);
        }
    }

    fn browses(&self) -> bool {
        matches!(self.step, Step::Folder | Step::Place(_))
    }

    fn rows(&self, named_root: &str) -> Vec<Row> {
        let row = |icon, name: &str, detail: &str, run| {
            let (name, detail) = (name.to_owned(), detail.to_owned());
            Row { icon, name, detail, run }
        };
        match &self.step {
            Step::Sources => {
                let mut rows = vec![
                    row(icons::FOLDER_PLUS, "Local folder", "Browse a folder on disk", Do::Go(Step::Folder)),
                    row(icons::LINK, "Git URL", "Clone from a remote URL", Do::Go(Step::Address)),
                ];
                if !named_root.is_empty() {
                    let about = "Start a new Git repository from a name";
                    rows.insert(0, row(icons::FOLDER_GIT_2, "New project", about, Do::Go(Step::Name)));
                }
                let words = self.text.to_lowercase();
                rows.retain(|row| {
                    let all = format!("{} {}", row.name, row.detail).to_lowercase();
                    words.split_whitespace().all(|word| all.contains(word))
                });
                rows
            }
            Step::Name => {
                let about = "Open a folder or clone a repository";
                vec![row(icons::FOLDER_PLUS, "Add existing project", about, Do::Go(Step::Sources))]
            }
            Step::Address => Vec::new(),
            Step::Folder | Step::Place(_) => {
                let (folder, _) = split(&self.text);
                let sign = slash(folder);
                // The name of the copy goes along into each folder.
                let end = match &self.step {
                    Step::Place(address) => name_of(address).to_owned(),
                    _ => String::new(),
                };
                let mut rows = Vec::new();
                if let Some(above) = parent(folder) {
                    rows.push(row(icons::CORNER_LEFT_UP, "..", "", Do::Browse(format!("{above}{end}"))));
                }
                rows.extend(
                    self.folders.iter().map(|(name, _)| {
                        row(icons::FOLDER, name, "", Do::Browse(format!("{folder}{name}{sign}{end}")))
                    }),
                );
                rows
            }
        }
    }
}

impl App {
    pub fn open_add_project(&mut self) {
        let mut dialog = NewProject::default();
        dialog.begin();
        self.new_project = Some(dialog);
    }

    /// The folder dialog of Windows, which begins where the folder of the current project is. A folder that is a
    /// project already opens that one.
    pub fn open_folder(&mut self) {
        self.moving_folder = None;
        self.ask_folder();
    }

    /// Asks where this folder is now. Its project and the chats of agents in it go along.
    pub fn find_moved_folder(&mut self, from: &str) {
        self.moving_folder = Some(from.to_owned());
        self.ask_folder();
    }

    fn ask_folder(&mut self) {
        let root = self.project_id().and_then(|id| self.root_of(&id)).filter(|_| self.stored.active.is_some());
        let start = root.and_then(|root| parent(&root)).unwrap_or_else(|| self.config.home.clone());
        let is_here = ["//127.0.0.1", "//localhost", "//[::1]"].iter().any(|host| self.address.contains(host));
        if HAS_FOLDER_DIALOG && is_here {
            // A second dialog would lie over the first one.
            if self.chosen_folder.is_none() {
                self.chosen_folder = Some(ask_for_folder(&self.ctx, &start));
            }
            return;
        }
        // The folders of another computer, or without such a dialog, are looked through in the window.
        let end = slash(&start);
        let text = if start.is_empty() { "~/".to_owned() } else { format!("{}{end}", cut_end(&start)) };
        let mut dialog = NewProject { step: Step::Folder, text, ..NewProject::default() };
        dialog.begin();
        self.new_project = Some(dialog);
    }

    pub fn hear_folder_choice(&mut self) {
        let Some(answer) = self.chosen_folder.as_ref().map(|chosen| chosen.try_recv()) else { return };
        match answer {
            Ok(folder) => {
                self.chosen_folder = None;
                if let Some(folder) = folder {
                    self.submit_project(Step::Folder, &folder.to_string_lossy());
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.chosen_folder = None,
        }
    }

    /// The window for a new project, at the address of a repository.
    pub fn open_clone(&mut self) {
        let mut dialog = NewProject { step: Step::Address, ..NewProject::default() };
        dialog.begin();
        self.new_project = Some(dialog);
    }

    /// The same, at the name of a new project.
    pub fn open_new_project(&mut self) {
        let mut dialog = NewProject { step: Step::Name, ..NewProject::default() };
        dialog.begin();
        self.new_project = Some(dialog);
    }

    pub fn hear_folders(&mut self, asked: &str, outcome: Result<Value, String>) {
        let Some(dialog) = self.new_project.as_mut().filter(|dialog| dialog.asked == asked) else { return };
        match outcome {
            Ok(answer) => {
                let part = |entry: &Value, name: &str| entry[name].as_str().unwrap_or_default().to_owned();
                let entries = answer["entries"].as_array().into_iter().flatten();
                // Folders that programs hide for themselves are only there for a person who types their dot.
                let hidden = split(asked).1.starts_with('.');
                dialog.folders = entries
                    .map(|entry| (part(entry, "name"), part(entry, "fullPath")))
                    .filter(|(name, _)| hidden || !name.starts_with('.'))
                    .collect();
                dialog.problem = None;
            }
            Err(problem) => {
                dialog.folders.clear();
                dialog.problem = Some(problem);
            }
        }
    }

    pub fn add_project_window(&mut self, ui: &mut Ui) {
        let named_root = self.config.new_projects.clone();
        let Some(dialog) = &mut self.new_project else { return };
        let mut ask = None;
        if dialog.browses() {
            // For the place of a copy only the folder around it is looked into.
            let path = match dialog.step {
                Step::Place(_) => split(&dialog.text).0.to_owned(),
                _ => dialog.text.clone(),
            };
            if path != dialog.asked && !path.is_empty() {
                dialog.asked.clone_from(&path);
                ask = Some(path);
            }
        }
        let rows = dialog.rows(&named_root);
        let key = |modifiers, key| ui.input_mut(|input| input.consume_key(modifiers, key));
        let (down, up) = (key(Modifiers::NONE, Key::ArrowDown), key(Modifiers::NONE, Key::ArrowUp));
        let always = key(Modifiers::CTRL, Key::Enter);
        let enter = key(Modifiers::NONE, Key::Enter);
        let mut back = key(Modifiers::NONE, Key::Escape);
        back |= dialog.text.is_empty() && key(Modifiers::NONE, Key::Backspace);
        dialog.place = dialog.place.filter(|_| !rows.is_empty()).map(|place| place.min(rows.len() - 1));
        if !rows.is_empty() && (down || up) {
            let count = rows.len();
            dialog.place = Some(match dialog.place {
                None if down => 0,
                None => count - 1,
                Some(place) if down => (place + 1) % count,
                Some(place) => (place + count - 1) % count,
            });
        }
        let mut chosen = dialog.place.filter(|_| enter);
        let typed = dialog.text.trim().to_owned();
        let submits = match dialog.step {
            Step::Sources => None,
            Step::Folder => Some("Add"),
            Step::Address => Some("Continue"),
            Step::Place(_) => Some("Create & Clone"),
            Step::Name => Some("Create"),
        };
        let mut submit = submits.is_some() && !typed.is_empty() && (always || (enter && chosen.is_none()));
        // What stands over the entries: the repository, or the new project.
        let summary = match &dialog.step {
            Step::Place(address) => Some(("Repository", icons::LINK, address.clone(), address.clone())),
            Step::Name if typed.is_empty() => {
                Some(("", icons::FOLDER_GIT_2, "New project".to_owned(), format!("Goes in {named_root}")))
            }
            Step::Name => {
                let folder = format!("{named_root}{}{}", slash(&named_root), folder_name(&typed));
                Some(("", icons::FOLDER_GIT_2, typed.clone(), format!("Creates {folder}")))
            }
            _ => None,
        };
        let head = match dialog.step {
            Step::Sources => "Sources",
            Step::Folder => "Directories",
            Step::Place(_) => "Select where to clone",
            Step::Address | Step::Name => "",
        };
        let hint = match dialog.step {
            Step::Sources => "Search...",
            Step::Address => "Enter Git clone URL",
            Step::Name => "Project name",
            _ => "Enter path (e.g. ~/projects/my-app)",
        };
        let over = match &summary {
            Some((name, ..)) => 56.0 + if name.is_empty() { 0.0 } else { 28.0 },
            None => 0.0,
        };
        let head_height = if head.is_empty() { 0.0 } else { 28.0 };
        let below = if dialog.problem.is_some() { 48.0 } else { 0.0 };
        let list = if dialog.step == Step::Address { 100.0 } else { 16.0 + head_height + rows.len() as f32 * 32.0 };
        let height = (list + below).min(room::list_height(ui.ctx(), 330.0 - over, 88.0 + over));
        let sheet = room::width(ui.ctx(), 574.0);
        let top = room::list_top(ui.ctx());
        let area =
            egui::Modal::default_area(egui::Id::unique("new project")).anchor(egui::Align2::CENTER_TOP, vec2(0.0, top));
        let modal = egui::Modal::new(egui::Id::unique("new project")).frame(sheet_frame(12)).area(area);
        let shown = modal.backdrop_color(crate::palette::scrim()).show(ui.ctx(), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(sheet, 88.0 + over + height), Sense::hover());
            let painter = ui.painter().clone();
            let arrow = Rect::from_min_size(rect.min + vec2(11.0, 8.0), vec2(32.0, 32.0));
            back |= crate::bar::icon_button(ui, arrow, "Back", icons::ARROW_LEFT, 16.0, theme::muted()).clicked();
            let room = if submits.is_some() { sheet - 204.0 } else { sheet - 64.0 };
            let field = Rect::from_min_size(rect.min + vec2(41.0, 14.0), vec2(room, 20.0));
            // Each step has a text of its own, so what can be undone in one is nothing for the next.
            let id = field_id(ui, "folder").with(dialog.before.len());
            let edit = egui::TextEdit::singleline(&mut dialog.text).id(id).frame(egui::Frame::NONE);
            let edit = ui.put(field, edit.margin(egui::Margin::ZERO).font(sm(theme::text()).format().font_id));
            if dialog.text.is_empty() {
                sm(theme::muted()).at(&painter, field.min, hint);
            }
            if edit.changed() {
                dialog.place = (dialog.step == Step::Sources).then_some(0);
                dialog.problem = None;
            }
            if std::mem::take(&mut dialog.fresh) || !edit.has_focus() {
                edit.request_focus();
                let end = egui::text::CCursor::new(dialog.text.chars().count());
                let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                state.store(ui.ctx(), id);
            }
            if let Some(words) = submits {
                let keys = if dialog.place.is_some() { "Ctrl Enter" } else { "Enter" };
                submit |= submit_button(ui, rect, words, keys, !typed.is_empty());
            }
            let does = match dialog.step {
                Step::Address => "Continue",
                Step::Name if dialog.place.is_none() => "Create",
                _ if dialog.place.is_some() => "Select",
                _ => "",
            };
            foot(ui, rect, "Backspace", does, "Back");
            let mut top = rect.top() + 48.0;
            if let Some((name, icon, title, about)) = &summary {
                let mut line = top + 8.0;
                if !name.is_empty() {
                    xs(theme::muted()).weight(500.0).label(ui, pos2(rect.left() + 16.0, line + 6.0), name);
                    line += 28.0;
                }
                icon.at(&painter, pos2(rect.left() + 16.0, line + 8.0), 16.0, theme::muted());
                sm(theme::text()).fit(ui, pos2(rect.left() + 40.0, line + 7.0), title, sheet - 64.0);
                let dim = theme::muted();
                xs(dim).fit(ui, pos2(rect.left() + 40.0, line + 27.0), about, sheet - 64.0);
                top += over;
            }
            if dialog.step == Step::Address {
                let words = "Enter a Git clone URL and press Enter to continue.";
                let words = sm(theme::muted()).lay(&painter, words, sheet - 34.0);
                theme::label(ui, pos2(rect.center().x - words.size().x / 2.0, top + 40.0), words, theme::muted());
                return;
            }
            let list = Rect::from_min_max(pos2(rect.left() + 8.0, top), pos2(rect.right() - 6.0, rect.bottom() - 40.0));
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(list));
            egui::ScrollArea::vertical().id_salt("folders").auto_shrink(false).show(&mut inner, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(8.0);
                if !head.is_empty() {
                    let (line, _) = ui.allocate_exact_size(vec2(sheet - 22.0, 28.0), Sense::hover());
                    xs(theme::muted()).weight(500.0).label(ui, line.min + vec2(8.0, 6.0), head);
                }
                if let Some(problem) = &dialog.problem {
                    let (line, _) = ui.allocate_exact_size(vec2(sheet - 22.0, 48.0), Sense::hover());
                    let words = xs(theme::error_text()).wrap(ui.painter(), problem, sheet - 44.0);
                    theme::label(ui, line.min + vec2(8.0, 4.0), words, theme::error_text());
                }
                for (number, row) in rows.iter().enumerate() {
                    let (line, response) = ui.allocate_exact_size(vec2(sheet - 16.0, 32.0), Sense::click());
                    if response.hovered() && ui.input(|input| input.pointer.is_moving()) {
                        dialog.place = Some(number);
                    }
                    if dialog.place == Some(number) {
                        theme::row(ui.painter(), line, 8.0, true);
                        if down || up {
                            ui.scroll_to_rect(line, None);
                        }
                    }
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        chosen = Some(number);
                    }
                    if !ui.is_rect_visible(line) {
                        continue;
                    }
                    row.icon.at(ui.painter(), line.min + vec2(8.0, 8.0), 16.0, theme::muted());
                    let end =
                        sm(theme::text()).within(ui.painter(), line.min + vec2(32.0, 6.0), &row.name, sheet - 74.0);
                    let at = line.min + vec2(38.0 + end, 8.0);
                    xs(theme::muted()).within(ui.painter(), at, &row.detail, (sheet - 94.0 - end).max(20.0));
                    if row.run == Do::Go(Step::Sources) {
                        let at = pos2(line.right() - 22.0, line.top() + 8.0);
                        icons::CHEVRON_RIGHT.at(ui.painter(), at, 16.0, tint(theme::muted(), 0.7));
                    }
                }
                ui.add_space(8.0);
            });
        });
        let mut close = shown.backdrop_response.clicked();
        if let Some(row) = chosen.and_then(|place| rows.get(place)) {
            match row.run.clone() {
                Do::Go(step) => dialog.go(step),
                Do::Browse(path) => (dialog.text, dialog.place, dialog.fresh) = (path, None, true),
            }
            submit = false;
        } else if back && !submit {
            close |= !dialog.back();
        }
        let step = dialog.step.clone();
        if let Some(path) = ask {
            self.ask("filesystem.browse", json!({ "partialPath": path }), Topic::Folders(path.clone()));
        }
        if submit {
            self.submit_project(step, &typed);
        } else if close {
            self.new_project = None;
            self.composer.focus = true;
        }
    }

    pub fn open_as_project(&mut self, folder: &str) {
        self.moving_folder = None;
        self.submit_project(Step::Folder, folder);
    }

    /// `~` at the start is the home folder of the computer with the server.
    fn whole_path(&self, path: &str) -> String {
        let path = cut_end(path.trim());
        match path.strip_prefix('~').filter(|rest| rest.is_empty() || rest.starts_with(['/', '\\'])) {
            Some(rest) if !self.config.home.is_empty() => format!("{}{rest}", cut_end(&self.config.home)),
            _ => path.to_owned(),
        }
    }

    fn submit_project(&mut self, step: Step, typed: &str) {
        let page = self.draft_key();
        match step {
            Step::Sources => {}
            Step::Address => {
                if let Some(dialog) = &mut self.new_project {
                    dialog.go(Step::Place(address_of(typed)));
                }
            }
            Step::Folder => {
                let folder = self.whole_path(typed);
                self.new_project = None;
                if let Some(from) = self.moving_folder.take() {
                    let payload = json!({ "from": from, "to": folder });
                    self.ask("folders.move", payload, Topic::Action("The folder was not changed"));
                    return;
                }
                let known = self.shell.projects.iter().find(|project| same_folder(&project.workspace_root, &folder));
                match known.map(|project| project.id.clone()) {
                    Some(id) => self.show_project(Some(id)),
                    None => self.create_project(&folder),
                }
            }
            Step::Place(address) => {
                let folder = self.whole_path(typed);
                let id = new_id();
                let title = split(&folder).1;
                let payload = json!({
                    "projectId": id, "title": if title.is_empty() { &folder } else { title },
                    "createdAt": crate::clock::iso_now(), "remoteUrl": address, "destinationPath": folder,
                });
                self.new_project = None;
                self.ask("projectClone.start", payload, Topic::NewProject { id, page });
            }
            Step::Name => {
                self.new_project = None;
                let topic = Topic::NewProject { id: String::new(), page };
                self.ask("projects.createNew", json!({ "name": typed }), topic);
            }
        }
    }

    fn create_project(&mut self, folder: &str) {
        let id = new_id();
        let page = self.draft_key();
        let payload = project_payload(folder, &id);
        self.ask("projects.mutate", payload, Topic::NewProject { id, page });
    }

    pub fn cli_project(&mut self, folder: &str, answer: crate::control::Answer) {
        let known = self.shell.projects.iter().find(|project| same_folder(&project.workspace_root, folder));
        if let Some(id) = known.map(|project| project.id.clone()) {
            self.show_project(Some(id.clone()));
            let _ = answer.send(Ok(json!({ "projectId": id })));
            return;
        }
        let wanted = new_id();
        let page = self.draft_key();
        let payload = project_payload(folder, &wanted);
        self.ask("projects.mutate", payload, Topic::CliProject { wanted, page, answer });
    }

    pub fn hear_cli_project(
        &mut self,
        wanted: String,
        page: &str,
        answer: crate::control::Answer,
        outcome: Result<Value, String>,
    ) {
        let reply = outcome.map(|result| {
            let id = result["projectId"].as_str().unwrap_or(&wanted).to_owned();
            self.hear_new_project(wanted, page, Ok(result));
            json!({ "projectId": id })
        });
        let _ = answer.send(reply);
    }

    pub fn remove_project(&mut self, id: &str) {
        self.close_all_tabs_of_project(id);
        let threads = self.shell.threads.values().filter(|thread| thread.project_id == id);
        let threads: Vec<&str> = threads.map(|thread| thread.id.as_str()).collect();
        // The question counted these threads, so the server may delete them with the project.
        let payload = json!({
            "type": "project.delete", "commandId": new_id(), "projectId": id,
            "force": true, "expectedThreadIds": threads,
        });
        self.ask("projects.mutate", payload, Topic::Action("The project was not removed"));
    }

    pub fn hear_new_project(&mut self, id: String, page: &str, outcome: Result<Value, String>) {
        let answer = match outcome {
            Ok(answer) => answer,
            Err(problem) => return self.say(format!("The project was not added. {problem}")),
        };
        if let Some(problem) = answer["commitError"].as_str() {
            self.say(problem.to_owned());
        }
        // The server names a project that it made itself, or that had this folder before.
        let id = answer["projectId"].as_str().map_or(id, str::to_owned);
        if self.draft_key() == page {
            return self.show_project(Some(id));
        }
        // The person went on somewhere else, so it only gets its tab.
        if !self.stored.has_project(&id) {
            let tab_id = self.next_tab_id(&id);
            self.stored.tabs.push(crate::stored::ProjectTab::with_id(tab_id, id, None));
        }
    }

    pub fn follow_clones(&mut self) {
        self.ask("subscribeProjectClones", json!({}), Topic::Clones);
    }

    /// The list of the copies that are being made, each time all of them.
    pub fn hear_clones(&mut self, list: &Value) {
        let Some(clones) = list.as_array() else { return };
        self.clones.clone_from(clones);
        let same = |(id, since): &(String, String), clone: &Value| {
            clone["projectId"] == id.as_str() && clone["startedAt"] == since.as_str() && clone["phase"] == "running"
        };
        // What was put away while it ran comes back when it fails.
        self.clones_seen.retain(|seen| {
            let clone = clones.iter().find(|clone| clone["projectId"] == seen.0.as_str());
            clone.is_some_and(|clone| same(seen, clone) || clone["phase"] != "failed")
        });
    }

    /// How far each copy of a repository is, at the upper right.
    pub fn clone_cards(&mut self, ui: &mut Ui, area: Rect) {
        let mut top = area.top() + 8.0;
        let text = |clone: &Value, name: &str| clone[name].as_str().unwrap_or_default().to_owned();
        for clone in self.clones.clone() {
            let id = text(&clone, "projectId");
            let key = (id.clone(), text(&clone, "startedAt"));
            // On the page of the project itself nobody has to be told that it is there.
            if clone["phase"] == "done" && self.open.is_none() && self.project_id().as_ref() == Some(&id) {
                self.clones_seen.insert(key.clone());
            }
            if self.clones_seen.contains(&key) {
                continue;
            }
            let place = text(&clone, "destinationPath");
            let name = split(cut_end(&place)).1.to_owned();
            let (title, about, icon, color, first, second) = match clone["phase"].as_str() {
                Some("running") => {
                    let title = format!("Cloning {name}");
                    (title, how_far(&clone), icons::DOWNLOAD, theme::info_text(), "Cancel", "")
                }
                Some("done") => (format!("Cloned {name}"), place, icons::CHECK, theme::info_text(), "Open project", ""),
                Some("cancelled") => {
                    (format!("Cancelled cloning {name}"), place, icons::X, theme::muted(), "Retry", "Remove project")
                }
                _ => {
                    let title = format!("Failed to clone {name}");
                    let (icon, color) = (icons::CIRCLE_ALERT, theme::error_text());
                    (title, text(&clone, "error"), icon, color, "Retry", "Remove project")
                }
            };
            let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("clones"));
            let mut ui = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(area));
            let painter = ui.painter().clone();
            let words = sm(theme::muted()).wrap(&painter, &about, 328.0);
            let size = vec2(360.0, 82.0 + words.size().y);
            let card = Rect::from_min_size(pos2(area.right() - size.x - 32.0, top), size);
            ui.set_clip_rect(card.expand(12.0));
            let _ = ui.interact(card, ui.scope_id().with(("card", &id)), Sense::click());
            theme::float(&painter, card, 12.0);
            icon.at(&painter, card.min + vec2(14.0, 14.0), 16.0, color);
            sm(theme::text()).weight(500.0).fit(&ui, card.min + vec2(38.0, 12.0), &title, 280.0);
            theme::label(&ui, card.min + vec2(14.0, 36.0), words, theme::muted());
            let cross = Rect::from_min_size(pos2(card.right() - 30.0, card.top() + 8.0), vec2(24.0, 24.0));
            let shut =
                crate::bar::icon_button(&ui, cross, &format!("Close {id}"), icons::X, 14.0, theme::muted()).clicked();
            let line = card.bottom() - 36.0;
            let wide = |words: &str| sm(theme::text()).weight(500.0).lay(&painter, words, 200.0).size().x + 20.0;
            let main = Rect::from_min_size(pos2(card.right() - 12.0 - wide(first), line), vec2(wide(first), 26.0));
            let pressed = button(&ui, main, first, &format!("{first} {id}"), first != "Cancel").clicked();
            if !second.is_empty() {
                let left = main.left() - 8.0 - wide(second);
                let other = Rect::from_min_size(pos2(left, line), vec2(wide(second), 26.0));
                if button(&ui, other, second, &format!("{second} {id}"), false).clicked() {
                    self.clones_seen.insert(key.clone());
                    self.remove_project(&id);
                }
            }
            if pressed {
                let payload = json!({ "projectId": id });
                match first {
                    "Cancel" => {
                        self.ask("projectClone.cancel", payload, Topic::Action("The clone was not stopped"));
                    }
                    "Retry" => {
                        self.ask("projectClone.retry", payload, Topic::Action("The clone did not start again"));
                    }
                    _ => {
                        self.clones_seen.insert(key.clone());
                        self.show_project(Some(id));
                    }
                }
            }
            if shut {
                self.clones_seen.insert(key);
            }
            top += size.y + 8.0;
        }
    }
}

fn how_far(clone: &Value) -> String {
    let stage = match clone["stage"].as_str() {
        Some("counting") => "Counting objects",
        Some("receiving") => "Receiving objects",
        Some("resolving") => "Resolving deltas",
        Some("checkout") => "Checking out files",
        _ => "Connecting",
    };
    let mut parts = vec![stage.to_owned()];
    parts.extend(clone["percent"].as_i64().map(|percent| format!("{percent}%")));
    if clone["stalled"] == true {
        parts.push("Stalled".into());
    } else {
        parts.extend(clone["detail"].as_str().map(str::to_owned));
    }
    parts.join(" · ")
}

/// The button at the end of the field, with its keys. Gives whether it was pressed.
fn submit_button(ui: &Ui, rect: Rect, words: &str, keys: &str, enabled: bool) -> bool {
    let painter = ui.painter();
    let fade = |color: Color32| if enabled { color } else { tint(color, 0.5) };
    let hint = crate::shortcuts::key_hint(words, keys);
    let words = xs(fade(theme::text())).weight(500.0).lay(painter, words, 140.0);
    let keys = xs(fade(theme::muted())).weight(500.0).lay(painter, keys, 90.0);
    let width = words.size().x + keys.size().x + 24.0;
    let place = Rect::from_min_size(pos2(rect.right() - 10.0 - width, rect.top() + 12.0), vec2(width, 24.0));
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(place, ui.scope_id().with("submit"), sense);
    let since = crate::motion::mark(ui);
    let cap = theme::mix(theme::controls(painter).0, if enabled { 1.0 } else { 0.5 }, theme::popup());
    crate::key::key(ui, &response, place, 7.0, cap);
    let cap = Rect::from_min_max(pos2(place.right() - keys.size().x - 12.0, place.top() + 2.0), place.max)
        .with_max_x(place.right() - 2.0)
        .with_max_y(place.bottom() - 2.0);
    theme::fill(painter, cap, 4.0, tint(theme::text(), 0.12));
    painter.galley(pos2(place.left() + 7.0, place.top() + 4.0), words, theme::text());
    painter.galley(pos2(cap.left() + 5.0, place.top() + 4.0), keys, theme::muted());
    crate::motion::press(ui, &response, since);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(hint).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake::window;

    #[test]
    fn addresses_and_paths_are_read() {
        let github = "https://github.com/acme/tea.git";
        for typed in ["acme/tea", " https://github.com/acme/tea ", "https://github.com/acme/tea/pull/3#x", github] {
            assert_eq!(address_of(typed), github, "{typed}");
        }
        for typed in ["git@a.b:acme/tea.git", "https://a.b/acme/tea.git", "../tea", "/srv/tea", "D:\\work\\tea"] {
            assert_eq!(address_of(typed), typed);
            assert_eq!(name_of(typed), "tea");
        }
        assert_eq!(parent("/a/b/").as_deref(), Some("/a/"));
        assert_eq!(parent("C:\\a\\").as_deref(), Some("C:\\"));
        assert_eq!((parent("~/"), parent("/"), parent("C:\\")), (None, None, None));
        assert_eq!((cut_end("/a/"), cut_end("/"), cut_end("C:\\")), ("/a", "/", "C:\\"));
        assert_eq!((folder_name(" Tea house! "), folder_name("ខ្មែរ")), ("tea-house".into(), "project".into()));
    }

    #[test]
    fn a_repository_is_copied_into_a_folder_and_its_project_opens() {
        let (mut app, mut wire) = window();
        (app.config.home, app.config.new_projects) = ("/home/me".into(), "/data/projects".into());
        app.open_add_project();
        let names = |app: &App| -> Vec<String> {
            app.new_project.as_ref().unwrap().rows(&app.config.new_projects).into_iter().map(|row| row.name).collect()
        };
        assert_eq!(names(&app), ["New project", "Local folder", "Git URL"]);
        app.new_project.as_mut().unwrap().go(Step::Address);
        app.submit_project(Step::Address, "acme/tea");
        let dialog = app.new_project.as_mut().unwrap();
        assert_eq!(dialog.text, "~/tea");
        dialog.folders = vec![("work".into(), "/home/me/work".into())];
        let rows = dialog.rows("");
        assert_eq!(rows[0].run, Do::Browse("~/work/tea".into()));
        let step = dialog.step.clone();
        app.submit_project(step, "~/work/tea");
        let (id, asked) = wire.asked("projectClone.start");
        assert_eq!(asked["destinationPath"], "/home/me/work/tea");
        assert_eq!((&asked["title"], &asked["remoteUrl"]), (&json!("tea"), &json!("https://github.com/acme/tea.git")));
        app.finish(id, Ok(json!({ "projectId": "q" })));
        assert_eq!(app.project_id().as_deref(), Some("q"));
    }

    #[test]
    fn hidden_folders_show_only_when_their_dot_is_typed() {
        let (mut app, _wire) = window();
        app.open_add_project();
        let mut names = |typed: &str| {
            let dialog = app.new_project.as_mut().unwrap();
            dialog.go(Step::Folder);
            typed.clone_into(&mut dialog.asked);
            let entries = [".ssh", "work"].map(|name| json!({ "name": name, "fullPath": format!("/home/me/{name}") }));
            app.hear_folders(typed, Ok(json!({ "entries": entries })));
            app.new_project.as_ref().unwrap().folders.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(names("/home/me/"), ["work"]);
        assert_eq!(names("/home/.me/"), ["work"]);
        assert_eq!(names("/home/me/."), [".ssh", "work"]);
    }

    #[test]
    fn a_folder_from_the_dialog_opens_its_project_or_becomes_one() {
        let (mut app, mut wire) = window();
        let choose = |app: &mut App, folder: Option<&str>| {
            let (send, receive) = std::sync::mpsc::channel();
            app.chosen_folder = Some(receive);
            app.hear_folder_choice();
            assert!(app.chosen_folder.is_some(), "it waits");
            send.send(folder.map(Into::into)).unwrap();
            app.hear_folder_choice();
            assert!(app.chosen_folder.is_none());
        };
        app.close_tab("q");
        choose(&mut app, Some("/q/"));
        assert_eq!(app.stored.active_project(), Some("q"));
        assert_eq!(app.stored.tab_projects(), ["p", "q"]);
        choose(&mut app, None);
        choose(&mut app, Some("/work/new"));
        let (_, asked) = wire.asked("projects.mutate");
        assert_eq!((&asked["type"], &asked["workspaceRoot"]), (&json!("project.create"), &json!("/work/new")));
        // Without the dialog of Windows it begins in the folder that holds the current project.
        app.shell.projects.iter_mut().find(|it| it.id == "q").unwrap().workspace_root = "/home/me/code/q".into();
        app.open_folder();
        assert_eq!(app.new_project.as_ref().unwrap().text, "/home/me/code/");
        assert!(same_folder("D:/Work/Tea", "d:\\work\\tea\\") && !same_folder("/a/B", "/a/b"));
    }

    #[test]
    fn a_card_that_was_closed_comes_back_for_a_failure() {
        let (mut app, _wire) = window();
        let clone = |phase: &str| json!([{ "projectId": "q", "startedAt": "1", "phase": phase }]);
        app.hear_clones(&clone("running"));
        app.clones_seen.insert(("q".into(), "1".into()));
        app.hear_clones(&clone("running"));
        assert_eq!(app.clones_seen.len(), 1);
        app.hear_clones(&clone("failed"));
        assert!(app.clones_seen.is_empty());
        let clone = json!({ "stage": "receiving", "percent": 4, "detail": "1 MiB/s" });
        assert_eq!(how_far(&clone), "Receiving objects · 4% · 1 MiB/s");
    }
}
