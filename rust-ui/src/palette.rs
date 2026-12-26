//! The command list, and the box for writing down an idea.

use crate::actions::Question;
use crate::app::{App, Topic};
use crate::bar::HOME;
use crate::clock;
use crate::composer::{take_enter, take_shortcut};
use crate::contents::Contents;
use crate::floating::COMMAND as FLOAT;
use crate::keyboard::field_id;
use crate::log::Answer;
use crate::model::{Status, Thread};
use crate::pages::Sheet;
use crate::room;
use crate::search::Hit;
use crate::theme::{self, Icon, MUTED, TEXT, icons, rgb, sm, tint, xs};
use crate::to_box::COMMAND;
use eframe::egui::{self, Color32, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};

/// How high the list of entries can get.
pub const LIST: f32 = 330.0;
/// So many of the threads used last stand below the actions.
const RECENT: usize = 12;

#[derive(Clone, Debug, PartialEq)]
enum Run {
    NewThread,
    NewLaptopThread,
    NewThreadIn(String),
    /// A new thread in the folder and on the branch of the open one.
    NewThreadBeside,
    /// The list behind an entry.
    Inside(Inside),
    /// A command that has keys too.
    Keys(&'static str),
    Restart,
    MarkUnread,
    Copy(String),
    Delete,
    Regenerate,
    Sheet(Sheet),
    Update,
    Idea,
    Project(String),
    Thread(String),
    /// A thread where these words were said in this message.
    Hit(Hit),
    AddProject,
    NewProject,
    /// The thread and the project it goes to.
    Move(String, String),
}

/// A list behind an entry of the first one.
#[derive(Clone, Copy, Debug, PartialEq, Hash)]
enum Inside {
    Projects,
    /// All projects, to open one.
    Open,
    Copy,
    /// Where a thread can go.
    Move,
}

enum Sign {
    Icon(Icon),
    Project(String),
}

/// The second line of an entry.
enum Below {
    Nothing,
    /// The project, branch and agent of the thread.
    Thread,
    Words(String),
    /// The thread fits only through the name of its project.
    ProjectName(String),
    Hit(Hit),
}

struct Command {
    sign: Sign,
    text: String,
    /// The end of the text that is bold.
    strong: String,
    detail: String,
    below: Below,
    keys: String,
    /// More words that find it.
    words: &'static str,
    run: Run,
}

impl Command {
    fn new(sign: Sign, text: &str, run: Run) -> Self {
        let (strong, detail, keys) = Default::default();
        Command { sign, text: text.to_owned(), strong, detail, below: Below::Nothing, keys, words: "", run }
    }

    fn height(&self) -> f32 {
        match self.below {
            Below::Nothing => 32.0,
            Below::Thread => 50.0,
            _ => 48.0,
        }
    }

    /// How well the words fit its name, or only what else is known of it.
    fn rank(&self, words: &str) -> Option<usize> {
        let name = format!("{}{}", self.text, self.strong);
        rank(&name, words).or_else(|| Some(rank(&format!("{name} {}", self.words), words)? + 1000))
    }
}

type Groups = Vec<(&'static str, Vec<Command>)>;

#[derive(Default)]
pub struct Palette {
    pub open: bool,
    pub text: String,
    inside: Option<Inside>,
    /// The thread that gets another project, when it is not the open one.
    moves: Option<String>,
    /// What was typed before the list behind an entry opened.
    before: String,
    /// The list opened by itself, so there is none behind it.
    alone: bool,
    place: usize,
    fresh: bool,
    pub messages: crate::search::Messages,
    /// Words that are looked for in the files, in the place of the list.
    pub contents: Option<Contents>,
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
        let mut add = |icon, text: &str, keys: &str, words, run| {
            let keys = if keys.contains('.') { self.shortcuts.label(keys) } else { keys.to_owned() };
            all.push(Command { keys, words, ..Command::new(Sign::Icon(icon), text, run) });
        };
        let project = self.project_id().map(|id| self.project_name(&id)).unwrap_or_default();
        add(icons::SQUARE_PEN, "New thread in ", "", "new thread chat create draft", Run::NewThread);
        add(
            icons::SQUARE_PEN,
            "New thread in...",
            "",
            "new thread project pick choose select",
            Run::Inside(Inside::Projects),
        );
        add(
            icons::MESSAGE_SQUARE_DASHED,
            "New thread without a project",
            "chat.newWithoutProject",
            "new thread no project none chat",
            Run::NewLaptopThread,
        );
        if let Some(thread) = self.open_thread() {
            let words = "find search messages plans";
            add(icons::TEXT_SEARCH, "Find in current thread", "chat.find", words, Run::Keys("chat.find"));
            let words = "copy thread link reference";
            add(icons::LINK, "Copy thread", "thread.copyReference", words, Run::Keys("thread.copyReference"));
            let words = "restart reset reload agent session skills plugins mcp";
            add(icons::ROTATE_CCW, "Restart agent session", "", words, Run::Restart);
            if let Some(branch) = self.branch_of(thread) {
                let name = format!("New thread on {branch}");
                add(icons::MESSAGE_SQUARE_PLUS, &name, "", "", Run::NewThreadBeside);
            }
            let pin = if thread.pinned_at.is_some() { "Unpin thread" } else { "Pin thread" };
            add(icons::PIN, pin, "thread.pin", "", Run::Keys("thread.pin"));
            let settle = if thread.is_archived() { "Take out of Archive" } else { "Move to Archive" };
            add(icons::ARCHIVE, settle, "thread.settle", "", Run::Keys("thread.settle"));
            add(icons::REFRESH_CW, "Regenerate title", "", "", Run::Regenerate);
            if thread.can_be_unread() {
                add(icons::MAIL_OPEN, "Mark unread", "", "", Run::MarkUnread);
            }
            if thread.can_move() {
                let words = "move thread project folder workspace change";
                add(icons::FOLDER, "Move to project...", "", words, Run::Inside(Inside::Move));
            }
            add(icons::COPY, "Copy other", "", "", Run::Inside(Inside::Copy));
            add(icons::TRASH_2, "Delete", "", "", Run::Delete);
        }
        let words = "write type focus message box composer main chat keyboard cursor";
        add(icons::MESSAGE_SQUARE, "Write in the main chat", COMMAND, words, Run::Keys(COMMAND));
        let words = "floating chat float side small panel aside back over window";
        add(icons::PICTURE_IN_PICTURE_2, self.float_words(), FLOAT, words, Run::Keys(FLOAT));
        let words = "go to file open file file picker find file quick open";
        add(icons::FILE_SEARCH, "Go to file", "filePicker.toggle", words, Run::Keys("filePicker.toggle"));
        let words = "search project find in files grep content search text search";
        add(
            icons::TEXT_SEARCH,
            "Search project contents",
            "projectSearch.toggle",
            words,
            Run::Keys("projectSearch.toggle"),
        );
        let words = "open existing project recent switch tab";
        let name = "Open existing project";
        add(icons::FOLDER_OPEN, name, "project.existing", words, Run::Keys("project.existing"));
        let words = "open folder project directory disk";
        add(icons::FOLDER_PLUS, "Open folder", "project.folder", words, Run::Keys("project.folder"));
        if self.stored.active.is_some() {
            add(icons::X, "Close project tab", "project.close", "close tab project", Run::Keys("project.close"));
        }
        add(icons::APP_WINDOW, "New window", "window.new", "new window open", Run::Keys("window.new"));
        if !self.config.new_projects.is_empty() {
            let words = "new project create project empty repository repo git init";
            add(icons::FOLDER_GIT_2, "New project", "", words, Run::NewProject);
        }
        let words = "add project folder directory browse clone remote repository repo git url environment";
        add(icons::FOLDER_PLUS, "Add project", "", words, Run::AddProject);
        let words = "context window size tokens memory summarize compact limit";
        let run = Run::Keys("composer.context");
        add(icons::GAUGE, "Change the context window", "composer.context", words, run);
        let words = "usage use tokens cost spend limits stats analytics";
        add(icons::CHART_NO_AXES_COLUMN, "Open usage", "usage.open", words, Run::Keys("usage.open"));
        let words = "activity history log time today week ideas";
        add(icons::ACTIVITY, "Open activity and ideas", "", words, Run::Sheet(Sheet::Activity));
        let words = "upstream release review rewrite rust queue news";
        add(icons::DOWNLOAD, "Open T3 Code updates", "", words, Run::Sheet(Sheet::Upstream));
        if self.update.is_able() {
            let words = "new version release check download upgrade restart";
            add(icons::DOWNLOAD, "Update Slop Factory", "", words, Run::Update);
        }
        add(icons::LIGHTBULB, "Write down an idea", "", "idea note suggest feature wish", Run::Idea);
        let name = if self.has_tips() { "Turn tips off" } else { "Turn tips on" };
        let words = "tip hint suggest shortcut recommend line above message box show hide";
        add(icons::LIGHTBULB, name, "tips.toggle", words, Run::Keys("tips.toggle"));
        let words = "zoom larger smaller size scale text percent";
        for (name, command) in
            [("Zoom in", crate::zoom::IN), ("Zoom out", crate::zoom::OUT), ("Reset the zoom", crate::zoom::RESET)]
        {
            add(icons::SEARCH, name, command, words, Run::Keys(command));
        }
        let words = "settings preferences configuration keybindings";
        add(icons::SETTINGS, "Open settings", "", words, Run::Sheet(Sheet::Settings));
        for command in &mut all {
            match command.run {
                Run::NewThread => command.strong.clone_from(&project),
                Run::Keys("thread.copyReference") => {
                    command.detail = self.open_thread().map(|thread| thread.title.clone()).unwrap_or_default();
                }
                Run::Idea => command.detail = "Alt+N".into(),
                _ => {}
            }
        }
        all
    }

    /// The branch a thread works on, also when it only uses the one of its folder.
    pub fn branch_of(&self, thread: &Thread) -> Option<String> {
        let folder = || thread.worktree_path.clone().or_else(|| self.root_of(&thread.project_id));
        thread.branch.clone().or_else(|| self.branches.current_of(&folder()?))
    }

    /// What of the open thread can be copied besides its link.
    fn copies(&self) -> Vec<Command> {
        let Some(thread) = self.open_thread() else { return Vec::new() };
        let folder = thread.worktree_path.clone().or_else(|| self.root_of(&thread.project_id));
        let copies = [
            (icons::HASH, "Thread ID", Some(thread.id.clone())),
            (icons::GIT_BRANCH, "Branch", self.branch_of(thread)),
            (icons::FOLDER, "Path", folder),
        ];
        let command = |(icon, name, text): (Icon, &str, Option<String>)| {
            Some(Command::new(Sign::Icon(icon), name, Run::Copy(text?)))
        };
        copies.into_iter().filter_map(command).collect()
    }

    fn project_command(&self, id: &str, run: Run) -> Option<Command> {
        let project = self.shell.project(id)?;
        let current = if self.project_id().as_deref() == Some(id) { "Current · " } else { "" };
        let current = if matches!(run, Run::NewThreadIn(_)) { current } else { "" };
        let below = Below::Words(format!("{current}Local · {}", project.workspace_root));
        Some(Command { below, ..Command::new(Sign::Project(id.to_owned()), &project.title, run) })
    }

    /// The projects for a new thread: the one on the screen, "Home", and the others as they were used.
    fn places_for_a_thread(&self) -> Vec<Command> {
        let mut ids: Vec<&str> = self.shell.projects.iter().map(|project| project.id.as_str()).collect();
        ids.retain(|id| !self.is_laptop(id) && self.shell.project(id).is_some_and(|it| it.archived_at.is_none()));
        let used = |id: &str| {
            let threads = self.shell.threads.values().filter(|thread| thread.project_id == id);
            threads.map(Thread::active_at).max().unwrap_or(0)
        };
        ids.sort_by_key(|id| (self.project_id().as_deref() != Some(id), -used(id)));
        let mut all: Vec<_> =
            ids.into_iter().filter_map(|id| self.project_command(id, Run::NewThreadIn(id.to_owned()))).collect();
        let keys = self.shortcuts.label("chat.newWithoutProject");
        let words = "home my laptop computer no project without project";
        let laptop = Command::new(Sign::Icon(icons::LAPTOP), HOME, Run::NewLaptopThread);
        all.insert(all.len().min(1), Command { keys, words, ..laptop });
        all
    }

    /// The list of all projects, to open the tab of one.
    pub fn open_projects(&mut self) {
        self.open_palette();
        self.step_inside(Inside::Open);
        self.palette.alone = true;
    }

    /// All projects, the one that was used last first.
    fn projects_to_open(&self) -> Vec<Command> {
        let mut used: std::collections::HashMap<&str, i64> =
            self.stored.used.iter().map(|(id, at)| (&**id, *at)).collect();
        for thread in self.shell.threads.values() {
            let at = used.entry(&thread.project_id).or_default();
            *at = thread.active_at().max(thread.last_visited_at.unwrap_or(0)).max(*at);
        }
        let all = self.shell.projects.iter().filter(|it| it.archived_at.is_none() && !self.is_laptop(&it.id));
        let mut all: Vec<&str> = all.map(|it| it.id.as_str()).collect();
        all.sort_by_key(|id| -used.get(id).copied().unwrap_or(0));
        all.into_iter().filter_map(|id| self.project_command(id, Run::Project(id.to_owned()))).collect()
    }

    /// The list of the projects for one thread, from its menu.
    pub fn choose_project_for(&mut self, thread: &str) {
        self.open_palette();
        self.palette.moves = Some(thread.to_owned());
        self.step_inside(Inside::Move);
    }

    /// Where a thread can go: not where it is, but out of a worktree into the folder of its project.
    fn places_to_move(&self) -> Vec<Command> {
        let id = self.palette.moves.as_ref().or(self.open.as_ref());
        let Some(thread) = id.and_then(|id| self.shell.threads.get(id)) else { return Vec::new() };
        let fits = |project: &str| project != thread.project_id || thread.worktree_path.is_some();
        let run = |project: &str| Run::Move(thread.id.clone(), project.to_owned());
        let mut ids: Vec<&str> = self.shell.projects.iter().map(|project| project.id.as_str()).collect();
        ids.retain(|id| {
            !self.is_laptop(id) && fits(id) && self.shell.project(id).is_some_and(|it| it.archived_at.is_none())
        });
        let mut all: Vec<_> = ids.into_iter().filter_map(|id| self.project_command(id, run(id))).collect();
        if let Some(laptop) = self.laptop.as_deref().filter(|laptop| *laptop != thread.project_id) {
            let words = "home my laptop computer no project without project";
            all.push(Command { words, ..Command::new(Sign::Icon(icons::LAPTOP), HOME, run(laptop)) });
        }
        all
    }

    /// The thread goes on in another project. The server changes no file for that.
    pub fn move_thread(&mut self, thread: String, project: &str, title: String) {
        let target = match self.is_laptop(project) {
            true => json!({ "type": "scratch" }),
            false => json!({ "type": "project", "projectId": project }),
        };
        let payload = json!({ "threadId": thread, "target": target });
        self.ask("threads.moveWorkspace", payload, Topic::Moved { thread, title });
    }

    pub fn hear_moved(&mut self, id: &str, title: &str, outcome: Result<Value, String>) {
        let answer = match outcome {
            Ok(answer) => answer,
            Err(problem) => return self.say(format!("The thread was not moved. {problem}")),
        };
        // The tab it was in shows something else the next time.
        self.stored.open.retain(|_, open| open != id);
        // The list can come a moment later than this answer.
        let project = answer["projectId"].as_str().unwrap_or_default().to_owned();
        let own = answer["cwd"].as_str().filter(|_| self.is_laptop(&project)).map(str::to_owned);
        if let Some(thread) = self.shell.threads.get_mut(id) {
            (thread.project_id, thread.worktree_path, thread.branch) = (project, own, None);
        }
        if self.open.as_deref() == Some(id) {
            self.go_to_thread(id);
        }
        self.say(format!("The thread is in \"{title}\" now."));
    }

    fn thread_command(&self, thread: &Thread) -> Command {
        let sign = Sign::Icon(icons::MESSAGE_SQUARE);
        let below = Below::Thread;
        Command { below, ..Command::new(sign, &thread.title, Run::Thread(thread.id.clone())) }
    }

    fn found(&self) -> Groups {
        let words = self.palette.text.trim().to_lowercase();
        // With a sign in front only the actions are looked through.
        let (words, only_actions) = match words.strip_prefix('>') {
            Some(words) => (words.trim_start().to_owned(), true),
            None => (words, false),
        };
        let ranked = |commands: Vec<Command>| {
            let mut fits: Vec<_> = commands.into_iter().filter_map(|it| Some((it.rank(&words)?, it))).collect();
            fits.sort_by_key(|(rank, _)| *rank);
            fits
        };
        if let Some(inside) = self.palette.inside {
            let (name, commands) = match inside {
                Inside::Projects => ("Projects", self.places_for_a_thread()),
                Inside::Open => ("Projects", self.projects_to_open()),
                Inside::Copy => ("Copy other", self.copies()),
                Inside::Move => ("Move to project", self.places_to_move()),
            };
            return vec![(name, ranked(commands).into_iter().map(|(_, it)| it).collect())];
        }
        let threads = self.shell.threads.values().filter(|it| it.is_listed());
        if words.is_empty() {
            let mut groups = vec![("Actions", self.commands())];
            if !only_actions {
                let mut recent: Vec<_> = threads.filter(|it| self.open.as_ref() != Some(&it.id)).collect();
                recent.sort_by_key(|it| (-it.active_at().max(it.last_visited_at.unwrap_or(0)), it.id.clone()));
                let recent = recent.into_iter().take(RECENT).map(|it| self.thread_command(it)).collect();
                groups.push(("Recent Threads", recent));
            }
            return groups;
        }
        let mut groups = vec![("Actions", ranked(self.commands()))];
        let mut hits = Vec::new();
        if !only_actions {
            let copies = self.copies().into_iter().map(|it| Command { text: format!("Copy other: {}", it.text), ..it });
            groups.push(("Suggestions", ranked(copies.collect())));
            let mut fits: Vec<_> = threads
                .filter_map(|it| {
                    let command = self.thread_command(it);
                    if let Some(rank) = rank(&it.title, &words) {
                        return Some((rank, -it.active_at(), command));
                    }
                    let project = self.project_name(&it.project_id);
                    let rank = rank(&format!("{} {project}", it.title), &words)?;
                    Some((rank + 1000, -it.active_at(), Command { below: Below::ProjectName(project), ..command }))
                })
                .collect();
            fits.sort_by_key(|(rank, time, _)| (*rank, *time));
            let threads: Vec<_> = fits.into_iter().take(20).map(|(rank, _, it)| (rank, it)).collect();
            let listed: Vec<_> = threads.iter().map(|(_, it)| it.run.clone()).collect();
            groups.push(("Threads", threads));
            let projects = self.shell.projects.iter().filter(|it| it.archived_at.is_none() && !self.is_laptop(&it.id));
            let projects = projects.filter_map(|it| self.project_command(&it.id, Run::Project(it.id.clone())));
            groups.push(("Projects", ranked(projects.collect())));
            let found = self.palette.messages.hits.iter();
            let found = found.filter(|hit| !listed.contains(&Run::Thread(hit.thread.clone())));
            hits.extend(found.filter_map(|hit| {
                let thread = self.shell.threads.get(&hit.thread).filter(|it| it.is_listed())?;
                let detail = self.project_name(&thread.project_id);
                let command = Command::new(Sign::Icon(icons::MESSAGE_SQUARE), &thread.title, Run::Hit(hit.clone()));
                Some(Command { detail, below: Below::Hit(hit.clone()), ..command })
            }));
        }
        // What fits best comes first, and beside threads the others stay short.
        let any_thread = groups.iter().any(|(name, found)| *name == "Threads" && !found.is_empty());
        groups.sort_by_key(|(_, found)| found.first().map_or(usize::MAX, |(rank, _)| *rank));
        let short = |(name, found): (&'static str, Vec<(usize, Command)>)| {
            let most = if name == "Threads" || (!any_thread && name != "Suggestions") { usize::MAX } else { 3 };
            (name, found.into_iter().take(most).map(|(_, it)| it).collect())
        };
        let mut groups: Groups = groups.into_iter().map(short).collect();
        groups.push(("In messages", hits.into_iter().take(10).collect()));
        groups
    }

    fn step_inside(&mut self, inside: Inside) {
        self.palette.before = std::mem::take(&mut self.palette.text);
        (self.palette.inside, self.palette.place, self.palette.fresh) = (Some(inside), 0, true);
    }

    /// Goes back to the first list, with what was typed there.
    fn step_out(&mut self) {
        self.palette.text = std::mem::take(&mut self.palette.before);
        (self.palette.inside, self.palette.moves) = (None, None);
        (self.palette.place, self.palette.fresh) = (0, true);
    }

    pub fn palette_window(&mut self, ui: &mut Ui) {
        if !self.palette.open {
            return;
        }
        if self.palette.contents.is_some() {
            return self.contents_window(ui);
        }
        let words = if self.palette.inside.is_some() { String::new() } else { self.palette.text.clone() };
        let words = if words.starts_with('>') { String::new() } else { words };
        self.look_for(&words, None);
        let mut groups = self.found();
        groups.retain(|(_, commands)| !commands.is_empty());
        let count: usize = groups.iter().map(|(_, commands)| commands.len()).sum();
        let down = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowDown));
        let up = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowUp));
        let enter = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        let mut escape = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let (inside, alone) = (self.palette.inside, self.palette.alone);
        let back = inside.is_some()
            && !self.palette.alone
            && (std::mem::take(&mut escape)
                || self.palette.text.is_empty()
                    && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Backspace)));
        if back {
            self.step_out();
            ui.ctx().request_repaint();
            return;
        }
        if down {
            self.palette.place += 1;
        }
        if up {
            self.palette.place = (self.palette.place + count.max(1) - 1) % count.max(1);
        }
        self.palette.place %= count.max(1);
        let rows: f32 = groups.iter().flat_map(|(_, commands)| commands).map(Command::height).sum();
        let heads = 28.0 + 34.0 * groups.len().saturating_sub(1) as f32;
        let whole = 16.0 + heads + rows;
        let most = room::list_height(ui.ctx(), LIST, 88.0);
        let height = if count == 0 { 100.0 } else { whole.min(most) };
        // The scroll bar has its own place beside the entries.
        let sheet = room::width(ui.ctx(), 574.0);
        let wide = sheet - if whole > most { 22.0 } else { 16.0 };
        let mut run = None;
        let mut step_out = false;
        // It grows down from where the highest one begins.
        let top = room::list_top(ui.ctx());
        let high =
            egui::Modal::default_area(egui::Id::unique("palette")).anchor(egui::Align2::CENTER_TOP, vec2(0.0, top));
        let modal = egui::Modal::new(egui::Id::unique("palette")).frame(sheet_frame(12)).area(high);
        let shown = modal.backdrop_color(tint(rgb(0x09090d), 0.64)).show(ui.ctx(), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(sheet, 88.0 + height), Sense::hover());
            let painter = ui.painter().clone();
            if inside.is_some() && !alone {
                let arrow = Rect::from_min_size(rect.min + vec2(11.0, 8.0), vec2(32.0, 32.0));
                step_out = crate::bar::icon_button(ui, arrow, "Back", icons::ARROW_LEFT, 16.0, MUTED).clicked();
            } else {
                icons::SEARCH.at(&painter, rect.min + vec2(19.0, 16.0), 16.0, MUTED);
            }
            let field = Rect::from_min_size(rect.min + vec2(41.0, 14.0), vec2(sheet - 64.0, 20.0));
            let edit = egui::TextEdit::singleline(&mut self.palette.text).frame(egui::Frame::NONE);
            // Two lists with different texts, so what can be undone in one is nothing for the other.
            let edit = edit.id(field_id(ui, if inside.is_some() { "commands inside" } else { "commands" }));
            let edit = ui.put(field, edit.margin(egui::Margin::ZERO).font(sm(TEXT).format().font_id));
            if self.palette.text.is_empty() {
                let words = if alone {
                    "Search projects..."
                } else if inside.is_some() {
                    "Search..."
                } else {
                    "Search commands, projects, and threads..."
                };
                sm(MUTED).at(&painter, field.min, words);
            }
            if edit.changed() {
                self.palette.place = 0;
            }
            if std::mem::take(&mut self.palette.fresh) || !edit.has_focus() {
                edit.request_focus();
            }
            let steps = inside.is_some() && !alone;
            let close = if steps { "Back" } else { "Close" };
            foot(ui, rect, if steps { "Backspace" } else { "" }, "Select", close);
            if count == 0 {
                let words = sm(MUTED).lay(&painter, "No matching commands, projects, or threads.", sheet - 34.0);
                let at = pos2(rect.center().x - words.size().x / 2.0, rect.top() + 88.0);
                painter.galley(at, words, MUTED);
                return;
            }
            let list = Rect::from_min_max(rect.min + vec2(8.0, 48.0), pos2(rect.right() - 6.0, rect.bottom() - 40.0));
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(list));
            egui::ScrollArea::vertical().id_salt(("commands", inside)).auto_shrink(false).show(&mut inner, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(8.0);
                let mut number = 0;
                for (place, (name, commands)) in groups.iter().enumerate() {
                    if place > 0 {
                        ui.add_space(6.0);
                    }
                    let (head, _) = ui.allocate_exact_size(vec2(sheet - 16.0, 28.0), Sense::hover());
                    xs(MUTED).weight(500.0).at(ui.painter(), head.min + vec2(8.0, 6.0), name);
                    for command in commands {
                        let (row, response) = ui.allocate_exact_size(vec2(wide, command.height()), Sense::click());
                        let chosen = number == self.palette.place;
                        if chosen {
                            theme::row(ui.painter(), row, 8.0, true);
                            if down || up {
                                let edge = if number == 0 { 40.0 } else { 24.0 };
                                ui.scroll_to_rect(row.expand2(vec2(0.0, edge)), None);
                            }
                        }
                        if response.hovered() && ui.input(|input| input.pointer.is_moving()) {
                            self.palette.place = number;
                        }
                        if ui.is_rect_visible(row) {
                            self.command_line(ui, row, command, chosen);
                        }
                        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() || (chosen && enter) {
                            run = Some(command.run.clone());
                        }
                        number += 1;
                    }
                }
                ui.add_space(8.0);
            });
        });
        if step_out {
            self.step_out();
            return;
        }
        if let Some(Run::Inside(inside)) = run {
            self.step_inside(inside);
            return;
        }
        if run == Some(Run::Keys("projectSearch.toggle")) {
            return self.open_contents(true);
        }
        // The list of the projects takes the place of this one.
        if run == Some(Run::Keys("project.existing")) {
            return self.open_projects();
        }
        if escape || shown.backdrop_response.clicked() || run.is_some() {
            self.palette.open = false;
            self.composer.focus = true;
        }
        if let Some(run) = run {
            self.run(ui, run);
        }
    }

    /// One entry with its icon, its second line, and its keys or time at the right.
    fn command_line(&self, ui: &Ui, row: Rect, command: &Command, lit: bool) {
        let painter = ui.painter();
        let sign = Rect::from_min_size(row.min + vec2(8.0, 8.0), vec2(16.0, 16.0));
        match &command.sign {
            Sign::Icon(icon) => icon.at(painter, sign.min, 16.0, theme::row_icon(lit)),
            Sign::Project(id) => self.project_icon_in(ui, sign, id, theme::row_icon(lit)),
        }
        let dim = theme::row_small(lit);
        let top = if matches!(command.below, Below::Nothing) { 6.0 } else { 7.0 };
        let mut left = row.left() + 32.0;
        let mut right = row.right() - 8.0;
        let id = match &command.run {
            Run::Thread(id) => Some(id),
            Run::Hit(hit) => Some(&hit.thread),
            _ => None,
        };
        let thread = id.and_then(|id| self.shell.threads.get(id));
        if let Some(thread) = thread {
            let since = match &command.run {
                Run::Hit(hit) => hit.at.unwrap_or_else(|| thread.active_at()),
                _ => thread.active_at(),
            };
            let time = xs(dim).lay(painter, &clock::ago_in_words(since, self.now), 100.0);
            painter.galley(pos2(right - time.size().x, row.center().y - 8.0), time.clone(), dim);
            right -= time.size().x.max(48.0) + 8.0;
            if let Some((name, color)) = state_of(thread) {
                painter.circle_filled(pos2(left + 3.0, row.top() + top + 10.0), 3.0, color);
                let state = xs(color).size(10.0, 14.0);
                left += 10.0 + state.at(painter, pos2(left + 10.0, row.top() + top + 3.0), name) + 6.0;
            }
        }
        if matches!(command.run, Run::Inside(_)) {
            icons::CHEVRON_RIGHT.at(painter, pos2(right - 14.0, row.top() + 8.0), 16.0, dim);
            right -= 24.0;
        }
        for key in command.keys.split('+').filter(|key| !key.is_empty()).rev() {
            let width = (xs(MUTED).weight(500.0).lay(painter, key, 80.0).size().x + 8.0).max(20.0);
            key_cap(ui, pos2(right - width, row.top() + 6.0), key, dim);
            right -= width + 4.0;
        }
        let at = pos2(left, row.top() + top);
        let room = (right - left).max(40.0);
        let text = sm(TEXT).within(painter, at, &command.text, room);
        left += text + sm(TEXT).weight(600.0).within(painter, at + vec2(text, 0.0), &command.strong, room - text);
        if !command.detail.is_empty() {
            let room = (right - left - 6.0).min(room * 0.45).max(20.0);
            xs(dim).within(painter, pos2(left + 6.0, at.y + 2.0), &command.detail, room);
        }
        let below = pos2(row.left() + 32.0, row.top() + 27.0);
        match &command.below {
            Below::Nothing => {}
            Below::Words(words) => drop(xs(dim).within(painter, below, words, right - below.x)),
            Below::ProjectName(name) => {
                let end = xs(dim).at(painter, below, "Project: ");
                xs(TEXT).weight(600.0).within(painter, below + vec2(end, 0.0), name, right - below.x - end);
            }
            Below::Hit(hit) => self.hit_line(ui, below, right - below.x, hit),
            Below::Thread => drop(thread.map(|thread| self.about_thread(ui, below, right, thread, lit))),
        }
    }

    /// The project of a thread, its branch and its agent, on one line.
    fn about_thread(&self, ui: &Ui, at: egui::Pos2, right: f32, thread: &Thread, lit: bool) {
        let (painter, dim) = (ui.painter(), theme::row_small(lit));
        let mut x = at.x;
        let word = |x: &mut f32, words: &str, most: f32| {
            *x += xs(dim).within(painter, pos2(*x, at.y), words, most.min(right - *x).max(0.0)) + 4.0;
        };
        self.project_icon(ui, Rect::from_min_size(at + vec2(0.0, 2.0), vec2(12.0, 12.0)), &thread.project_id);
        x += 16.0;
        let laptop = self.is_laptop(&thread.project_id);
        let project = if laptop { "No project".to_owned() } else { self.project_name(&thread.project_id) };
        word(&mut x, &project, 180.0);
        word(&mut x, "·", 9.0);
        word(&mut x, "Local", 60.0);
        word(&mut x, "·", 9.0);
        if let Some(branch) = &thread.branch {
            let icon = if thread.worktree_path.is_some() { icons::FOLDER_GIT_2 } else { icons::FOLDER };
            icon.at(painter, pos2(x, at.y + 2.0), 12.0, dim);
            x += 16.0;
            word(&mut x, branch, 180.0);
            word(&mut x, "·", 9.0);
        }
        self.provider_mark(painter, pos2(x + 6.0, at.y + 8.0), 12.0, &thread.model_selection.instance_id, true);
        if self.open.as_ref() == Some(&thread.id) {
            x += 16.0;
            word(&mut x, "·", 9.0);
            word(&mut x, "Current thread", 100.0);
        }
    }

    fn run(&mut self, ui: &Ui, run: Run) {
        let id = self.open.clone().unwrap_or_default();
        match run {
            Run::NewThread => {
                self.log_command("chat.new", None);
                self.show_draft();
            }
            Run::NewLaptopThread => {
                self.log_command("chat.newWithoutProject", None);
                self.stored.active = None;
                self.show_draft();
            }
            Run::NewThreadIn(project) => {
                self.show_project(Some(project));
                self.show_draft();
            }
            Run::NewThreadBeside => {
                if let Some(thread) = self.open_thread().cloned() {
                    self.draft_beside(&thread);
                }
            }
            Run::Inside(_) => {}
            Run::Keys(command) => {
                if self.run_command(ui, command) {
                    self.log_command(command, None);
                }
            }
            Run::Restart => self.restart_agent(&id),
            Run::MarkUnread => self.mark_unread(&id),
            Run::Copy(text) => self.ctx.copy_text(text),
            Run::Delete => {
                let title = self.open_thread().map(|thread| thread.title.clone()).unwrap_or_default();
                self.question = Some(Question::DeleteThread { id, title });
            }
            Run::Regenerate => {
                let command = json!({ "type": "thread.metadata.update", "threadId": id, "regenerateTitle": true });
                self.command("The title was not made again", command);
            }
            Run::Sheet(sheet) => self.open_sheet(sheet),
            Run::Update => self.open_update(),
            Run::Idea => {
                self.log_command("idea.write", None);
                self.open_idea_box();
            }
            Run::Project(id) => self.show_project(Some(id)),
            Run::AddProject => self.open_add_project(),
            Run::NewProject => self.open_new_project(),
            Run::Move(id, project) => {
                let title = self.project_name(&project);
                self.question = Some(Question::MoveThread { id, project, title });
            }
            Run::Thread(id) => self.go_to_thread(&id),
            Run::Hit(hit) => {
                let query = self.palette.messages.query.clone();
                self.go_to_hit(&hit, &query);
            }
        }
    }

    /// Ends the program of the agent, so that the next message starts a new one with the same conversation.
    fn restart_agent(&mut self, thread: &str) {
        let payload =
            json!({ "threadId": thread, "acceptPrunedOffWindowMessages": true, "fields": ["providerSessions"] });
        self.ask("orchestration.getThreadProjection", payload, Topic::Sessions(thread.to_owned()));
    }

    /// The agents of a thread that is to get new ones.
    pub fn hear_sessions(&mut self, thread: &str, outcome: Result<Value, String>) {
        let answer = match outcome {
            Ok(answer) => answer,
            Err(problem) => return self.say(format!("The agent was not restarted. {problem}")),
        };
        for session in answer["providerSessions"].as_array().into_iter().flatten() {
            let command = json!({
                "type": "provider-session.detach", "threadId": thread, "providerSessionId": session["id"],
                "reason": "client-requested",
            });
            self.command("The agent was not restarted", command);
        }
        self.say("Your next message restarts the agent. This conversation is kept.");
        let known = self.shell.threads.get(thread);
        let folder = known.and_then(|it| it.worktree_path.clone().or_else(|| self.root_of(&it.project_id)));
        if let Some((known, folder)) = known.zip(folder) {
            let account = known.model_selection.instance_id.clone();
            let payload = json!({ "instanceId": account, "cwd": folder, "fresh": true });
            self.ask("server.refreshProviders", payload, Topic::Quiet);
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
            let wide = room::width(ui.ctx(), 512.0);
            let (rect, _) = ui.allocate_exact_size(vec2(wide, height), Sense::hover());
            let painter = ui.painter().clone();
            let corner = rect.min + vec2(25.0, 25.0);
            sm(TEXT).size(20.0, 27.5).weight(600.0).at(&painter, corner, "Write down an idea");
            let about = "Enter saves it. Shift+Enter makes a new line. Escape closes and keeps the text.";
            let about = sm(MUTED).wrap(&painter, about, wide - 50.0);
            painter.galley(corner + vec2(0.0, 35.5), about, MUTED);
            let field = Rect::from_min_size(corner + vec2(0.0, 91.5), vec2(wide - 50.0, 72.0));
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
        self.say(crate::app::SAVED);
    }
}

pub fn sheet_frame(radius: u8) -> egui::Frame {
    theme::frame(radius)
}

/// The field for an idea, which is the same in the box and on the page.
pub fn idea_field(ui: &mut Ui, field: Rect, text: &mut String, focus: bool) {
    theme::fill(ui.painter(), field, 8.0, theme::POPUP_FIELD);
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
    theme::focus(ui.painter(), field, 8.0, edit.has_focus());
    if focus {
        edit.request_focus();
    }
}

/// A key as a small cap. Gives where it ends.
pub fn key_cap(ui: &Ui, at: egui::Pos2, key: &str, color: Color32) -> f32 {
    let words = xs(color).weight(500.0).lay(ui.painter(), key, 80.0);
    let cap = Rect::from_min_size(at, vec2((words.size().x + 8.0).max(20.0), 20.0));
    let ground = if theme::pops(ui.painter()) { theme::POPUP_CONTROL } else { tint(TEXT, 0.07) };
    theme::fill(ui.painter(), cap, 4.0, ground);
    let color = if color == theme::POPUP_ROW_SMALL { color } else { MUTED };
    ui.painter().galley_with_override_text_color(cap.center() - words.size() / 2.0, words, color);
    cap.right()
}

/// The strip below a list that says which keys do what.
pub fn foot(ui: &Ui, rect: Rect, back: &str, enter: &str, escape: &str) {
    let painter = ui.painter();
    let top = rect.bottom() - 40.0;
    let corners = egui::CornerRadius { sw: 12, se: 12, ..egui::CornerRadius::ZERO };
    painter.rect_filled(Rect::from_min_max(pos2(rect.left(), top), rect.max), corners, tint(TEXT, 0.02));
    theme::rule(painter, rect.left(), rect.right(), top, theme::BORDER);
    let mut x = key_cap(ui, pos2(rect.left() + 16.0, top + 10.0), "↑", TEXT) + 4.0;
    for (key, words) in [("↓", "Navigate"), ("Enter", enter), (back, "Back"), ("Esc", escape)] {
        if key.is_empty() || words.is_empty() {
            continue;
        }
        x = key_cap(ui, pos2(x, top + 10.0), key, TEXT) + 4.0;
        x += sm(MUTED).weight(500.0).at(painter, pos2(x, top + 10.0), words) + 12.0;
    }
}

/// The word for what a thread is doing, for a list of all threads, with its color.
fn state_of(thread: &Thread) -> Option<(&'static str, Color32)> {
    Some(match thread.status() {
        // Blue is for work that goes on, white for what waits for the person: a popup has no color of a thread group.
        Status::Approval => ("Pending Approval", TEXT),
        Status::Input => ("Awaiting Input", TEXT),
        Status::Action => ("Needs you", TEXT),
        Status::Request => ("Guest Request", TEXT),
        Status::Working => ("Working", theme::INFO_TEXT),
        Status::Preparing => ("Connecting", theme::INFO_TEXT),
        Status::Waiting => ("Waiting", MUTED),
        Status::Checking => ("Checking", MUTED),
        Status::Failed | Status::Limited => ("Failed", theme::ERROR_TEXT),
        Status::Stopped => ("Stopped", TEXT),
        Status::Asks => ("Asks you", TEXT),
        Status::Unfinished => ("Not finished", TEXT),
        Status::Unchecked => ("Not checked", TEXT),
        Status::Ready if thread.interaction_mode == "plan" && thread.has_actionable_proposed_plan => {
            ("Plan Ready", TEXT)
        }
        Status::Ready if thread.is_unread() => ("Completed", theme::POPUP_ROW_SMALL),
        Status::Ready => return None,
    })
}

/// The dark behind a sheet.
pub const SCRIM: Color32 = Color32::from_rgba_premultiplied(6, 6, 8, 163);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_projects_are_listed_as_they_were_used_and_found_by_a_word() {
        let (mut app, _wire) = crate::app::fake::window();
        app.stored.used.clear();
        app.shell.threads.values_mut().for_each(|thread| thread.last_visited_at = Some(5));
        app.stored.used.insert("q".into(), 9);
        app.close_tab("q");
        app.open_projects();
        let names = |app: &App| -> Vec<String> { app.found().remove(0).1.into_iter().map(|it| it.text).collect() };
        assert_eq!(names(&app), ["q", "p"]);
        app.stored.used.insert("p".into(), 10);
        assert_eq!(names(&app), ["p", "q"]);
        app.palette.text = "q".into();
        assert_eq!(app.found()[0].1[0].run, Run::Project("q".into()));
        // A project that has a tab only comes to the front.
        app.show_project(Some("p".into()));
        assert_eq!(app.stored.tabs, ["p"]);
        app.show_project(Some("q".into()));
        assert_eq!(app.stored.tabs, ["p", "q"]);
    }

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

    fn names(app: &App) -> Vec<String> {
        let groups = app.found().into_iter().filter(|(_, commands)| !commands.is_empty());
        let line = |command: Command| format!("{}{}", command.text, command.strong);
        groups.flat_map(|(name, all)| [format!("# {name}")].into_iter().chain(all.into_iter().map(line))).collect()
    }

    #[test]
    fn the_list_has_the_open_thread_and_the_ones_used_last() {
        let (mut app, _wire) = crate::app::fake::window();
        for (id, at) in [("a", 3), ("b", 1), ("c", 2)] {
            let thread = app.shell.threads.get_mut(id).unwrap();
            (thread.title, thread.latest_run_id) = (format!("thread {id}"), Some("r".into()));
            (thread.latest_run_completed_at, thread.branch) = (Some(at), Some("main".into()));
        }
        app.open_palette();
        let all = names(&app);
        let there = |name: &str| all.iter().any(|it| it == name);
        for name in ["New thread in...", "Restart agent session", "New thread on main", "Mark unread", "Copy other"] {
            assert!(there(name), "{name}");
        }
        for name in ["Delete", "Go to file", "Search project contents", "Open usage"] {
            assert!(there(name), "{name}");
        }
        assert_eq!(all[all.len() - 3..], ["# Recent Threads", "thread c", "thread b"]);
        app.palette.text = "path".into();
        assert_eq!(names(&app), ["# Suggestions", "Copy other: Path"]);
        app.palette.text = "copy".into();
        assert_eq!(names(&app)[..3], ["# Actions", "Copy thread", "Copy other"]);
        app.palette.text = "thread b".into();
        assert_eq!(names(&app)[..2], ["# Threads", "thread b"]);
        app.palette.text = "> thread b".into();
        assert!(names(&app).is_empty());
    }

    #[test]
    fn the_lists_behind_an_entry_open_and_close() {
        let (mut app, _wire) = crate::app::fake::window();
        app.open_palette();
        app.palette.text = "in...".into();
        app.step_inside(Inside::Projects);
        assert_eq!(names(&app), ["# Projects", "p", "Home", "q"]);
        app.palette.text = "q".into();
        assert_eq!(names(&app), ["# Projects", "q"]);
        app.step_out();
        assert_eq!((app.palette.text.as_str(), app.palette.inside), ("in...", None));
    }

    #[test]
    fn a_thread_moves_to_another_project_and_its_tab_follows() {
        let (mut app, mut wire) = crate::app::fake::window();
        app.stored.set_draft("a", "not sent yet".into());
        app.open_palette();
        assert!(names(&app).contains(&"Move to project...".to_owned()));
        app.choose_project_for("a");
        assert_eq!(names(&app), ["# Move to project", "q"]);
        app.move_thread("a".into(), "q", "q".into());
        let (id, asked) = wire.asked("threads.moveWorkspace");
        assert_eq!(asked, json!({ "threadId": "a", "target": { "type": "project", "projectId": "q" } }));
        app.finish(id, Err("Finish or stop the thread's current work before moving it.".into()));
        assert_eq!((app.shell.threads["a"].project_id.as_str(), app.project_id().as_deref()), ("p", Some("p")));
        app.move_thread("a".into(), "q", "q".into());
        let (id, _) = wire.asked("threads.moveWorkspace");
        app.finish(id, Ok(json!({ "projectId": "q", "cwd": "/q" })));
        assert_eq!((app.shell.threads["a"].project_id.as_str(), app.project_id().as_deref()), ("q", Some("q")));
        assert_eq!((app.open.as_deref(), app.stored.draft("a")), (Some("a"), "not sent yet"));
        // The tab of the old project does not lead to it any more.
        app.show_project(Some("p".into()));
        assert_ne!(app.open.as_deref(), Some("a"));
        // Not while it works.
        app.shell.threads.get_mut("a").unwrap().status = "running".into();
        app.shell.threads.get_mut("a").unwrap().activity_run_status = Some("running".into());
        assert!(!app.shell.threads["a"].can_move());
    }

    #[test]
    fn a_restart_ends_the_agents_of_the_thread() {
        let (mut app, mut wire) = crate::app::fake::window();
        app.restart_agent("a");
        let (id, asked) = wire.asked("orchestration.getThreadProjection");
        assert_eq!(asked["threadId"], "a");
        app.finish(id, Ok(json!({ "providerSessions": [{ "id": "s" }] })));
        let (_, command) = wire.command();
        assert_eq!((&command["type"], &command["providerSessionId"]), (&json!("provider-session.detach"), &json!("s")));
        assert_eq!(wire.asked("server.refreshProviders").1["cwd"], "/p");
    }

    #[test]
    fn every_word_must_fit_and_starts_count_more() {
        assert!(rank("Move to Archive", "arch mov").is_some());
        assert!(rank("Move to Archive", "delete").is_none());
        assert!(rank("Terminal", "term") < rank("New determination", "term"));
    }
}
