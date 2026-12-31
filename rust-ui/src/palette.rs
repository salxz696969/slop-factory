//! The command list, and the box for writing down an idea.

use crate::actions::Question;
use crate::app::{App, Topic};
use crate::bar::HOME;
use crate::clock;
use crate::commands::{ACTIONS, FIXED, Part, find};
use crate::composer::{take_enter, take_shortcut};
use crate::contents::Contents;
use crate::floating::COMMAND as FLOAT;
use crate::keyboard::field_id;
use crate::keys::caps;
use crate::log::Answer;
use crate::model::{Status, Thread};
use crate::room;
use crate::search::Hit;
use crate::theme::{self, Icon, icons, sm, tint, xs};
use eframe::egui::{self, Color32, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};

/// How high the list of entries can get, and the first screen, which shows all it has in a window of 1000 points.
pub const LIST: f32 = 330.0;
const FIRST_SCREEN: f32 = 664.0;
/// What stands over and below the entries.
const AROUND: f32 = 88.0;
/// So many of the threads used last stand below the actions.
const RECENT: usize = 4;
/// The room for the line over an entry that stands apart.
const APART: f32 = 9.0;

#[derive(Clone, Debug, PartialEq)]
enum Run {
    /// An action of the table in `commands.rs`.
    Action(&'static str),
    NewThreadIn(String),
    /// The list behind an entry.
    Inside(Inside),
    Project(String),
    Thread(String),
    /// A thread where these words were said in this message.
    Hit(Hit),
    /// The thread and the project it goes to.
    Move(String, String),
    /// Keys that only work elsewhere.
    Nothing,
}

impl Run {
    /// The list that opens in the place of this one.
    fn list(&self) -> Option<Inside> {
        match self {
            Run::Inside(inside) => Some(*inside),
            Run::Action("chat.newIn") => Some(Inside::Projects),
            Run::Action("project.existing") => Some(Inside::Open),
            Run::Action("thread.move") => Some(Inside::Move),
            _ => None,
        }
    }
}

/// A list behind an entry of the first one.
#[derive(Clone, Copy, Debug, PartialEq, Hash)]
enum Inside {
    Projects,
    /// All projects, to open one.
    Open,
    /// What can be done with the open thread.
    Thread,
    Copy,
    /// Where a thread can go.
    Move,
    Show,
    /// Every action with its keys.
    All,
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
    keys: Vec<String>,
    /// More words that find it.
    words: String,
    /// Why it can do nothing now.
    why: Option<String>,
    /// It deletes something, so it is red.
    danger: bool,
    /// A line over it sets it apart from the others.
    apart: bool,
    run: Run,
}

impl Command {
    fn new(sign: Sign, text: &str, run: Run) -> Self {
        let (strong, detail, keys, words) = Default::default();
        let (text, below) = (text.to_owned(), Below::Nothing);
        Command { sign, text, strong, detail, below, keys, words, why: None, danger: false, apart: false, run }
    }

    fn height(&self) -> f32 {
        match self.below {
            Below::Nothing => 32.0,
            Below::Thread => 50.0,
            _ => 48.0,
        }
    }

    /// The room for the line over it.
    fn gap(&self) -> f32 {
        if self.apart { APART } else { 0.0 }
    }

    /// How well the words fit its name, or only what else is known of it.
    fn rank(&self, words: &str) -> Option<usize> {
        let name = format!("{}{}", self.text, self.strong);
        let rank = rank(&name, words).or_else(|| Some(rank(&format!("{name} {}", self.words), words)? + 1000))?;
        // What can be done now comes first.
        Some(rank + if self.why.is_some() { 500 } else { 0 })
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
    /// The lists on the way back, with what was typed there.
    before: Vec<(Option<Inside>, String)>,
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
    project: Option<String>,
    pub open: bool,
    /// Kept when the box closes, so that nothing written is lost.
    pub text: String,
    fresh: bool,
    problem: bool,
    /// Opened with its button, so it stays for the next idea. After the keys, Enter leads back to the work.
    stays: bool,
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

    /// An entry for an action of the table.
    fn action(&self, id: &'static str) -> Command {
        let action = find(id).expect("an action of the table");
        let name = self.action_name(action);
        let keys = self.shortcuts.labels(id).to_vec();
        let words = format!("{} {}", action.name, action.words);
        let (why, danger) = (self.why_not(id), id == "thread.delete");
        let mut entry = Command { keys, words, why, ..Command::new(Sign::Icon(action.icon), &name, Run::Action(id)) };
        entry.danger = danger;
        if id == "chat.new" {
            entry.text = "New thread in ".into();
            entry.strong = self.project_id().map(|id| self.project_name(&id)).unwrap_or_default();
        }
        entry
    }

    fn actions(&self, ids: &[&'static str]) -> Vec<Command> {
        ids.iter().map(|id| self.action(id)).collect()
    }

    /// The entries that open a list which is no action of its own.
    fn list_entry(&self, inside: Inside) -> Command {
        let (icon, name, words) = match inside {
            Inside::Thread => (icons::MESSAGE_SQUARE, "This thread...", "open actions menu"),
            Inside::Show => (icons::COLUMNS_2, "Show...", "views open hide files browser changes terminal chat"),
            Inside::Copy => (icons::COPY, "Copy other...", "id branch path thread"),
            _ => (icons::KEYBOARD, "All shortcuts...", "keys keyboard actions commands list everything"),
        };
        Command { words: words.into(), ..Command::new(Sign::Icon(icon), name, Run::Inside(inside)) }
    }

    /// What stands there before anything is typed.
    fn first_screen(&self) -> Groups {
        let start = ["chat.new", "chat.newIn", "project.existing", "filePicker.toggle", "projectSearch.toggle"];
        let mut here = vec![self.list_entry(Inside::Show)];
        if self.open_thread().is_some() {
            here.insert(0, self.list_entry(Inside::Thread));
        }
        let mut app = self.actions(&["idea.write", "usage.open", "look.open", "settings.open"]);
        app.push(self.list_entry(Inside::All));
        vec![("Start", self.actions(&start)), ("Here", here), ("App", app)]
    }

    fn thread_actions(&self) -> Vec<Command> {
        let mut all = self.actions(&["chat.find", "thread.copyReference"]);
        all.push(self.list_entry(Inside::Copy));
        all.extend(self.actions(&[
            "thread.newBeside",
            "thread.pin",
            "thread.settle",
            "thread.toggleRead",
            "thread.rename",
            "thread.regenerateTitle",
            "thread.move",
            "thread.restart",
            "thread.delete",
        ]));
        if let Some(last) = all.last_mut() {
            last.apart = true;
        }
        all
    }

    fn views_to_show(&self) -> Vec<Command> {
        let mut all =
            self.actions(&["layout.files", "preview.toggle", "diff.toggle", "repo.toggle", "terminal.toggle", FLOAT]);
        all[4].text = "Terminal".into();
        all[5].text = "Floating chat".into();
        all.push(self.action("side.toggle"));
        all
    }

    /// Every action of the app in its group, then the keys that never change, and the way to change the others.
    fn all_shortcuts(&self) -> Groups {
        let of = |part: Part| ACTIONS.iter().filter(|it| it.part == part).map(|it| self.action(it.id)).collect();
        let mut all: Groups = Part::ALL.into_iter().map(|part| (part.name(), of(part))).collect();
        // The name of the project stands where only one of the two ways is.
        for entry in all.iter_mut().flat_map(|(_, all)| all).filter(|it| it.run == Run::Action("chat.new")) {
            (entry.text, entry.strong) = ("New thread".into(), String::new());
        }
        let fixed = |(name, keys, about): &(&str, &str, &str)| Command {
            keys: vec![crate::keys::here(keys)],
            why: Some((*about).to_owned()),
            ..Command::new(Sign::Icon(icons::KEYBOARD), name, Run::Nothing)
        };
        all.push(("These stay as they are", FIXED.iter().map(fixed).collect()));
        let change = Command { text: "Change the shortcuts in the settings".into(), ..self.action("shortcuts.open") };
        all.push(("Settings", vec![change]));
        all
    }

    /// The branch a thread works on, also when it only uses the one of its folder.
    pub fn branch_of(&self, thread: &Thread) -> Option<String> {
        let folder = || thread.worktree_path.clone().or_else(|| self.root_of(&thread.project_id));
        thread.branch.clone().or_else(|| self.branches.current_of(&folder()?))
    }

    /// What of the open thread can be copied besides its link.
    pub fn text_to_copy(&self, command: &str) -> Option<String> {
        let thread = self.open_thread()?;
        match command {
            "thread.copyId" => Some(thread.id.clone()),
            "thread.copyBranch" => self.branch_of(thread),
            _ => thread.worktree_path.clone().or_else(|| self.root_of(&thread.project_id)),
        }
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
        let laptop =
            Command { text: HOME.into(), sign: Sign::Icon(icons::LAPTOP), ..self.action("chat.newWithoutProject") };
        all.insert(all.len().min(1), laptop);
        all
    }

    /// The list of all projects, to open the tab of one.
    pub fn open_projects(&mut self) {
        self.open_palette();
        self.step_inside(Inside::Open);
        self.palette.alone = true;
    }

    /// The list of the projects for a new thread, by its key.
    pub fn choose_project_for_new(&mut self) {
        self.open_palette();
        self.step_inside(Inside::Projects);
        self.palette.alone = true;
    }

    /// All projects, the one that was used last first.
    fn projects_to_open(&self) -> Vec<Command> {
        let all = self.projects_by_use().into_iter();
        all.filter_map(|id| self.project_command(&id, Run::Project(id.clone()))).collect()
    }

    pub fn projects_by_use(&self) -> Vec<String> {
        let mut used: std::collections::HashMap<&str, i64> =
            self.stored.used.iter().map(|(id, at)| (&**id, *at)).collect();
        for thread in self.shell.threads.values() {
            let at = used.entry(&thread.project_id).or_default();
            *at = thread.active_at().max(thread.last_visited_at.unwrap_or(0)).max(*at);
        }
        let all = self.shell.projects.iter().filter(|it| it.archived_at.is_none() && !self.is_laptop(&it.id));
        let mut all: Vec<String> = all.map(|it| it.id.clone()).collect();
        all.sort_by_key(|id| -used.get(id.as_str()).copied().unwrap_or(0));
        all
    }

    /// The list of the projects for one thread, from its menu.
    pub fn choose_project_for(&mut self, thread: &str) {
        self.open_palette();
        self.palette.moves = Some(thread.to_owned());
        self.step_inside(Inside::Move);
        self.palette.alone = true;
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
            let words = "home my laptop computer no project without project".to_owned();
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
        for tab in &mut self.stored.tabs {
            if tab.thread.as_deref() == Some(id) {
                tab.thread = None;
            }
        }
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
            let groups = match inside {
                Inside::Projects => vec![("Projects", self.places_for_a_thread())],
                Inside::Open => {
                    let others = self.actions(&["project.folder", "project.new", "project.add"]);
                    vec![("Projects", self.projects_to_open()), ("Another one", others)]
                }
                Inside::Thread => vec![("This thread", self.thread_actions())],
                Inside::Copy => {
                    let copies = self.actions(&["thread.copyId", "thread.copyBranch", "thread.copyPath"]);
                    vec![("Copy other", copies)]
                }
                Inside::Move => vec![("Move to project", self.places_to_move())],
                Inside::Show => vec![("Show", self.views_to_show())],
                Inside::All => self.all_shortcuts(),
            };
            // Without words the groups keep their order, and with them what fits best stands first.
            if words.is_empty() {
                return groups;
            }
            if inside == Inside::All {
                let mut all: Vec<Command> = groups.into_iter().flat_map(|(_, commands)| commands).collect();
                // The way to the settings stands in its group already.
                all.pop();
                return vec![("Shortcuts", ranked(all).into_iter().map(|(_, it)| it).collect())];
            }
            let sorted = |commands| ranked(commands).into_iter().map(|(_, it)| it).collect();
            return groups.into_iter().map(|(name, commands)| (name, sorted(commands))).collect();
        }
        let threads = self.shell.threads.values().filter(|it| it.is_listed() || it.outside.is_some());
        if words.is_empty() {
            let mut groups = self.first_screen();
            if !only_actions {
                let mut recent: Vec<_> = threads.filter(|it| self.open.as_ref() != Some(&it.id)).collect();
                recent.sort_by_key(|it| (-it.active_at().max(it.last_visited_at.unwrap_or(0)), it.id.clone()));
                let line = |thread: &Thread| {
                    let detail = self.place_name(thread);
                    Command { detail, below: Below::Nothing, ..self.thread_command(thread) }
                };
                groups.push(("Recent threads", recent.into_iter().take(RECENT).map(line).collect()));
            }
            return groups;
        }
        // In Home both ways to a new thread are the same.
        let in_home = self.project_id().is_some_and(|project| self.is_laptop(&project));
        let ids = ACTIONS.iter().map(|action| action.id).filter(|id| !in_home || *id != "chat.newWithoutProject");
        let mut actions = self.actions(&ids.collect::<Vec<_>>());
        if self.open_thread().is_some() {
            actions.extend([Inside::Thread, Inside::Copy].map(|inside| self.list_entry(inside)));
        }
        actions.extend([Inside::Show, Inside::All].map(|inside| self.list_entry(inside)));
        let mut groups = vec![("Actions", ranked(actions))];
        let mut hits = Vec::new();
        if !only_actions {
            let mut fits: Vec<_> = threads
                .filter_map(|it| {
                    let command = self.thread_command(it);
                    if let Some(rank) = rank(&it.title, &words) {
                        return Some((rank, -it.active_at(), command));
                    }
                    let project = self.place_name(it);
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
            groups.push(("Projects", ranked(projects.chain(self.named_places()).collect())));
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
            let most = if name == "Threads" || !any_thread { usize::MAX } else { 5 };
            (name, found.into_iter().take(most).map(|(_, it)| it).collect())
        };
        let mut groups: Groups = groups.into_iter().map(short).collect();
        groups.push(("In messages", hits.into_iter().take(10).collect()));
        groups
    }

    /// The entries of the lists of projects, with what they are for, because here they stand among all others.
    fn named_places(&self) -> Vec<Command> {
        let new = self.places_for_a_thread().into_iter().filter_map(|it| match &it.run {
            Run::NewThreadIn(project) if self.project_id().as_ref() != Some(project) => {
                Some(Command { text: format!("New thread in {}", it.text), ..it })
            }
            _ => None,
        });
        let moves = self.open_thread().is_some_and(Thread::can_move);
        let moves = self.places_to_move().into_iter().filter(|_| moves);
        new.chain(moves.map(|it| Command { text: format!("Move this thread to {}", it.text), ..it })).collect()
    }

    fn step_inside(&mut self, inside: Inside) {
        let before = (self.palette.inside, std::mem::take(&mut self.palette.text));
        self.palette.before.push(before);
        (self.palette.inside, self.palette.place, self.palette.fresh) = (Some(inside), 0, true);
    }

    /// Goes back to the list before, with what was typed there.
    fn step_out(&mut self) {
        (self.palette.inside, self.palette.text) = self.palette.before.pop().unwrap_or_default();
        self.palette.moves = None;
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
        let rows = groups.iter().flat_map(|(_, commands)| commands);
        let rows: f32 = rows.map(|command| command.height() + command.gap()).sum();
        let heads = 28.0 + 34.0 * groups.len().saturating_sub(1) as f32;
        let whole = 16.0 + heads + rows;
        // The lists of projects can be long, and all others show what they have.
        let of_projects = matches!(inside, Some(Inside::Projects | Inside::Open | Inside::Move));
        let is_long = self.palette.text.is_empty() && !of_projects;
        // It grows down from where the highest one begins.
        let top = top_of(ui.ctx());
        let room = ui.ctx().content_rect().height() - top - AROUND - 12.0;
        let most = if is_long { FIRST_SCREEN } else { LIST }.min(room).max(60.0);
        let height = if count == 0 { 100.0 } else { whole.min(most) };
        // The scroll bar has its own place beside the entries.
        let sheet = room::width(ui.ctx(), 574.0);
        let wide = sheet - if whole > most { 22.0 } else { 16.0 };
        let mut run = None;
        let mut step_out = false;
        let high =
            egui::Modal::default_area(egui::Id::unique("palette")).anchor(egui::Align2::CENTER_TOP, vec2(0.0, top));
        let modal = egui::Modal::new(egui::Id::unique("palette")).frame(sheet_frame(12)).area(high);
        let shown = modal.backdrop_color(crate::palette::scrim()).show(ui.ctx(), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(sheet, 88.0 + height), Sense::hover());
            let painter = ui.painter().clone();
            if inside.is_some() && !alone {
                let arrow = Rect::from_min_size(rect.min + vec2(11.0, 8.0), vec2(32.0, 32.0));
                step_out =
                    crate::bar::icon_button(ui, arrow, "Back", icons::ARROW_LEFT, 16.0, theme::muted()).clicked();
            } else {
                icons::SEARCH.at(&painter, rect.min + vec2(19.0, 16.0), 16.0, theme::muted());
            }
            let field = Rect::from_min_size(rect.min + vec2(41.0, 14.0), vec2(sheet - 64.0, 20.0));
            let edit = egui::TextEdit::singleline(&mut self.palette.text).frame(egui::Frame::NONE);
            // Two lists with different texts, so what can be undone in one is nothing for the other.
            let edit = edit.id(field_id(ui, if inside.is_some() { "commands inside" } else { "commands" }));
            let edit = ui.put(field, edit.margin(egui::Margin::ZERO).font(sm(theme::text()).format().font_id));
            if self.palette.text.is_empty() {
                let words = if alone {
                    "Search projects..."
                } else if inside == Some(Inside::All) {
                    "Search all actions..."
                } else if inside.is_some() {
                    "Search..."
                } else {
                    "Search actions, projects, and threads..."
                };
                sm(theme::muted()).at(&painter, field.min, words);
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
                let place =
                    Rect::from_min_max(rect.min + vec2(8.0, 52.0), pos2(rect.right() - 8.0, rect.bottom() - 44.0));
                crate::mascot::state(ui, place, crate::mascot::Scene::Search, "Nothing fits these words", "");
                return;
            }
            let list = Rect::from_min_max(rect.min + vec2(8.0, 48.0), pos2(rect.right() - 6.0, rect.bottom() - 40.0));
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(list));
            egui::ScrollArea::vertical()
                .id_salt(("commands", inside, self.palette.before.len()))
                .auto_shrink(false)
                .show(&mut inner, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add_space(8.0);
                    let mut number = 0;
                    for (place, (name, commands)) in groups.iter().enumerate() {
                        if place > 0 {
                            ui.add_space(6.0);
                        }
                        let (head, _) = ui.allocate_exact_size(vec2(sheet - 16.0, 28.0), Sense::hover());
                        xs(theme::muted()).weight(500.0).label(ui, head.min + vec2(8.0, 6.0), name);
                        for command in commands {
                            if command.gap() > 0.0 {
                                let (line, _) = ui.allocate_exact_size(vec2(wide, command.gap()), Sense::hover());
                                theme::rule(
                                    ui.painter(),
                                    line.left() + 8.0,
                                    line.right() - 8.0,
                                    line.center().y,
                                    theme::border(),
                                );
                            }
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
                            // What cannot be done now does not close the menu.
                            let chooses = response.clicked() || (chosen && enter);
                            if command.why.is_none() {
                                response.on_hover_cursor(egui::CursorIcon::PointingHand);
                                if chooses {
                                    run = Some(command.run.clone());
                                }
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
        if let Some(inside) = run.as_ref().and_then(Run::list) {
            self.step_inside(inside);
            return;
        }
        if run == Some(Run::Action("projectSearch.toggle")) {
            return self.open_contents(true);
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
        let dim = theme::row_small(lit);
        // Red is for deleting, and gray for what cannot be done now.
        let (color, mark) = match command {
            Command { why: Some(_), .. } => (dim, dim),
            Command { danger: true, .. } => (theme::error_text(), theme::error_text()),
            _ => (theme::text(), theme::row_icon(lit)),
        };
        match &command.sign {
            Sign::Icon(icon) => icon.at(painter, sign.min, 16.0, mark),
            Sign::Project(id) => self.project_icon_in(ui, sign, id, mark),
        }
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
        if command.run.list().is_some() {
            icons::CHEVRON_RIGHT.at(painter, pos2(right - 14.0, row.top() + 8.0), 16.0, dim);
            right -= 24.0;
        }
        // Two of its shortcuts at most, and in a small window one.
        let most = if row.width() < 440.0 { 1 } else { 2 };
        if command.run == Run::Nothing {
            let words = xs(dim).weight(500.0).lay(painter, &command.keys.concat(), 180.0);
            right -= words.size().x + 8.0;
            painter.galley(pos2(right + 8.0, row.top() + 8.0), words, dim);
        }
        let labels = command.keys.iter().filter(|_| command.run != Run::Nothing).take(most);
        for (number, label) in labels.enumerate().collect::<Vec<_>>().into_iter().rev() {
            for key in caps(label).into_iter().rev() {
                let width = (xs(theme::muted()).weight(500.0).lay(painter, key, 160.0).size().x + 8.0).max(20.0);
                key_cap(ui, pos2(right - width, row.top() + 6.0), key, dim);
                right -= width + 4.0;
            }
            if number > 0 {
                let words = xs(dim).lay(painter, "or", 20.0);
                painter.galley(pos2(right - words.size().x - 2.0, row.top() + 8.0), words.clone(), dim);
                right -= words.size().x + 8.0;
            }
        }
        let at = pos2(left, row.top() + top);
        let room = (right - left).max(40.0);
        let detail = command.why.as_ref().unwrap_or(&command.detail);
        // A long title leaves some room for what stands behind it.
        let room = if detail.is_empty() { room } else { (room * 0.7).max(40.0) };
        let text = sm(color).within(painter, at, &command.text, room);
        left += text + sm(color).weight(600.0).within(painter, at + vec2(text, 0.0), &command.strong, room - text);
        let rest = right - left - 6.0;
        if !detail.is_empty() && rest > 30.0 {
            xs(dim).within(painter, pos2(left + 6.0, at.y + 2.0), detail, rest);
        }
        let below = pos2(row.left() + 32.0, row.top() + 27.0);
        match &command.below {
            Below::Nothing => {}
            Below::Words(words) => drop(xs(dim).within(painter, below, words, right - below.x)),
            Below::ProjectName(name) => {
                let end = xs(dim).at(painter, below, "Project: ");
                xs(theme::text()).weight(600.0).within(painter, below + vec2(end, 0.0), name, right - below.x - end);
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
        match run {
            Run::Action(id) => {
                // These have a place of their own for the keyboard.
                let part = find(id).map(|action| action.part);
                let elsewhere = matches!(part, Some(Part::Views | Part::Page | Part::Terminal | Part::Files));
                if elsewhere || id == "thread.rename" {
                    self.composer.focus = false;
                }
                if self.run_command(ui, id) {
                    self.log_command(id, None);
                }
            }
            Run::NewThreadIn(project) => {
                self.show_project(Some(project));
                self.show_draft();
            }
            Run::Inside(_) | Run::Nothing => {}
            Run::Project(id) => self.show_project(Some(id)),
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
    pub fn restart_agent(&mut self, thread: &str) {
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
        if self.idea.text.is_empty() {
            self.idea.project = None;
        }
        self.idea.stays = false;
        self.load_ideas();
    }

    #[cfg(test)]
    pub fn open_ideas(&mut self) {
        self.open_idea_box();
        self.idea.stays = true;
    }

    /// The project that an idea is for.
    pub fn idea_place(&self) -> String {
        self.project_id().map(|id| self.project_name(&id)).unwrap_or_default()
    }

    pub fn idea_destination(&self) -> String {
        self.idea.project.clone().unwrap_or_else(|| self.idea_place())
    }

    pub fn idea_picker(&mut self, ui: &mut Ui, at: egui::Pos2, max_width: f32) {
        let current = self.idea_destination();
        let mut projects: Vec<_> =
            self.shell.projects.iter().filter(|p| p.archived_at.is_none()).map(|p| self.project_name(&p.id)).collect();
        projects.sort_unstable_by_key(|p| p.to_lowercase());
        projects.dedup();
        let label = if current.is_empty() { "Choose project" } else { &current };
        let color = if current.is_empty() { theme::muted() } else { theme::text() };
        let text_max = (max_width - 44.0).max(24.0);
        let words = xs(color).weight(500.0).lay(ui.painter(), label, text_max);
        let width = (words.size().x + 44.0).clamp(72.0, max_width);
        let rect = Rect::from_min_size(at, vec2(width, 24.0));
        let response = ui.interact(rect, ui.scope_id().with("idea destination"), Sense::click());
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
        let fill = if open {
            theme::popup_control_hover()
        } else {
            crate::motion::near(ui, &response, theme::popup_control(), theme::popup_control_hover())
        };
        theme::fill(ui.painter(), rect, 6.0, fill);
        theme::outline(ui.painter(), rect, 6.0, theme::popup_line());
        let sign = Rect::from_min_size(pos2(rect.left() + 6.0, rect.top() + 5.0), vec2(14.0, 14.0));
        match self.project_named(&current) {
            Some(project) => self.project_icon(ui, sign, &project),
            None => icons::LIGHTBULB.draw(ui.painter(), sign.center(), 12.0, theme::muted()),
        }
        ui.painter().galley(pos2(rect.left() + 24.0, rect.center().y - words.size().y / 2.0), words, color);
        icons::CHEVRON_DOWN.draw(ui.painter(), pos2(rect.right() - 11.0, rect.center().y), 12.0, theme::muted());
        let response =
            response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Choose project for new ideas");
        egui::Popup::menu(&response)
            .align(egui::RectAlign::BOTTOM_START)
            .frame(crate::title_menu::frame())
            .gap(4.0)
            .show(|ui| {
                ui.set_width(220.0);
                egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                    for name in projects {
                        let chosen = current == name;
                        let (row, item) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                        let lit = item.hovered() || chosen;
                        theme::row(ui.painter(), row, 8.0, lit);
                        let icon_rect = Rect::from_min_size(row.min + vec2(8.0, 6.0), vec2(16.0, 16.0));
                        match self.project_named(&name) {
                            Some(project) => self.project_icon(ui, icon_rect, &project),
                            None => icons::LIGHTBULB.draw(ui.painter(), icon_rect.center(), 14.0, theme::muted()),
                        }
                        sm(theme::text()).within(ui.painter(), row.min + vec2(30.0, 4.0), &name, row.width() - 56.0);
                        if chosen {
                            icons::CHECK.draw(
                                ui.painter(),
                                pos2(row.right() - 14.0, row.center().y),
                                14.0,
                                theme::primary(),
                            );
                        }
                        if item.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            self.idea.project = Some(name);
                            ui.close();
                        }
                    }
                });
            });
    }

    pub fn idea_window(&mut self, ui: &mut Ui) {
        if !self.idea.open {
            return;
        }
        let menu_open = egui::Popup::is_any_open(ui.ctx());
        let escape = !menu_open && ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape));
        let editing = self.editing_idea();
        if editing && escape {
            self.cancel_idea_edit();
        }
        let enter = !editing && !menu_open && ui.input_mut(take_enter).is_some();
        let (mut close, mut whole, mut change) = (escape && !editing, false, None);
        let id = egui::Id::unique("idea");
        // Below its button in the bar.
        let area = egui::Modal::default_area(id).anchor(egui::Align2::RIGHT_TOP, vec2(-8.0, IDEAS_TOP));
        let modal = egui::Modal::new(id).frame(sheet_frame(16)).area(area);
        let shown = modal.backdrop_color(crate::palette::scrim()).show(ui.ctx(), |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            let wide = room::width(ui.ctx(), 400.0);
            let most = (ui.ctx().content_rect().height() - IDEAS_TOP - 12.0).min(560.0);
            let (rect, _) = ui.allocate_exact_size(vec2(wide, 164.0), Sense::hover());
            let painter = ui.painter().clone();
            icons::LIGHTBULB.draw(&painter, rect.min + vec2(23.0, 22.0), 15.0, theme::muted());
            sm(theme::text()).weight(500.0).label(ui, rect.min + vec2(37.0, 12.0), "Ideas");
            let place = |from_right: f32| crate::bar::square(rect.right() - from_right, rect.top() + 8.0, 28.0);
            let bigger =
                crate::bar::icon_button(ui, place(68.0), "Open the full page", icons::MAXIMIZE_2, 14.0, theme::muted());
            whole = bigger.clicked();
            let cross = crate::bar::icon_control(ui, place(37.0), "Close", icons::X, 16.0, theme::muted());
            close |= cross.on_hover_text("Close (Esc)").clicked();
            let field = Rect::from_min_size(rect.min + vec2(16.0, 44.0), vec2(wide - 32.0, 64.0));
            idea_field(ui, field, &mut self.idea.text, std::mem::take(&mut self.idea.fresh));
            let bar_y = field.bottom() + 12.0;
            if self.idea.problem {
                let words = "It could not be saved. Your text is still here, so try again.";
                xs(theme::error_text()).fit(ui, pos2(field.left(), bar_y + 4.0), words, wide - 32.0);
            } else {
                xs(theme::muted()).label(ui, pos2(field.left(), bar_y + 4.0), "Save to");
                let picker_max = (wide - 32.0 - 48.0).max(72.0);
                self.idea_picker(ui, pos2(field.left() + 48.0, bar_y), picker_max);
            }
            theme::rule(&painter, rect.left(), rect.right(), rect.bottom() - 8.0, theme::border());
            let footer_height = crate::pages::IDEA_FOOTER;
            let list_height = (most - 168.0 - footer_height).max(40.0);
            let below = Rect::from_min_size(rect.left_bottom(), vec2(wide, list_height));
            ui.scope_builder(egui::UiBuilder::new().max_rect(below), |ui| {
                let list = egui::ScrollArea::vertical().id_salt("ideas").max_height(below.height());
                list.auto_shrink([false, true]).show(ui, |ui| {
                    change = self.idea_list(ui, rect.left() + 16.0, wide - 32.0, true);
                });
            });
            let (footer, _) = ui.allocate_exact_size(vec2(wide, footer_height), Sense::hover());
            if let Some(action) = self.idea_footer(ui, rect.left() + 16.0, wide - 32.0, footer.top()) {
                change = Some(action);
            }
        });
        if let Some(change) = change {
            self.change_idea(change);
        }
        if whole {
            return self.open_idea_page();
        }
        if enter && !self.idea.text.trim().is_empty() && self.idea.saving.is_none() {
            self.save_idea(false);
        }
        if close || (shown.backdrop_response.clicked() && !menu_open) {
            self.idea.open = false;
            self.composer.focus = true;
        }
    }

    /// The words stay in their field until the server has them.
    pub fn save_idea(&mut self, from_page: bool) {
        let text = match from_page {
            true => self.pages.new_idea.trim().to_owned(),
            false => self.idea.text.trim().to_owned(),
        };
        let body = json!({ "op": "idea.add", "text": text, "where": self.idea_destination() });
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
            if !from_page && !self.idea.stays && std::mem::take(&mut self.idea.open) {
                self.leave_field();
                self.composer.focus = true;
            }
        }
        // The popup shows it in its list, and the notice would lie over the field.
        if from_page || !self.idea.open {
            self.say(crate::app::SAVED);
        }
    }
}

/// Where the popup of the ideas begins, below the bar at the top.
const IDEAS_TOP: f32 = 46.0;

/// Where the menu begins, so that its first screen has room if the window is high enough.
pub fn top_of(ctx: &egui::Context) -> f32 {
    let height = ctx.content_rect().height();
    room::list_top(ctx).min(height - FIRST_SCREEN - AROUND - 12.0).max(8.0)
}

pub fn sheet_frame(radius: u8) -> egui::Frame {
    theme::frame(radius)
}

/// The field for an idea, which is the same in the box and on the page.
pub fn idea_field(ui: &mut Ui, field: Rect, text: &mut String, focus: bool) {
    theme::fill(ui.painter(), field, 8.0, theme::popup_field());
    let edit = egui::TextEdit::multiline(text)
        .id(field_id(ui, "idea"))
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .desired_rows(2)
        .font(sm(theme::text()).format().font_id);
    let edit = ui.put(field.shrink2(vec2(12.0, 8.0)), edit);
    if text.is_empty() {
        sm(theme::muted()).at(ui.painter(), field.min + vec2(12.0, 7.0), "Write down an idea");
    }
    theme::focus(ui.painter(), field, 8.0, edit.has_focus());
    if focus {
        edit.request_focus();
    }
}

/// The name of a key on a small ground. Gives where it ends.
pub fn key_cap(ui: &Ui, at: egui::Pos2, key: &str, color: Color32) -> f32 {
    let words = xs(color).weight(500.0).lay(ui.painter(), key, 80.0);
    let cap = Rect::from_min_size(at, vec2((words.size().x + 8.0).max(20.0), 18.0));
    theme::fill(ui.painter(), cap, 5.0, tint(theme::text(), 0.1));
    let color = if color == theme::popup_row_small() { color } else { theme::muted() };
    ui.painter().galley_with_override_text_color(cap.center() - words.size() / 2.0, words, color);
    cap.right()
}

/// The strip below a list that says which keys do what.
pub fn foot(ui: &Ui, rect: Rect, back: &str, enter: &str, escape: &str) {
    let painter = ui.painter();
    let top = rect.bottom() - 40.0;
    let corners = egui::CornerRadius { sw: 12, se: 12, ..egui::CornerRadius::ZERO };
    painter.rect_filled(Rect::from_min_max(pos2(rect.left(), top), rect.max), corners, tint(theme::text(), 0.02));
    theme::rule(painter, rect.left(), rect.right(), top, theme::border());
    let mut x = key_cap(ui, pos2(rect.left() + 16.0, top + 10.0), "↑", theme::text()) + 4.0;
    for (key, words) in [("↓", "Navigate"), ("Enter", enter), (back, "Back"), ("Esc", escape)] {
        if key.is_empty() || words.is_empty() {
            continue;
        }
        x = key_cap(ui, pos2(x, top + 10.0), key, theme::text()) + 4.0;
        x += sm(theme::muted()).weight(500.0).at(painter, pos2(x, top + 10.0), words) + 12.0;
    }
}

/// The word for what a thread is doing, for a list of all threads, with its color.
fn state_of(thread: &Thread) -> Option<(&'static str, Color32)> {
    Some(match thread.status() {
        // Blue is for work that goes on, white for what waits for the person: a popup has no color of a thread group.
        Status::Approval => ("Pending Approval", theme::text()),
        Status::Input => ("Awaiting Input", theme::text()),
        Status::Action => ("Needs you", theme::text()),
        Status::Request => ("Guest Request", theme::text()),
        Status::Working => ("Working", theme::info_text()),
        Status::Preparing => ("Connecting", theme::info_text()),
        Status::Waiting => ("Waiting", theme::muted()),
        Status::Checking => ("Checking", theme::muted()),
        Status::Failed | Status::Limited => ("Failed", theme::error_text()),
        Status::Stopped => ("Stopped", theme::text()),
        Status::Asks => ("Asks you", theme::text()),
        Status::Unfinished => ("Not finished", theme::text()),
        Status::Unchecked => ("Not checked", theme::text()),
        Status::Ready if thread.interaction_mode == "plan" && thread.has_actionable_proposed_plan => {
            ("Plan Ready", theme::text())
        }
        Status::Ready if thread.is_unread() => ("Completed", theme::popup_row_small()),
        Status::Ready => return None,
    })
}

/// The dark behind a sheet.
pub fn scrim() -> Color32 {
    tint(theme::ink(), if crate::look::is_dark() { 0.45 } else { 0.26 })
}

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
        assert_eq!(app.stored.tab_projects(), ["p"]);
        app.show_project(Some("q".into()));
        assert_eq!(app.stored.tab_projects(), ["p", "q"]);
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
        // Its button leaves it open for the next one, and the full page takes over what was typed.
        app.open_ideas();
        app.idea.text = "third".into();
        app.save_idea(false);
        app.idea_saved(true);
        assert_eq!((app.idea.text.as_str(), app.idea.open), ("", true));
        app.idea.text = "fourth".into();
        app.open_idea_page();
        assert_eq!((app.pages.new_idea.as_str(), app.idea.text.as_str(), app.idea.open), ("fourth", "", false));
    }

    fn names(app: &App) -> Vec<String> {
        let groups = app.found().into_iter().filter(|(_, commands)| !commands.is_empty());
        let line = |command: Command| format!("{}{}", command.text, command.strong);
        groups.flat_map(|(name, all)| [format!("# {name}")].into_iter().chain(all.into_iter().map(line))).collect()
    }

    #[test]
    fn the_first_screen_is_short_and_has_the_threads_used_last() {
        let (mut app, _wire) = crate::app::fake::window();
        for (id, at) in [("a", 3), ("b", 1), ("c", 2)] {
            let thread = app.shell.threads.get_mut(id).unwrap();
            (thread.title, thread.latest_run_id) = (format!("thread {id}"), Some("r".into()));
            (thread.latest_run_completed_at, thread.branch) = (Some(at), Some("main".into()));
        }
        app.open_palette();
        let start =
            ["# Start", "New thread in p", "New thread in...", "Open project...", "Go to file", "Search in files"];
        let here = ["# Here", "This thread...", "Show..."];
        let whole = ["# App", "Write down an idea", "Usage", "Look", "Settings", "All shortcuts..."];
        let recent = ["# Recent threads", "thread c", "thread b"];
        assert_eq!(names(&app), [&start[..], &here, &whole, &recent].concat());
        assert_eq!(app.found()[0].1[0].keys, ["Ctrl+N"]);
        // With the most entries it has room without scrolling in a window of 1000 points.
        let rows = (start.len() + here.len() + whole.len() + RECENT - 3) as f32 * 32.0;
        assert!(16.0 + 28.0 + 3.0 * 34.0 + rows <= FIRST_SCREEN);
        app.step_inside(Inside::Thread);
        let all = names(&app);
        assert_eq!(all[1..5], ["Find in thread", "Copy link", "Copy other...", "New thread on main"]);
        assert_eq!(all[5..9], ["Pin", "Move to Archive", "Mark unread", "Rename..."]);
        assert_eq!(all[9..], ["New title", "Move to project...", "Restart agent", "Delete thread..."]);
        assert!(app.found()[0].1.last().unwrap().danger);
        app.step_inside(Inside::Copy);
        assert_eq!(names(&app), ["# Copy other", "Copy thread ID", "Copy branch", "Copy path"]);
        app.step_out();
        assert_eq!(app.palette.inside, Some(Inside::Thread));
        app.step_out();
        // Without a thread there is nothing to do with one.
        app.show_draft();
        assert_eq!(names(&app)[6..8], ["# Here", "Show..."]);
    }

    #[test]
    fn typing_finds_every_action_and_each_only_once() {
        let (mut app, _wire) = crate::app::fake::window();
        app.shell.threads.get_mut("b").unwrap().title = "thread b".into();
        app.shell.threads.get_mut("b").unwrap().latest_run_id = Some("r".into());
        app.open_palette();
        for (words, first) in [
            ("delete", "Delete thread..."),
            ("pin", "Pin"),
            ("zoom", "Zoom in"),
            ("tips", "Turn tips off"),
            ("context", "Change the context window"),
            ("window", "New window"),
            ("path", "Copy path"),
            ("all shortcuts", "All shortcuts..."),
            ("copy other", "Copy other..."),
        ] {
            app.palette.text = words.into();
            assert_eq!(names(&app)[..2], ["# Actions", first], "{words}");
        }
        app.palette.text = "update".into();
        assert!(names(&app).contains(&"Update Slop Factory".to_owned()));
        for action in ACTIONS {
            app.palette.text = action.name.trim_end_matches("...").to_owned();
            let all: Vec<Run> = app.found().into_iter().flat_map(|(_, all)| all).map(|it| it.run).collect();
            assert_eq!(all.iter().filter(|run| **run == Run::Action(action.id)).count(), 1, "{}", action.name);
        }
        app.palette.text = "thread b".into();
        assert_eq!(names(&app)[..2], ["# Threads", "thread b"]);
        app.palette.text = "new thread in q".into();
        assert!(names(&app).contains(&"New thread in q".to_owned()));
        app.palette.text = "> thread b".into();
        assert!(!names(&app).contains(&"thread b".to_owned()));
    }

    #[test]
    fn all_shortcuts_has_every_action_with_its_keys() {
        let (mut app, _wire) = crate::app::fake::window();
        app.open_palette();
        app.step_inside(Inside::All);
        let all: Vec<Command> = app.found().into_iter().flat_map(|(_, all)| all).collect();
        for action in ACTIONS {
            let entry = all.iter().find(|it| it.run == Run::Action(action.id)).expect(action.id);
            assert_eq!(entry.keys, app.shortcuts.labels(action.id), "{}", action.id);
            assert_eq!(entry.why.is_some(), app.why_not(action.id).is_some());
        }
        assert_eq!(all.last().unwrap().run, Run::Action("shortcuts.open"));
        let of = |id: &'static str| all.iter().find(|it| it.run == Run::Action(id)).unwrap();
        assert_eq!(of("preview.find").why.as_deref(), Some("No page of the browser is open"));
        assert_eq!(of("terminal.split").why.as_deref(), Some("The terminal is closed"));
        for (words, id) in [("alt", ""), ("delete", "thread.delete"), ("zoom in on", "preview.zoomIn")] {
            app.palette.text = words.into();
            let found = app.found();
            assert_eq!(found.len(), 1);
            assert!(id.is_empty() || found[0].1[0].run == Run::Action(id), "{words}");
        }
    }

    #[test]
    fn what_the_menu_offers_can_be_run() {
        let ids = ACTIONS.iter().map(|action| action.id);
        // These open something outside of the window.
        for id in ids.filter(|id| !["window.new", "composer.attach", "project.folder"].contains(id)) {
            let (mut app, _wire) = crate::app::fake::window();
            crate::theme::install(&app.ctx);
            let ctx = app.ctx.clone();
            if app.why_not(id).is_some() {
                continue;
            }
            ctx.run_ui(egui::RawInput::default(), |ui| assert!(app.run_command(ui, id), "{id}")).textures_delta.clear();
        }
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
        app.step_inside(Inside::Thread);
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
