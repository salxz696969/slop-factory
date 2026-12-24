//! The state of the window, and what connects its parts to the server.

use crate::actions::{Question, Renaming};
use crate::attach::{Attached, Attachments};
use crate::branches::Branches;
use crate::client::{self, Client, Event};
use crate::composer::Composer;
use crate::dialogs::{Find, NewProject};
use crate::inside::Inside;
use crate::log::{Area, Log};
use crate::menu::{Menu, Runs};
use crate::model::{Conversation, Shell, Thread};
use crate::pages::{Pages, Sheet};
use crate::palette::{IdeaBox, Palette};
use crate::pictures::Pictures;
use crate::project_icons::Picker;
use crate::replies::Rewind;
use crate::search::Search;
use crate::shortcuts::Shortcuts;
use crate::status::Status;
use crate::stored::Stored;
use crate::terminal::Terminals;
use crate::timeline::Timeline;
use crate::viewers::{self, Viewers};
use crate::{Options, Server, clock, text_size, theme};
use eframe::egui::{self, Rect, Ui, pos2};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::mpsc;

pub const BAR: f32 = 46.0;
pub const SIDEBAR: f32 = 256.0;
pub const HEADER: f32 = 52.0;
pub const FOOTER: f32 = 34.0;

/// What an answer of the server is about.
pub enum Topic {
    Shell,
    Config,
    Laptop,
    Host,
    Thread(String),
    /// One entry of the open thread with all that it holds.
    Item(String),
    /// The terminals the server has, of all threads.
    TerminalList,
    OpenTerminal(String, String),
    Terminal(String, String),
    /// The entries of a folder, by its path in the project.
    Folder(String),
    Found(String),
    File(String),
    Picture(String),
    ProjectIcon(String),
    Pdf(String),
    /// Changes, with the number of the question.
    Changes(u64),
    Commits,
    /// The branches of a folder.
    Branches(String),
    /// The folder that was to get another branch.
    SwitchedBranch(String),
    /// The folders inside a path, for a new project.
    Folders(String),
    NewProject(String),
    /// Costs and tokens: the number of the question, its days and their names, and whether to ask again.
    Spend {
        asked: u64,
        days: u16,
        periods: Vec<String>,
        again: bool,
    },
    /// Nobody needs to know how this ended.
    Quiet,
    /// A new thread, with the text of its first message.
    /// A copy of the open thread, with its id.
    Forked(String),
    /// A message under way: the draft it came from, its text and its files, to put back.
    Sent {
        draft: String,
        text: String,
        files: Vec<Attached>,
        launch: bool,
        /// The thread that it starts does not come to the screen.
        stays: bool,
        /// The reply it answers.
        reply: Option<Value>,
    },
    /// The thread went back to before this message, whose text and files return to the box.
    Rewound {
        thread: String,
        text: String,
        files: Vec<Value>,
        records: Vec<Value>,
    },
    /// Messages with these words, in all threads or in those of the open project.
    Search {
        query: String,
        everywhere: bool,
    },
    /// A file that the person changed.
    Saved(String),
    /// A new side chat of the thread `parent`, with what to say there.
    Side {
        id: String,
        parent: String,
        text: String,
    },
    /// A file of an earlier message, for this draft and with this name.
    Restore(String, String),
    /// Files whose name fits what follows the `@`.
    Mention(String),
    /// Where a file of the message box goes.
    Upload(String),
    /// Something the person did. A failure must be said.
    Action(&'static str),
}

/// The part of the server's configuration that the screens use.
#[derive(Default)]
pub struct Config {
    pub providers: Vec<Value>,
    pub settings: Value,
    /// The home folder of the computer the server runs on.
    pub home: String,
    /// The id of the server, which links to its threads carry.
    pub environment: String,
}

impl Config {
    pub fn provider(&self, instance: &str) -> Option<&Value> {
        self.providers.iter().find(|provider| provider["instanceId"] == instance)
    }

    pub fn account_name(&self, instance: &str) -> String {
        let name = self.provider(instance).and_then(|provider| provider["displayName"].as_str());
        name.unwrap_or(instance).to_owned()
    }
}

/// How full and busy the computer is.
#[derive(Default, Clone, Copy)]
pub struct Host {
    pub free: f64,
    pub total: f64,
    pub cpu: Option<f64>,
}

/// The way back through the threads, as in a browser.
#[derive(Default)]
pub struct Visited {
    threads: Vec<String>,
    place: usize,
}

impl Visited {
    fn add(&mut self, thread: &str) {
        if self.threads.get(self.place).is_some_and(|known| known == thread) {
            return;
        }
        self.threads.truncate(self.place + 1);
        self.threads.push(thread.to_owned());
        if self.threads.len() > 100 {
            self.threads.remove(0);
        }
        self.place = self.threads.len() - 1;
    }

    /// The next thread that way which is still there.
    pub fn step(&mut self, back: bool, there: impl Fn(&str) -> bool) -> Option<String> {
        let mut place = self.place;
        loop {
            place = if back { place.checked_sub(1)? } else { place + 1 };
            let thread = self.threads.get(place)?;
            if there(thread) {
                self.place = place;
                return Some(thread.clone());
            }
        }
    }
}

pub enum Page {
    /// The server inside this program is not ready yet.
    Starting(Option<String>),
    /// Nothing is known yet, or the person must sign in.
    SignIn {
        link: String,
        problem: Option<String>,
        answer: Option<mpsc::Receiver<Result<String, String>>>,
    },
    Main,
}

pub struct App {
    pub ctx: egui::Context,
    pub address: String,
    pub page: Page,
    pub client: Option<Client>,
    /// The server inside this program. It ends when this is dropped.
    inside: Option<Inside>,
    /// The link of the server inside, for when the window has no session with it.
    own_link: Option<String>,
    pub connected: bool,
    started: bool,
    topics: HashMap<u64, Topic>,
    pub shell: Shell,
    pub config: Config,
    pub host: Host,
    host_asked: i64,
    /// The project of the tab "My laptop".
    pub laptop: Option<String>,
    /// The open thread, with the stream it comes from.
    pub open: Option<String>,
    stream: Option<u64>,
    pub conversation: Conversation,
    pub timeline: Timeline,
    pub composer: Composer,
    pub all_done: bool,
    /// What the message box took of the height in the last picture.
    pub room: f32,
    pub terminals: Terminals,
    /// Thread and number of each terminal the server has.
    pub known_terminals: Vec<(String, String)>,
    /// The number the next thread of each project will have.
    pub next_threads: HashMap<String, String>,
    pub viewers: Viewers,
    /// The views of threads that are not on screen.
    other_viewers: HashMap<String, Viewers>,
    pub pictures: Pictures,
    /// The icons that projects have among their files.
    pub favicons: Pictures,
    pub icon_picker: Option<Picker>,
    pub attachments: Attachments,
    pub menu: Menu,
    pub branches: Branches,
    pub runs: Runs,
    /// The picture shown over the window, and whether it is one of the message box.
    pub enlarged: Option<(String, bool)>,
    /// An earlier message to go back to, once the person said yes.
    pub rewind: Option<Rewind>,
    pub search: Search,
    /// Windows to open next to this one, each for a project or for one that is chosen there.
    pub wanted_windows: Vec<Option<String>>,
    /// This window does not know yet which project it is for.
    pub choosing: bool,
    /// The person closed this window.
    pub closed: bool,
    /// This is not the first window, so the program neither starts nor ends with it.
    pub is_guest: bool,
    /// This state draws only a side chat inside the window of another one.
    pub is_side: bool,
    /// The side chats that are open, by their threads.
    pub sides: HashMap<String, Box<App>>,
    pub sheet: Option<Sheet>,
    pub pages: Pages,
    pub palette: Palette,
    pub idea: IdeaBox,
    pub find: Option<Find>,
    pub new_project: Option<NewProject>,
    pub log: Log,
    pub area: Area,
    pub renaming: Option<Renaming>,
    pub question: Option<Question>,
    pub notice: Option<(String, i64)>,
    pub stored: Stored,
    /// The threads that were on screen, and which of them is.
    pub visited: Visited,
    pub shortcuts: Shortcuts,
    /// Threads that go to Archive as soon as they have stopped, and since when.
    pub stopping: Vec<(String, i64)>,
    /// When the person did something last.
    used: i64,
    /// What a measuring program may know, if one was announced.
    pub status: Status,
    /// The text size that the window has now, unless a fixed one was given.
    text_scale: Option<f32>,
    scale_asked: i64,
    pub now: i64,
}

impl App {
    pub fn new(ctx: &egui::Context, options: Options, status: Status) -> Self {
        theme::install(ctx);
        let stored = Stored::read(&options.state_dir);
        let server = match &options.server {
            Server::Inside { .. } => String::new(),
            Server::At(server) => server.clone(),
        };
        let mut app = App::with(ctx, stored, server);
        app.status = status;
        app.text_scale = options.text_scale.is_none().then(text_size::scale);
        if let Server::Inside { data_dir, port } = options.server {
            let wake = ctx.clone();
            app.inside = Some(Inside::start(data_dir, port, move || wake.request_repaint()));
            app.page = Page::Starting(None);
        }
        app
    }

    /// A window for the server at this address, or at none yet.
    pub fn with(ctx: &egui::Context, stored: Stored, server: String) -> Self {
        let address = client::read_link(&server).map_or(server.clone(), |(address, _)| address);
        let mut app = App {
            ctx: ctx.clone(),
            address,
            page: Page::SignIn { link: server, problem: None, answer: None },
            client: None,
            inside: None,
            own_link: None,
            connected: false,
            started: false,
            topics: HashMap::new(),
            shell: Shell::default(),
            config: Config::default(),
            host: Host::default(),
            host_asked: 0,
            laptop: None,
            open: None,
            stream: None,
            conversation: Conversation::default(),
            timeline: Timeline::default(),
            composer: Composer::default(),
            all_done: false,
            room: 136.0,
            terminals: Terminals::default(),
            known_terminals: Vec::new(),
            next_threads: HashMap::new(),
            viewers: Viewers::default(),
            other_viewers: HashMap::new(),
            pictures: Pictures::default(),
            favicons: Pictures::default(),
            icon_picker: None,
            attachments: Attachments::default(),
            menu: Menu::default(),
            branches: Branches::default(),
            runs: Runs::default(),
            enlarged: None,
            rewind: None,
            search: Search::default(),
            wanted_windows: Vec::new(),
            choosing: false,
            closed: false,
            is_guest: false,
            is_side: false,
            sides: HashMap::new(),
            sheet: None,
            pages: Pages::default(),
            palette: Palette::default(),
            idea: IdeaBox::default(),
            find: None,
            new_project: None,
            log: Log::default(),
            area: Area::default(),
            renaming: None,
            question: None,
            notice: None,
            stored,
            visited: Visited::default(),
            shortcuts: Shortcuts::default(),
            stopping: Vec::new(),
            used: clock::now(),
            status: Status::default(),
            text_scale: None,
            scale_asked: 0,
            now: clock::now(),
        };
        app.composer.focus = true;
        let with_code = matches!(&app.page, Page::SignIn { link, .. } if client::read_link(link).is_some());
        if with_code {
            app.sign_in();
        } else if let Some(cookie) = app.stored.sessions.get(&app.address).cloned() {
            app.connect(cookie);
        } else if let Page::SignIn { link, .. } = &mut app.page {
            link.clear();
        }
        app
    }

    fn connect(&mut self, cookie: String) {
        let ctx = self.ctx.clone();
        self.client = Some(Client::start(&self.address, cookie, move || ctx.request_repaint()));
        self.page = Page::Main;
    }

    fn sign_in(&mut self) {
        let Page::SignIn { link, problem, answer } = &mut self.page else { return };
        let Some((address, code)) = client::read_link(link) else {
            *problem = Some("Paste the whole pairing link, such as http://127.0.0.1:13773/pair#token=…".into());
            return;
        };
        let (send, receive) = mpsc::channel();
        (*problem, *answer) = (None, Some(receive));
        self.address.clone_from(&address);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(client::sign_in(&address, &code));
            ctx.request_repaint();
        });
    }

    /// What the server inside this program says while it starts, or when it fails.
    fn hear_inside(&mut self) {
        match self.inside.as_ref().and_then(|inside| inside.news.try_recv().ok()) {
            Some(Ok(link)) => {
                self.address = client::read_link(&link).map(|(address, _)| address).unwrap_or_default();
                self.own_link = Some(link);
                match self.stored.sessions.get(&self.address).cloned() {
                    Some(cookie) => self.connect(cookie),
                    None => {
                        self.sign_in_inside();
                    }
                }
            }
            Some(Err(problem)) => {
                self.client = None;
                self.page = Page::Starting(Some(problem));
            }
            None => {}
        }
    }

    /// Each link works once, so a second refusal is shown instead of tried again.
    fn sign_in_inside(&mut self) -> bool {
        let Some(link) = self.own_link.take() else { return false };
        self.page = Page::SignIn { link, problem: None, answer: None };
        self.sign_in();
        true
    }

    pub fn ask(&mut self, tag: &'static str, payload: Value, topic: Topic) -> Option<u64> {
        let id = self.client.as_ref()?.request(tag, payload);
        self.topics.insert(id, topic);
        Some(id)
    }

    /// Changes something about a thread. The server answers with an event that all windows get.
    pub fn command(&mut self, what: &'static str, mut command: Value) {
        command["commandId"] = new_id().into();
        self.ask("orchestration.dispatchCommand", command, Topic::Action(what));
    }

    pub fn say(&mut self, notice: impl Into<String>) {
        self.notice = Some((notice.into(), self.now));
    }

    pub fn listen(&mut self) {
        while let Some(event) = self.client.as_ref().and_then(|client| client.events.try_recv().ok()) {
            match event {
                Event::Up => self.start(),
                Event::Down => self.connected = false,
                Event::SignedOut => {
                    self.client = None;
                    self.connected = false;
                    self.stored.sessions.remove(&self.address);
                    if self.sign_in_inside() {
                        continue;
                    }
                    let problem = Some("You are signed out. Make a new pairing link and paste it here.".into());
                    self.page = Page::SignIn { link: String::new(), problem, answer: None };
                }
                Event::Values(id, values) => self.hear(id, values),
                Event::Done(id, outcome) => self.finish(id, outcome),
            }
        }
    }

    /// A new connection knows nothing of the old one, so everything is asked for again.
    fn start(&mut self) {
        self.connected = true;
        if !std::mem::replace(&mut self.started, true) && !self.is_guest && !self.is_side {
            self.log(json!({ "type": "app", "state": "opened" }));
        }
        self.topics.clear();
        self.favicons.clear();
        self.stream = None;
        self.ask("orchestration.subscribeShell", json!({}), Topic::Shell);
        self.ask("subscribeServerConfig", json!({}), Topic::Config);
        self.ask("projects.ensureScratch", json!({}), Topic::Laptop);
        self.ask("subscribeTerminalMetadata", json!({}), Topic::TerminalList);
        self.host_asked = 0;
        self.follow();
        if self.terminals.shown {
            self.reopen_terminals();
        }
    }

    /// Ends the streams that are about something the screen does not show any more.
    pub fn stop_topics(&mut self, matches: impl Fn(&Topic) -> bool) {
        let ended: Vec<u64> = self.topics.iter().filter(|(_, topic)| matches(topic)).map(|(id, _)| *id).collect();
        for id in ended {
            self.topics.remove(&id);
            if let Some(client) = &self.client {
                client.cancel(id);
            }
        }
    }

    fn list_terminals(&mut self, value: &Value) {
        let of = |it: &Value| {
            let part = |name: &str| it[name].as_str().unwrap_or_default().to_owned();
            (part("threadId"), part("terminalId"))
        };
        match value["type"].as_str() {
            Some("snapshot") => {
                self.known_terminals = value["terminals"].as_array().into_iter().flatten().map(of).collect();
            }
            Some("upsert") => {
                let one = of(&value["terminal"]);
                if !self.known_terminals.contains(&one) {
                    self.known_terminals.push(one);
                }
            }
            Some("remove") => self.known_terminals.retain(|known| *known != of(value)),
            _ => {}
        }
    }

    fn follow(&mut self) {
        if let (Some(old), Some(client)) = (self.stream.take(), &self.client) {
            client.cancel(old);
            self.topics.remove(&old);
        }
        if let Some(thread) = self.open.clone() {
            let payload = json!({ "threadId": thread, "acceptBoundedSnapshot": true, "acceptTextDeltas": true });
            self.stream = self.ask("orchestration.subscribeThread", payload, Topic::Thread(thread));
        }
    }

    fn hear(&mut self, id: u64, values: Vec<Value>) {
        match self.topics.get(&id) {
            Some(Topic::Shell) => {
                values.into_iter().for_each(|value| self.shell.apply(value));
                self.settle_tabs();
            }
            Some(Topic::TerminalList) => values.iter().for_each(|value| self.list_terminals(value)),
            Some(Topic::Terminal(owner, terminal)) => {
                let (owner, terminal) = (owner.clone(), terminal.clone());
                self.hear_terminal(&owner, &terminal, &values);
            }
            Some(Topic::Config) => values.into_iter().for_each(|value| self.configure(value)),
            Some(Topic::Thread(thread)) if Some(thread) == self.open.as_ref() => {
                let worked = self.conversation.live_run().is_some() || !self.conversation.loaded;
                let fits = values.into_iter().all(|value| self.conversation.apply(value).is_ok());
                if !fits {
                    self.follow();
                } else if worked && self.conversation.loaded && self.conversation.live_run().is_none() {
                    self.refresh_views();
                }
            }
            _ => {}
        }
    }

    fn configure(&mut self, mut value: Value) {
        match value["type"].as_str() {
            Some("snapshot" | "compactSnapshot") => {
                let config = &mut value["config"];
                self.config.settings = config["settings"].take();
                self.shortcuts.learn(&config["keybindings"]);
                let environment = config["environment"]["environmentId"].as_str().unwrap_or_default();
                self.config.environment = environment.to_owned();
                self.config.home = config["homeDirectory"].as_str().unwrap_or_default().to_owned();
                if let Value::Array(providers) = config["providers"].take() {
                    self.config.providers = providers;
                }
            }
            Some("settingsUpdated") => self.config.settings = value["payload"]["settings"].take(),
            Some("keybindingsUpdated") => self.shortcuts.learn(&value["payload"]["keybindings"]),
            Some("providerStatuses" | "providersUpdated") => {
                if let Value::Array(providers) = value["payload"]["providers"].take() {
                    self.config.providers = providers;
                }
            }
            _ => {}
        }
    }

    fn finish(&mut self, id: u64, outcome: Result<Value, String>) {
        match (self.topics.remove(&id), outcome) {
            (Some(Topic::Laptop), Ok(answer)) => {
                self.laptop = answer["projectId"].as_str().map(str::to_owned);
                self.settle_tabs();
            }
            (Some(Topic::Host), Ok(answer)) => {
                self.host = Host {
                    free: answer["availableMemoryBytes"].as_f64().unwrap_or(0.0),
                    total: answer["totalMemoryBytes"].as_f64().unwrap_or(0.0),
                    cpu: answer["cpuUtilization"].as_f64(),
                };
            }
            (Some(Topic::Item(item)), outcome) => {
                self.timeline.outputs.insert(item, Some(outcome.unwrap_or_else(Value::String)));
            }
            (Some(Topic::OpenTerminal(owner, id)), outcome) => self.attach_terminal(owner, id, outcome),
            (Some(Topic::Folder(path)), outcome) => self.hear_folder(path, outcome),
            (Some(Topic::Found(query)), outcome) => self.hear_found(&query, outcome),
            (Some(Topic::File(path)), outcome) => self.hear_file(path, outcome),
            (Some(Topic::ProjectIcon(key)), outcome) => self.hear_project_icon(key, outcome),
            (Some(Topic::Picture(key)), outcome) => self.hear_picture(key, outcome),
            (Some(Topic::Pdf(path)), outcome) => self.hear_pdf(path, outcome),
            (Some(Topic::Changes(asked)), outcome) => self.hear_changes(asked, outcome),
            (Some(Topic::Spend { asked, days, periods, again }), outcome) => {
                self.hear_spend(asked, days, periods, again, outcome);
            }
            (Some(Topic::Commits), outcome) => self.hear_commits(outcome),
            (Some(Topic::Branches(folder)), outcome) => self.hear_branches(&folder, outcome),
            (Some(Topic::SwitchedBranch(folder)), outcome) => self.hear_switched_branch(&folder, outcome),
            (Some(Topic::Folders(path)), outcome) => self.hear_folders(&path, outcome),
            (Some(Topic::NewProject(id)), outcome) => match outcome {
                Ok(_) => self.show_project(Some(id)),
                Err(problem) => self.say(format!("The project was not added. {problem}")),
            },
            (Some(Topic::Sent { draft, text, files, launch, stays, reply }), outcome) => {
                if let (Some(reply), true) = (reply, outcome.is_err()) {
                    self.stored.replies.entry(draft.clone()).or_insert(reply);
                }
                self.message_sent(&draft, text, files, launch, stays, outcome);
            }
            (Some(Topic::Rewound { thread, text, files, records }), outcome) => match outcome {
                Ok(_) => self.rewound(&thread, &text, files, records),
                Err(problem) => self.say(format!("The thread did not go back. {problem}")),
            },
            (Some(Topic::Search { query, everywhere }), outcome) => self.hear_search(query, everywhere, outcome),
            (Some(Topic::Saved(path)), outcome) => self.file_saved(&path, outcome),
            (Some(Topic::Side { id, parent, text }), outcome) => match outcome {
                Ok(_) => self.side_started(&id, &parent, &text),
                Err(problem) => self.say(format!("The side chat did not start. {problem}")),
            },
            (Some(Topic::Restore(draft, name)), outcome) => self.hear_restore(&draft, name, outcome),
            (Some(Topic::Mention(query)), outcome) => self.hear_mention(&query, outcome),
            (Some(Topic::Forked(id)), outcome) => match outcome {
                Ok(_) => self.show_thread(&id),
                Err(problem) => self.say(format!("The thread was not forked. {problem}")),
            },
            (Some(Topic::Upload(key)), outcome) => self.hear_upload(&key, outcome),
            (Some(Topic::Action(what)), Err(problem)) => self.say(format!("{what}. {problem}")),
            (Some(Topic::Thread(_)), Err(problem)) if self.connected => {
                self.stream = None;
                self.say(problem);
            }
            _ => {}
        }
    }

    /// Tabs of projects that are gone close, and the first list opens what was open last time.
    fn settle_tabs(&mut self) {
        if !self.shell.loaded {
            return;
        }
        if !std::mem::replace(&mut self.stored.started, true) && self.stored.tabs.is_empty() {
            self.stored.tabs = self.shell.recent_projects();
        }
        let laptop = self.laptop.clone();
        let known = |id: &String| self.shell.project(id).is_some() && Some(id) != laptop.as_ref();
        self.stored.tabs.retain(known);
        let tabs = &self.stored.tabs;
        if self.stored.active.as_ref().is_some_and(|active| !tabs.contains(active)) {
            self.stored.active = None;
        }
        if self.open.is_none()
            && let Some(project) = self.project_id()
            && let Some(thread) = self.stored.open.get(&project).cloned()
            && self.shell.threads.contains_key(&thread)
        {
            self.show_thread(&thread);
        }
    }

    /// The project on screen: that of the active tab, or the laptop's.
    pub fn project_id(&self) -> Option<String> {
        self.stored.active.clone().or_else(|| self.laptop.clone())
    }

    pub fn show_project(&mut self, project: Option<String>) {
        if let Some(project) = &project
            && !self.stored.tabs.contains(project)
        {
            self.stored.tabs.push(project.clone());
        }
        self.stored.active = project;
        self.choosing = false;
        self.all_done = false;
        let thread = self.project_id().and_then(|project| self.stored.open.get(&project).cloned());
        match thread.filter(|thread| self.shell.threads.contains_key(thread)) {
            Some(thread) => self.show_thread(&thread),
            None => self.show_draft(),
        }
    }

    /// Opens a thread wherever it is, with the tab of its project.
    pub fn go_to_thread(&mut self, id: &str) {
        let project = self.shell.threads.get(id).map(|thread| thread.project_id.clone());
        if let Some(project) = project.filter(|project| Some(project) != self.project_id().as_ref()) {
            let laptop = self.is_laptop(&project);
            // The tab opens at this thread, and not at the one it showed last.
            self.stored.open.insert(project.clone(), id.to_owned());
            self.show_project((!laptop).then_some(project));
        }
        self.show_thread(id);
    }

    pub fn show_thread(&mut self, id: &str) {
        self.choosing = false;
        if self.open.as_deref() == Some(id) {
            return;
        }
        self.visited.add(id);
        self.put_views_away(Some(id));
        self.open = Some(id.to_owned());
        self.conversation = Conversation::default();
        self.timeline = Timeline::default();
        self.find = None;
        self.composer.focus = true;
        if let Some(thread) = self.shell.threads.get(id) {
            self.stored.open.insert(thread.project_id.clone(), id.to_owned());
        }
        self.follow();
        self.leave_terminals();
        self.visit();
    }

    /// Each thread has views of its own, as in the web app. The pictures are loaded again.
    fn put_views_away(&mut self, next: Option<&str>) {
        let stored = |next: &str| {
            let (tabs, active) = self.stored.views.get(next).cloned()?;
            Some(Viewers::with(tabs, active))
        };
        let views = next.and_then(|next| self.other_viewers.remove(next).or_else(|| stored(next))).unwrap_or_default();
        let old = std::mem::replace(&mut self.viewers, views);
        if let Some(open) = self.open.clone().filter(|_| old.shown()) {
            self.other_viewers.insert(open, old);
        }
        self.pictures.clear();
    }

    /// Writes down what the next start brings back, at most once a second.
    fn remember(&mut self, ui: &Ui) {
        if let Some(open) = &self.open {
            if self.viewers.shown() {
                self.stored.views.insert(open.clone(), (self.viewers.tabs.clone(), self.viewers.active));
            } else {
                self.stored.views.remove(open);
            }
        }
        if self.shell.loaded {
            self.stored.views.retain(|thread, _| self.shell.threads.contains_key(thread));
        }
        let (size, full) = ui.input(|input| {
            let window = input.viewport();
            (window.inner_rect.map(|rect| rect.size()), window.maximized.unwrap_or(false))
        });
        let before = self.stored.window.map(|(size, _)| size);
        // The size that a maximized window goes back to stays as it was.
        if let Some(size) = size.map(|size| [size.x.round(), size.y.round()]) {
            self.stored.window = Some((before.filter(|_| full).unwrap_or(size), full));
        }
        let wait = 1000 - (self.now - self.stored.saved_at);
        if wait > 0 {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(wait.unsigned_abs()));
        } else if self.stored.save() {
            self.stored.saved_at = self.now;
        }
    }

    /// The page for a new thread.
    pub fn show_draft(&mut self) {
        self.choosing = false;
        self.put_views_away(None);
        self.open = None;
        self.conversation = Conversation::default();
        self.timeline = Timeline::default();
        self.find = None;
        self.composer.focus = true;
        if let Some(project) = self.project_id() {
            self.stored.open.remove(&project);
        }
        self.follow();
        self.leave_terminals();
    }

    /// Tells the server that the person has seen the open thread up to its last reply.
    fn visit(&mut self) {
        let Some(thread) = self.open_thread() else { return };
        let Some(done) = thread.latest_run_completed_at.filter(|_| thread.is_unread()) else { return };
        let id = thread.id.clone();
        let seen = chrono::DateTime::from_timestamp_millis(done).unwrap_or_default();
        let seen = seen.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        if let Some(thread) = self.shell.threads.get_mut(&id) {
            thread.last_visited_at = Some(done);
        }
        let visit = json!({ "type": "thread.visit", "threadId": id, "visitedAt": seen, "opened": true });
        self.command("The thread was not marked as read", visit);
    }

    /// Asks for the output of a tool, which the server leaves out of the conversation.
    pub fn ask_for_item(&mut self, item: &str) {
        let Some(thread) = self.open.clone() else { return };
        let payload = json!({ "threadId": thread, "itemId": item });
        self.ask("orchestration.getTurnItem", payload, Topic::Item(item.to_owned()));
    }

    pub fn open_thread(&self) -> Option<&Thread> {
        self.shell.threads.get(self.open.as_ref()?)
    }

    /// Windows may get another text size while the window is open. The zoom of the person stays.
    fn keep_text_size(&mut self) {
        if self.now - self.scale_asked < 5_000 {
            return;
        }
        self.scale_asked = self.now;
        if let Some(old) = self.text_scale {
            let new = text_size::scale();
            if new != old {
                self.ctx.set_zoom_factor(self.ctx.zoom_factor() * new / old);
                self.text_scale = Some(new);
            }
        }
    }

    /// Tells the measuring program what the last picture showed, and does what it asked for.
    fn tell_status(&mut self) {
        let cookie = self.stored.sessions.get(&self.address);
        let Some(wanted) = self.status.begin(&self.ctx, self.open.as_deref(), cookie) else { return };
        if self.shell.threads.contains_key(wanted) {
            self.go_to_thread(wanted);
        }
    }

    pub fn keep_time(&mut self) {
        self.now = clock::now();
        if self.connected && self.now - self.host_asked > 5_000 {
            self.host_asked = self.now;
            self.ask("server.getHostResources", json!({}), Topic::Host);
        }
        if self.notice.as_ref().is_some_and(|(_, since)| self.now - since > 8_000) {
            self.notice = None;
        }
        // Counters of running threads move each second; the rest can wait for the next look at the computer.
        let counts = self.shell.threads.values().any(Thread::is_running);
        let wait = if counts { 1_000 - self.now.rem_euclid(1_000) } else { 5_000 };
        self.ctx.request_repaint_after(std::time::Duration::from_millis(wait as u64));
        let focused = self.ctx.input(|input| input.focused);
        if focused && self.open_thread().is_some_and(Thread::is_unread) {
            self.visit();
        }
    }

    /// The edge between a view and the chat can be moved.
    fn chat_edge(&mut self, ui: &mut Ui, chat: Rect) {
        let edge = Rect::from_min_max(chat.min - egui::vec2(3.0, 0.0), pos2(chat.left() + 3.0, chat.bottom()));
        let edge = ui.interact(edge, ui.scope_id().with("chat edge"), egui::Sense::drag());
        if edge.dragged() {
            self.stored.chat_width = Some((chat.width() - edge.drag_delta().x).clamp(280.0, 1200.0));
        }
        edge.on_hover_and_drag_cursor(egui::CursorIcon::ResizeHorizontal);
    }

    /// What went wrong, in the lower middle for some seconds.
    pub fn show_notice(&mut self, ui: &mut Ui, area: Rect) {
        let words = match &self.notice {
            Some((words, _)) => words.clone(),
            None if !self.connected => "Connecting to the server…".into(),
            None => return,
        };
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("notice")));
        let text = theme::sm(theme::TEXT).wrap(&painter, &words, 420.0);
        let size = text.size() + egui::vec2(32.0, 20.0);
        let rect = Rect::from_min_size(pos2(area.right() - size.x - 16.0, area.top() + 8.0), size);
        theme::fill(&painter, rect, 12.0, theme::CONTROL);
        theme::outline(&painter, rect, 12.0, theme::INPUT);
        painter.galley(rect.min + egui::vec2(16.0, 10.0), text, theme::TEXT);
    }

    fn sign_in_page(&mut self, ui: &mut Ui) {
        if let Page::SignIn { problem, answer, .. } = &mut self.page
            && let Some(outcome) = answer.as_ref().and_then(|answer| answer.try_recv().ok())
        {
            *answer = None;
            match outcome {
                Ok(cookie) => {
                    self.stored.sessions.insert(self.address.clone(), cookie.clone());
                    self.connect(cookie);
                    return;
                }
                Err(text) => *problem = Some(text),
            }
        }
        let area = ui.max_rect();
        let left = area.center().x - 200.0;
        let top = area.center().y - 90.0;
        let painter = ui.painter().clone();
        theme::sm(theme::TEXT).size(24.0, 32.0).at(&painter, pos2(left, top), "Connect to Slop Factory");
        let hint = "Start the server and paste the pairing link that it prints.";
        theme::sm(theme::MUTED).at(&painter, pos2(left, top + 40.0), hint);
        let mut go = false;
        if let Page::SignIn { link, problem, answer } = &mut self.page {
            let field = Rect::from_min_size(pos2(left, top + 76.0), egui::vec2(400.0, 36.0));
            theme::fill(&painter, field, 8.0, theme::CONTROL);
            theme::outline(&painter, field, 8.0, theme::INPUT);
            let edit = egui::TextEdit::singleline(link)
                .frame(egui::Frame::NONE)
                .hint_text("http://127.0.0.1:13773/pair#token=…");
            let typed = ui.put(field.shrink2(egui::vec2(10.0, 8.0)), edit);
            if ui.memory(|memory| memory.focused().is_none()) && !typed.lost_focus() {
                typed.request_focus();
            }
            go = typed.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            if answer.is_some() {
                theme::sm(theme::MUTED).at(&painter, pos2(left, top + 124.0), "Connecting…");
            } else if let Some(problem) = problem {
                let text = theme::sm(theme::ERROR_TEXT).wrap(&painter, problem, 400.0);
                painter.galley(pos2(left, top + 124.0), text, theme::ERROR_TEXT);
            }
        }
        if go {
            self.sign_in();
        }
    }
}

impl App {
    /// The other window takes this place, and this one goes there. What the program has once stays.
    pub fn change_places(&mut self, other: &mut App) {
        std::mem::swap(self, other);
        std::mem::swap(&mut self.inside, &mut other.inside);
        std::mem::swap(&mut self.own_link, &mut other.own_link);
        std::mem::swap(&mut self.status, &mut other.status);
        std::mem::swap(&mut self.is_guest, &mut other.is_guest);
        std::mem::swap(&mut self.text_scale, &mut other.text_scale);
        self.stored.take_place_of(&other.stored);
    }

    /// The window closes, or the whole program ends.
    pub fn leave(&mut self) {
        self.close_log();
        self.stored.save();
        self.client = None;
        // The server inside ends its agents and terminals before the program does.
        self.inside = None;
    }

    pub fn window(&mut self, ui: &mut Ui) {
        self.tell_status();
        self.hear_inside();
        self.listen();
        self.keep_time();
        self.keep_text_size();
        self.hear_activity();
        self.settle_stopped();
        let did = |event: &egui::Event| !matches!(event, egui::Event::WindowFocused(_) | egui::Event::PointerGone);
        let active = ui.input(|input| input.focused && input.events.iter().any(did));
        self.keep_log(active);
        if active {
            self.used = self.now;
        }
        // Each blink draws the whole window, so it ends when nobody types for a while.
        ui.style_mut().visuals.text_cursor.blink = self.now - self.used < 10_000;
        let area = ui.max_rect();
        theme::fill(ui.painter(), area, 0.0, theme::CANVAS);
        if let Page::Starting(problem) = &self.page {
            let (words, color) = match problem {
                Some(problem) => (format!("The server could not start. {problem}"), theme::ERROR_TEXT),
                None => ("Starting…".to_owned(), theme::MUTED),
            };
            let text = theme::sm(color).wrap(ui.painter(), &words, 520.0);
            ui.painter().galley(area.center() - text.size() / 2.0, text, color);
            return;
        }
        if matches!(self.page, Page::SignIn { .. }) {
            self.sign_in_page(ui);
            self.stored.save();
            return;
        }
        self.terminal_keys(ui);
        self.keys(ui);
        let side = if self.stored.sidebar_hidden { 0.0 } else { SIDEBAR };
        let (top, rest) = area.split_top_bottom_at_y(area.top() + BAR);
        let (left, main) = rest.split_left_right_at_x(area.left() + side);
        let (middle, bottom) = main.split_top_bottom_at_y(main.bottom() - FOOTER);
        let strip =
            if self.terminals.shown { self.terminals.height.min(middle.height() - 200.0).max(60.0) } else { 0.0 };
        let (middle, strip) = middle.split_top_bottom_at_y(middle.bottom() - strip);
        let chat = if self.viewers.shown() {
            let most = middle.width() - 260.0;
            let width =
                if self.viewers.full { 0.0 } else { self.stored.chat_width.unwrap_or(420.0).min(most).max(280.0) };
            middle.split_left_right_at_x(middle.right() - width).1
        } else {
            middle
        };
        let views = middle.with_max_x(chat.left());
        let (header, content) = chat.split_top_bottom_at_y(middle.top() + HEADER);
        self.pictures.take_loaded(ui.ctx());
        self.want_project_icons();
        self.take_files(ui);
        self.take_commands();
        self.project_bar(ui, top);
        if side > 0.0 {
            self.sidebar(ui, left);
        }
        if self.viewers.shown() {
            self.view_panel(ui, views);
        }
        if self.choosing {
            self.choose_project(ui, chat);
        } else if chat.width() > 0.0 {
            self.header(ui, header);
            let box_top = content.bottom() - self.room;
            if self.open.is_some() {
                self.timeline(ui, content.with_max_y(box_top));
            }
            self.room = self.composer(ui, content);
            if self.open.is_some() {
                self.turn_map(ui, chat);
            }
            if self.viewers.shown() {
                viewers::border(ui, chat);
                self.chat_edge(ui, chat);
            }
        }
        self.footer(ui, bottom);
        if let Some(at) = ui.input(|input| input.pointer.press_origin().filter(|_| input.pointer.any_pressed())) {
            if self.terminals.shown && strip.contains(at) {
                self.area = Area::Terminal;
            } else if self.viewers.shown() && views.contains(at) {
                self.area = Area::View;
            } else if chat.contains(at) {
                self.area = Area::Chat;
            }
        }
        if self.terminals.shown {
            self.terminal_strip(ui, strip);
        }
        self.show_notice(ui, content);
        self.find_bar(ui, content);
        self.sheet_window(ui);
        self.palette_window(ui);
        self.add_project_window(ui);
        self.icon_window(ui);
        self.idea_window(ui);
        self.enlarged_picture(ui);
        self.ask_question(ui);
        self.rewind_window(ui);
        self.footer(ui, bottom);
        self.follow_thread_links(ui.ctx());
        self.remember(ui);
        self.status.end(&self.ctx);
    }
}

/// A random id in the form the server's own ids have.
pub fn new_id() -> String {
    let mut bytes = [0u8; 16];
    // Without random bytes from the system no id would be safe to use.
    getrandom::fill(&mut bytes).expect("the system gives random bytes");
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_and_forward_skip_what_is_gone() {
        let mut visited = Visited::default();
        ["a", "b", "b", "c"].iter().for_each(|thread| visited.add(thread));
        assert_eq!(visited.step(true, |thread| thread != "b").as_deref(), Some("a"));
        assert_eq!(visited.step(true, |_| true), None);
        assert_eq!(visited.step(false, |_| true).as_deref(), Some("b"));
        visited.add("b");
        visited.add("d");
        assert_eq!(visited.step(false, |_| true), None);
        assert_eq!(visited.step(true, |_| true).as_deref(), Some("b"));
    }
}
