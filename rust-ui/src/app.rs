//! The state of the window, and what connects its parts to the server.

use crate::actions::{Question, Renaming, Undo};
use crate::attach::Attachments;
use crate::branches::Branches;
use crate::browser::Browser;
use crate::client::{self, Client, Event};
use crate::composer::Composer;
use crate::dialogs::NewProject;
use crate::drafts::Unsent;
use crate::edit::Edit;
use crate::find::Find;
use crate::inside::Inside;
use crate::keyboard::{Keyboard, field_id};
use crate::log::{Area, Log};
use crate::menu::{Menu, Runs};
use crate::meters::Host;
use crate::model::{Conversation, ModelSelection, Shell, Thread};
use crate::pages::{Pages, Sheet};
use crate::palette::{IdeaBox, Palette};
use crate::pictures::Pictures;
use crate::project_icons::Picker;
use crate::replies::Rewind;
use crate::safe;
use crate::search::Search;
use crate::shortcuts::Shortcuts;
use crate::status::Status;
use crate::stored::{ProjectTab, Stored};
use crate::tab_drag::CrossDrag;
use crate::terminal::{Terminals, Writes};
use crate::timeline::{self, Timeline};
use crate::viewers::{self, Viewers};
use crate::windows::waker;
use crate::{Options, Server, clock, text_size, theme};
use eframe::egui::{self, Rect, Ui, ViewportId, pos2};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

/// How long one picture may wait for news of the server to be taken in.
const AT_ONCE: Duration = Duration::from_millis(12);
/// How long the end of the program may wait for the last events of the log.
const LAST_LOG: Duration = Duration::from_millis(1_000);
/// A thread that was on the screen this long, in milliseconds, does not end the program by being opened.
pub const HARMLESS: i64 = 2_000;

/// This one goes sooner and has a check.
pub const SAVED: &str = "Idea saved";
pub const SIDEBAR: f32 = 326.0;
pub const HEADER: f32 = 52.0;
pub const FOOTER: f32 = 38.0;
/// The side panel closes when so little is left of it.
const PANEL_CLOSES: f32 = 170.0;

pub fn notice_rect(area: Rect, bottom: f32, size: egui::Vec2) -> Rect {
    Rect::from_min_size(pos2(area.left() + 10.0, (bottom - size.y).max(area.top() + 8.0)), size)
}

/// What an answer of the server is about.
pub enum Topic {
    /// Git begins in this folder.
    GitInit(String),
    Shell,
    Config,
    Laptop,
    Host,
    /// What all agents used today.
    Today,
    /// The programs that use the memory of the computer.
    Memory,
    /// A line for live talk.
    Line(u64),
    /// The MCP servers. After they were saved with the names of the new ones.
    ToolServers(Option<Vec<String>>),
    ToolServerChecked(String),
    ClaudeTools,
    /// An account, and the name of an MCP.
    ClaudeToolPage((String, String)),
    ClaudeToolSignedIn((String, String)),
    BackedUp,
    Restored,
    /// A chat as text, to be saved.
    ChatWritten,
    Thread(String),
    /// One entry of the open thread with all that it holds.
    Item(String),
    /// The terminals the server has, of all threads.
    TerminalList,
    OpenTerminal(String, String),
    Terminal(String, String),
    /// One piece of a long text for a terminal.
    Written(String, String),
    /// The entries of a folder, by its path in the project.
    Folder(String),
    Found(String),
    /// The files for the words in the box that opens one.
    Picked(String),
    /// A file that a reply names, and the line in it.
    Named {
        path: String,
        line: Option<usize>,
    },
    File(String),
    Picture(String),
    ProjectIcon(String),
    Pdf(String),
    Whole(String),
    /// Where the page of files finds one.
    Linked(String),
    /// A video of a message, for its first picture.
    Poster {
        key: String,
        name: String,
    },
    /// Changes, with the number of the question.
    Changes(u64),
    Commits,
    /// The branches of a folder.
    Branches(String),
    /// The folder that was to get another branch.
    SwitchedBranch(String),
    /// The folders inside a path, for a new project.
    Folders(String),
    /// A project that is being added, and the page the person was on.
    NewProject {
        id: String,
        page: String,
    },
    CliReply {
        answer: crate::control::Answer,
        first: bool,
        deadline: Instant,
    },
    CliProject {
        wanted: String,
        page: String,
        answer: crate::control::Answer,
    },
    /// Costs and tokens: the number of the question, its days and their names, and whether to ask again.
    Spend {
        asked: u64,
        days: u16,
        periods: Vec<String>,
        again: bool,
    },
    /// A tab of the browser that the server takes on.
    PageOffered(String),
    /// What a tab of the browser shows now.
    PageReported(String),
    /// Who is signed in, and the links that let others in.
    Clients,
    /// The copies of repositories that are being made.
    Clones,
    /// The sign-in of an account, as it goes on.
    SignIn(String),
    /// A button of a sign-in, and whether it carried what was typed.
    SignInAsked {
        id: String,
        took: bool,
    },
    /// An account that is being added, and whether its sign-in comes next.
    AccountAdded {
        id: String,
        sign_in: bool,
    },
    /// Which agents the computer has.
    Agents,
    /// An agent that is being installed.
    AgentInstalled(&'static str),
    /// What happens to the tabs of the browser elsewhere.
    PageEvents,
    /// What agents want from the pages of this window.
    PageQuestions,
    /// Words in the files of the project, with the number of the question.
    Contents(u64),
    /// The agents of a thread, to end them.
    Sessions(String),
    /// A thread that goes to another project, and the name of that.
    Moved {
        thread: String,
        title: String,
    },
    /// Commands that get other keys, with what was typed in their boxes.
    Shortcuts(Vec<(&'static str, String)>),
    /// Nobody needs to know how this ended.
    Quiet,
    /// A new thread, with the text of its first message.
    /// A copy of the open thread, with its id.
    /// A chat from outside goes on in a thread of this app.
    Continued {
        thread: String,
        from: String,
        unsent: Unsent,
    },
    Forked(String),
    /// A message under way: the draft it came from, and all of it to put back.
    Sent {
        draft: String,
        unsent: Unsent,
        launch: bool,
        /// The thread that it starts does not come to the screen.
        stays: bool,
    },
    /// The reply of this thread that goes on, and whether messages wait behind it.
    GoesOn(String, bool),
    /// Another text for a message that waits.
    Edited {
        thread: String,
        run: String,
        text: String,
    },
    /// A steer brought back into the box. `next` is sent only after it is taken back.
    SteerBack {
        thread: String,
        message: String,
        text: String,
        before: String,
        next: Option<String>,
    },
    /// Words that decline a request, to put back.
    Declined {
        thread: String,
        unsent: Unsent,
    },
    /// How much the agent may do without asking.
    Access {
        thread: String,
        mode: String,
    },
    /// Answers to the questions of a request.
    Answered {
        thread: String,
        request: String,
    },
    /// The thread went back to before this message, whose text and files return to the box.
    Rewound {
        thread: String,
        text: String,
        files: Vec<Value>,
        records: Vec<Value>,
    },
    /// Messages with these words, in the open projects or in all.
    Search {
        query: String,
        projects: Option<Vec<String>>,
    },
    /// A file that the person changed, by its folder and path.
    Saved(String),
    /// A new side chat of the thread `parent`, with what to say there.
    Side {
        id: String,
        parent: String,
        unsent: Box<Unsent>,
        /// What the message says about its files.
        files: Vec<Value>,
        model: ModelSelection,
        /// It floats over the window instead of standing beside the thread.
        floats: bool,
    },
    /// A file of an earlier message, for this draft.
    Restore(String, Value),
    /// Files whose name fits what follows the `@`.
    Mention(String),
    /// The commands that Claude finds in this folder.
    FolderCommands(String),
    /// Where a file of the message box goes.
    Upload(String),
    /// The order of the accounts, with the number of the change.
    Ordered(u64),
    /// A reset of the limits of this account.
    Reset(String),
    /// Something the person did. A failure must be said.
    ProviderSwitch(String),
    Action(&'static str),
    RepoInspect(String),
    /// The repositories in this folder.
    Repositories(String),
    RepoOverview,
    RepoBoard,
    RepoPrDetail,
    RepoCiJobs,
    RepoCiLog,
    RepoIssueDetail,
    /// The README of a folder of the Repo workplace, by its path.
    RepoReadme(String),
    RepoSettings,
    RepoAction(&'static str),
}

impl Topic {
    /// The person wrote something that must not get lost with this request.
    pub fn holds_text(&self) -> bool {
        matches!(
            self,
            Topic::Sent { .. }
                | Topic::Side { .. }
                | Topic::Edited { .. }
                | Topic::SteerBack { .. }
                | Topic::Declined { .. }
                | Topic::Answered { .. }
                | Topic::Rewound { .. }
                | Topic::Saved(_)
                // Messages can wait for it.
                | Topic::Access { .. }
        )
    }

    /// Streams start again with each connection.
    fn is_stream(&self) -> bool {
        matches!(
            self,
            Topic::Shell
                | Topic::Config
                | Topic::TerminalList
                | Topic::Thread(_)
                | Topic::Terminal(..)
                | Topic::Clients
                | Topic::Clones
                | Topic::SignIn(_)
                | Topic::PageEvents
                | Topic::PageQuestions
        )
    }

    /// Whether the answer still belongs on the screen. What names its owner itself always does.
    fn fits(&self, asked: &Place, now: &Place) -> bool {
        match self {
            Topic::Item(_) | Topic::Forked(_) => asked.thread == now.thread && asked.project == now.project,
            Topic::Folder(_)
            | Topic::Found(_)
            | Topic::Picked(_)
            | Topic::Named { .. }
            | Topic::File(_)
            | Topic::Pdf(_)
            | Topic::Whole(_)
            | Topic::Linked(_)
            | Topic::Changes(_)
            | Topic::Commits
            | Topic::Contents(_)
            | Topic::Mention(_)
            | Topic::FolderCommands(_)
            | Topic::RepoOverview
            | Topic::RepoBoard
            | Topic::RepoPrDetail
            | Topic::RepoCiJobs
            | Topic::RepoCiLog
            | Topic::RepoIssueDetail
            | Topic::RepoReadme(_)
            | Topic::RepoSettings => asked == now,
            _ => true,
        }
    }
}

/// Where the person was when something was asked. Threads and projects have files, turns and terminals of
/// the same name, so an answer that belongs to a place counts only while that place is on the screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    thread: Option<String>,
    project: Option<String>,
    folder: String,
}

/// A request without an answer yet.
pub struct Asked {
    pub topic: Topic,
    place: Place,
}

/// The part of the server's configuration that the screens use.
#[derive(Default)]
pub struct Config {
    pub providers: Vec<Value>,
    pub settings: Value,
    /// The home folder of the computer the server runs on.
    pub home: String,
    /// Where new projects go that have only a name. Empty when the server makes none.
    pub new_projects: String,
    /// The version of the server.
    pub version: String,
    /// The name of the computer the server runs on.
    pub machine: String,
    /// The id of the server, which links to its threads carry.
    pub environment: String,
    /// What the computer has too much of, as the server saw it last.
    pub pressure: Option<Value>,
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
        self.place = self.next(back, there)?;
        Some(self.threads[self.place].clone())
    }

    /// Where that thread stands.
    pub fn next(&self, back: bool, there: impl Fn(&str) -> bool) -> Option<usize> {
        let mut place = self.place;
        loop {
            place = if back { place.checked_sub(1)? } else { place + 1 };
            if there(self.threads.get(place)?) {
                return Some(place);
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
    window: Arc<Mutex<ViewportId>>,
    pub address: String,
    pub page: Page,
    pub client: Option<Client>,
    /// The server inside this program. It ends when this is dropped.
    pub inside: Option<Inside>,
    /// The link of the server inside, for when the window has no session with it.
    own_link: Option<String>,
    pub connected: bool,
    started: bool,
    pub topics: HashMap<u64, Asked>,
    pub shell: Shell,
    pub config: Config,
    pub host: Host,
    host_asked: i64,
    /// The account whose limits the bottom bar shows, while the window has the keyboard.
    pub limits_seen: Option<String>,
    pub limits_asked: i64,
    /// What was used today, for the line below the list.
    pub today: crate::spend::Today,
    pub memory: crate::memory::Memory,
    /// The project of the tab "Home".
    pub laptop: Option<String>,
    /// The open thread, with the stream it comes from.
    pub open: Option<String>,
    stream: Option<u64>,
    pub conversation: Conversation,
    pub timeline: Timeline,
    pub composer: Composer,
    pub keyboard: Keyboard,
    pub to_box: crate::to_box::ToBox,
    pub float: crate::floating::Float,
    /// The list shows what is in Archive. It is closed again at each start.
    pub archive_open: bool,
    /// How many chats from outside a folder shows, when that is not the usual number.
    pub outside_shown: HashMap<String, usize>,
    /// A thread that is opened as soon as the list has it.
    pub goes_to: Option<String>,
    /// Requests that were answered from the list and wait for the server.
    pub answered: HashSet<String>,
    /// What the message box took of the height in the last picture.
    pub room: f32,
    pub terminals: Terminals,
    /// Long texts for terminals, by thread and terminal, also of threads that are not on the screen.
    pub writes: HashMap<(String, String), Writes>,
    /// Thread and number of each terminal the server has.
    pub known_terminals: Vec<(String, String)>,
    /// The number the next thread of each project will have.
    pub next_threads: HashMap<String, String>,
    pub viewers: Viewers,
    /// The browser was in the side panel last, and not the views.
    pub panel_browser: bool,
    pub small: crate::room::Room,
    pub browser: Browser,
    pub files_page: crate::files_page::FilesPage,
    /// The pages on the screen in this picture, which the window does not draw itself.
    pub placed: Vec<(crate::webview::PageId, crate::webview::Place)>,
    pub taking: Option<crate::control::Taking>,
    /// The views of threads that are not on screen, without what they showed.
    pub other_viewers: HashMap<String, Viewers>,
    /// Where the person left threads that they had scrolled.
    pub places: HashMap<String, timeline::Place>,
    /// Files that can be changed, by their folder and path. A changed one stays until it is saved.
    pub edits: HashMap<String, Edit>,
    /// How many questions about changes were asked, so that no two have the same number.
    pub asked_changes: u64,
    /// What was not sent the last time is in its boxes again.
    pub brought: bool,
    /// When the state was compared with what is written down.
    checked: i64,
    /// The person knows that the state cannot be written down.
    told_unwritten: bool,
    pub pictures: Pictures,
    /// The icons that projects have among their files.
    pub favicons: Pictures,
    pub icon_picker: Option<Picker>,
    pub attachments: Attachments,
    pub menu: Menu,
    pub branches: Branches,
    pub repo: crate::repo::RepoState,
    pub runs: Runs,
    /// The picture shown over the window, and whether it is one of the message box.
    pub enlarged: Option<(String, bool)>,
    /// An earlier message to go back to, once the person said yes.
    pub rewind: Option<Rewind>,
    pub search: Search,
    /// Windows to open next to this one, each for a project or for one that is chosen there.
    pub tips: crate::tips::Tips,
    pub wanted_windows: Vec<Option<String>>,
    /// This window does not know yet which project it is for.
    pub choosing: bool,
    pub chooser: crate::chooser::Chooser,
    /// The old folder that the person looks for the new place of.
    pub moving_folder: Option<String>,
    /// The last title sent to the windowing system.
    told_title: String,
    /// Shared state for dragging project tabs between windows.
    pub cross_drag: Arc<Mutex<CrossDrag>>,
    /// Project tabs closed in this window, for Ctrl+Shift+T (original index and tab).
    pub closed_tabs: Vec<(usize, ProjectTab)>,
    /// Set by Ctrl+Shift+T when nothing is closed in this window and a closed window should reopen.
    pub wants_reopen_window: bool,
    /// Commands from the menus of a Mac, for the next picture.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub chosen_in_menus: Vec<String>,
    /// True when `Windows` has closed windows available to reopen.
    pub has_closed_windows: bool,
    /// The person closed this window.
    pub closed: bool,
    /// This is not the first window, so the program neither starts nor ends with it.
    pub is_guest: bool,
    /// This state draws only a side chat inside the window of another one.
    pub is_side: bool,
    /// This state draws an extra thread pane inside the main chat grid.
    pub is_pane: bool,
    /// Extra threads shown alongside `self.open` in the main chat grid.
    pub extra_threads: Vec<String>,
    /// The main pane is the box of a new agent, beside other panes.
    pub draft_pane: bool,
    /// Where the chat was drawn last, so that a project can be let go there.
    pub chat_place: Rect,
    /// The thread currently focused in the main chat grid (`None` = primary `self.open`).
    pub focused_pane: Option<String>,
    /// Nested `App` states for extra panes in the main chat grid, keyed by thread id.
    pub pane_apps: HashMap<String, Box<App>>,
    /// Active drag of a thread row from the left sidebar into the main chat.
    pub thread_drag: Option<crate::multi::ThreadDrag>,
    /// Scrolls the multi-thread grid to this thread pane once.
    pub scroll_to_pane: Option<String>,
    /// Requests composer keyboard focus for this thread pane on the next multi-chat frame.
    pub focus_pane_box: Option<String>,
    /// Side chats that were started here and that the list of threads does not know yet.
    pub fresh_sides: HashSet<String>,
    /// The side chat that this picture has already, in the column or as a view. When its button makes it float, the panel
    /// comes with the next picture.
    pub drawn_side: Option<String>,
    /// How wide the side chat beside the main one is in the last picture.
    pub column_width: f32,
    /// How the side chat comes and goes.
    pub slide: crate::beside::Slide,
    /// What the conversation lies on.
    pub ground: fn() -> egui::Color32,
    /// Optional highlight border color for the message box (used for the active pane in multi-thread view).
    pub composer_ring: Option<egui::Color32>,
    /// The side chats that are open, by their threads.
    pub sides: HashMap<String, Box<App>>,
    pub sheet: Option<Sheet>,
    pub pages: Pages,
    pub shortcut_page: crate::shortcut_page::ShortcutPage,
    pub peek: crate::peek::Peek,
    pub upstream: crate::upstream::Upstream,
    pub update: crate::update::Updates,
    pub palette: Palette,
    pub switcher: Option<crate::switcher::Switcher>,
    /// The threads as they were visited, the last one first.
    pub recent: Vec<String>,
    pub reading: crate::reading::Reading,
    pub file_picker: crate::file_picker::FilePicker,
    pub idea: IdeaBox,
    pub speech: crate::speech::Speech,
    /// The line that live talk asked for last, by its number. Nothing when there is none worth saying.
    pub talk_answer: Option<(u64, Option<String>)>,
    /// A voice and the place of a tone that were just chosen, to be heard once.
    pub voice_sample: Option<(String, usize)>,
    /// What live talk said last while this window was in front, for `slop state`.
    pub last_spoken: Option<String>,
    pub find: Option<Find>,
    pub new_project: Option<NewProject>,
    /// The folder that is chosen in the dialog of Windows, when it is there.
    pub chosen_folder: Option<mpsc::Receiver<Option<std::path::PathBuf>>>,
    pub machine: crate::machine::Machine,
    pub sign_ins: crate::signin::SignIns,
    pub new_account: Option<crate::new_account::NewAccount>,
    pub tool_servers: crate::tool_servers::ToolServers,
    pub claude_tools: crate::claude_tools::ClaudeTools,
    pub advanced: crate::advanced::Advanced,
    pub dictation: Option<crate::dictation::Dictation>,
    pub agents: crate::agent_list::AgentList,
    /// What somebody new sees first.
    pub welcome: Option<crate::welcome::Welcome>,
    /// The copies of repositories that are being made, as the server tells them.
    pub clones: Vec<Value>,
    /// The ones whose card the person closed: the project and when it began.
    pub clones_seen: HashSet<(String, String)>,
    pub log: Log,
    pub area: Area,
    pub renaming: Option<Renaming>,
    /// How wide the chat is beside something else, for a person who did not choose it.
    pub usual_chat: f32,
    pub preview_copy: Option<bool>,
    pub tab_drag: Option<String>,
    /// The project that the strip at the left scrolled to.
    pub seen_project: Option<String>,
    pub undo: Undo,
    /// How the rows of the thread list move.
    pub rows: crate::rows::Rows,
    /// Notes about agents that the person closed.
    pub seen_notes: HashSet<String>,
    /// How much of the chat the note about its agent covers from above.
    pub note_height: f32,
    /// Errors of threads whose bar the person closed.
    pub seen_errors: HashSet<String>,
    pub question: Option<Question>,
    /// The order of the accounts while it is dragged and sent.
    pub order: crate::order::Order,
    pub resets: crate::resets::Resets,
    pub notice: Option<(String, i64)>,
    pub stored: Stored,
    /// The last change of the look that this window has.
    dressed: Option<u64>,
    new_letters: bool,
    /// The threads that were on screen, and which of them is.
    pub visited: Visited,
    pub shortcuts: Shortcuts,
    /// Threads that go to Archive as soon as they have stopped, and since when.
    pub stopping: Vec<(String, i64)>,
    /// When the thread on the screen was opened, until it is known that it does no harm.
    opened_at: Option<i64>,
    /// How many pictures in a row failed, and when the last one did.
    failed: (u32, i64),
    /// What a measuring program may know, if one was announced.
    pub status: Status,
    /// The text size that the window has now, unless a fixed one was given.
    text_scale: Option<f32>,
    scale_asked: i64,
    pub zoom: crate::zoom::Zoom,
    pub now: i64,
}

impl App {
    pub fn new(ctx: &egui::Context, options: Options, status: Status) -> Self {
        theme::install(ctx);
        let mut stored = Stored::read(&options.state_dir);
        let harmful = safe::harmful(&options.state_dir);
        stored.leave_closed(&harmful);
        let server = match &options.server {
            Server::Inside { .. } => String::new(),
            Server::At(server) => server.clone(),
        };
        let mut app = App::with(ctx, stored, server);
        app.status = status;
        app.tips.shared = crate::tips::Shared::read(&options.state_dir);
        if !harmful.is_empty() {
            app.say("The program ended when a thread was opened, so that thread stayed closed this time.");
        }
        app.text_scale = options.text_scale.is_none().then(text_size::scale);
        if let Server::Inside { data_dir, port } = options.server {
            let wake = ctx.clone();
            app.update.provide_update(ctx.clone());
            slop_factory_server::provide_bar_colors(&app.stored.bar_colors);
            slop_factory_server::provide_look(crate::look::for_phone(&app.stored.look));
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
            window: Arc::new(Mutex::new(ViewportId::ROOT)),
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
            limits_seen: None,
            limits_asked: 0,
            today: Default::default(),
            memory: Default::default(),
            laptop: None,
            open: None,
            stream: None,
            conversation: Conversation::default(),
            timeline: Timeline::default(),
            composer: Composer::default(),
            keyboard: Keyboard::default(),
            to_box: Default::default(),
            float: Default::default(),
            archive_open: false,
            outside_shown: HashMap::new(),
            goes_to: None,
            answered: HashSet::new(),
            room: 136.0,
            terminals: Terminals::default(),
            writes: HashMap::new(),
            known_terminals: Vec::new(),
            next_threads: HashMap::new(),
            viewers: Viewers::default(),
            panel_browser: false,
            small: Default::default(),
            browser: Browser::default(),
            files_page: Default::default(),
            placed: Vec::new(),
            taking: None,
            other_viewers: HashMap::new(),
            places: HashMap::new(),
            edits: HashMap::new(),
            asked_changes: 0,
            brought: false,
            checked: 0,
            told_unwritten: false,
            pictures: Pictures::default(),
            favicons: Pictures::default(),
            icon_picker: None,
            attachments: Attachments::default(),
            menu: Menu::default(),
            branches: Branches::default(),
            repo: crate::repo::RepoState::default(),
            runs: Runs::default(),
            enlarged: None,
            rewind: None,
            search: Search::default(),
            tips: crate::tips::Tips::default(),
            wanted_windows: Vec::new(),
            choosing: false,
            chooser: Default::default(),
            moving_folder: None,
            told_title: String::new(),
            cross_drag: Arc::new(Mutex::new(CrossDrag::default())),
            closed_tabs: Vec::new(),
            wants_reopen_window: false,
            chosen_in_menus: Vec::new(),
            has_closed_windows: false,
            closed: false,
            is_guest: false,
            is_side: false,
            is_pane: false,
            extra_threads: Vec::new(),
            draft_pane: false,
            chat_place: Rect::NOTHING,
            focused_pane: None,
            pane_apps: HashMap::new(),
            thread_drag: None,
            scroll_to_pane: None,
            focus_pane_box: None,
            fresh_sides: HashSet::new(),
            column_width: 0.0,
            slide: Default::default(),
            drawn_side: None,
            ground: theme::canvas,
            composer_ring: None,
            sides: HashMap::new(),
            sheet: None,
            pages: Pages::default(),
            shortcut_page: Default::default(),
            peek: Default::default(),
            upstream: Default::default(),
            update: Default::default(),
            palette: Palette::default(),
            switcher: None,
            recent: Vec::new(),
            reading: Default::default(),
            file_picker: Default::default(),
            idea: IdeaBox::default(),
            speech: Default::default(),
            talk_answer: None,
            voice_sample: None,
            last_spoken: None,
            find: None,
            new_project: None,
            chosen_folder: None,
            machine: Default::default(),
            sign_ins: Default::default(),
            new_account: None,
            tool_servers: Default::default(),
            claude_tools: Default::default(),
            advanced: Default::default(),
            dictation: None,
            agents: Default::default(),
            welcome: None,
            seen_notes: HashSet::new(),
            note_height: 0.0,
            clones: Vec::new(),
            clones_seen: HashSet::new(),
            log: Log::default(),
            area: Area::default(),
            renaming: None,
            usual_chat: 420.0,
            preview_copy: None,
            tab_drag: None,
            seen_project: None,
            undo: Undo::default(),
            rows: Default::default(),
            seen_errors: HashSet::new(),
            question: None,
            order: Default::default(),
            resets: Default::default(),
            notice: None,
            stored,
            dressed: None,
            new_letters: false,
            visited: Visited::default(),
            shortcuts: Shortcuts::default(),
            stopping: Vec::new(),
            opened_at: None,
            failed: (0, 0),
            status: Status::default(),
            text_scale: None,
            zoom: Default::default(),
            scale_asked: 0,
            now: clock::now(),
        };
        app.composer.focus = true;
        app.bring_page_tabs();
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
        let (ctx, window) = (self.ctx.clone(), self.window.clone());
        let wake = move || {
            let window = *window.lock().unwrap_or_else(PoisonError::into_inner);
            ctx.request_repaint_of(window);
            // Only the first window listens for those that are hidden.
            if window != ViewportId::ROOT && ctx.input_for(window, |input| input.viewport().visible()) == Some(false) {
                ctx.request_repaint_of(ViewportId::ROOT);
            }
        };
        self.client = Some(Client::start(&self.address, cookie, wake));
        self.page = Page::Main;
    }

    /// The window of the system that this state is drawn in, which is what its connection wakes.
    pub fn draws_in(&self, window: ViewportId) {
        *self.window.lock().unwrap_or_else(PoisonError::into_inner) = window;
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
        let wake = waker(&self.ctx);
        std::thread::spawn(move || {
            let _ = send.send(client::sign_in(&address, &code));
            wake();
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
                self.disconnect();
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

    /// Asks the server for something. Every request ends in `finish`, also when it cannot be sent, so that
    /// what belongs to it comes back.
    pub fn ask(&mut self, tag: impl Into<String>, payload: Value, topic: Topic) -> Option<u64> {
        let place = self.place();
        let Some(client) = &self.client else {
            self.conclude(topic, Err(client::AWAY.into()));
            return None;
        };
        let id = client.request(tag, payload);
        self.topics.insert(id, Asked { topic, place });
        Some(id)
    }

    fn place(&self) -> Place {
        Place { thread: self.open.clone(), project: self.project_id(), folder: self.view_folder() }
    }

    /// Ends the connection. What was on its way comes back.
    fn disconnect(&mut self) {
        self.connected = false;
        self.client = None;
        self.give_up(|_| true, client::LOST);
    }

    /// Changes something about a thread. The server answers with an event that all windows get.
    pub fn command(&mut self, what: &'static str, mut command: Value) {
        if command["threadId"].as_str().is_some_and(|id| id.starts_with("outside:")) {
            return self.say("This chat was not started here, so it can only be read.");
        }
        command["commandId"] = new_id().into();
        self.ask("orchestration.dispatchCommand", command, Topic::Action(what));
    }

    pub fn say(&mut self, notice: impl Into<String>) {
        self.notice = Some((notice.into(), self.now));
    }

    /// Takes what the server sent. When there is much, the window is drawn before the rest is taken.
    pub fn listen(&mut self) {
        let start = Instant::now();
        while let Some(event) = self.client.as_ref().and_then(|client| client.events.try_recv().ok()) {
            // What fails in one piece of news costs only that one.
            if safe::tried(|| self.take_event(event)).is_none() {
                self.say("Something from the server could not be read.");
            }
            if start.elapsed() > AT_ONCE {
                self.ctx.request_repaint();
                return;
            }
        }
    }

    /// A minimized window is not drawn, and what the server sends it must not pile up.
    pub fn listen_hidden(&mut self) {
        self.now = clock::now();
        self.listen();
        self.sides.values_mut().for_each(|side| side.listen_hidden());
        self.settle_stopped();
    }

    pub fn take_event(&mut self, event: Event) {
        match event {
            Event::Up => self.start(),
            Event::Down => self.connected = false,
            Event::SignedOut => {
                self.disconnect();
                self.stored.sessions.remove(&self.address);
                if self.sign_in_inside() {
                    return;
                }
                let problem = Some("You are signed out. Make a new pairing link and paste it here.".into());
                self.page = Page::SignIn { link: String::new(), problem, answer: None };
            }
            Event::Values(id, values) => {
                self.hear(id, values);
                if let Some(client) = &self.client {
                    client.heard(id);
                }
            }
            Event::Done(id, outcome) => self.finish(id, outcome),
        }
    }

    pub fn is_nested(&self) -> bool {
        self.is_side || self.is_pane
    }

    /// A new connection knows nothing of the old one, so everything is asked for again.
    fn start(&mut self) {
        self.connected = true;
        if !std::mem::replace(&mut self.started, true) && !self.is_guest && !self.is_nested() {
            self.log(json!({ "type": "app", "state": "opened" }));
        }
        // All else that has no answer yet was asked while the connection was made, and is on its way now.
        self.stop_topics(Topic::is_stream);
        self.machine.start_over();
        self.sign_ins.start_over();
        self.viewers.folder.clear();
        self.timeline.older_failed = None;
        self.favicons.clear();
        self.stream = None;
        self.ask("orchestration.subscribeShell", json!({ "outsideChats": true }), Topic::Shell);
        self.ask("subscribeServerConfig", json!({ "hostPressure": true }), Topic::Config);
        self.ask("projects.ensureScratch", json!({}), Topic::Laptop);
        self.ask("subscribeTerminalMetadata", json!({}), Topic::TerminalList);
        self.host_asked = 0;
        self.follow();
        if self.terminals.shown {
            self.reopen_terminals();
        } else {
            // Their output is not followed any more, so they are opened again with the strip.
            self.terminals.forget();
        }
        self.bring_unsent();
        self.attachments.lost.clear();
        self.follow_page_questions();
        if !self.is_nested() {
            self.follow_clones();
        }
        self.fetch_restoring();
    }

    /// Ends the streams that are about something the screen does not show any more.
    pub fn stop_topics(&mut self, matches: impl Fn(&Topic) -> bool) {
        let ended: Vec<u64> =
            self.topics.iter().filter(|(_, asked)| matches(&asked.topic)).map(|(id, _)| *id).collect();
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
        if let Some(Topic::CliReply { first, .. }) = self.topics.get(&id).map(|asked| &asked.topic) {
            let result =
                if *first { Ok(Value::Array(values)) } else { Err("Use rpc --first for a subscription.".into()) };
            if let Some(client) = &self.client {
                client.cancel(id);
            }
            self.finish(id, result);
            return;
        }
        match self.topics.get(&id).map(|asked| &asked.topic) {
            Some(Topic::Shell) => {
                values.into_iter().for_each(|value| self.shell.apply(value));
                self.settle_tabs();
                self.go_to_made();
            }
            Some(Topic::TerminalList) => values.iter().for_each(|value| self.list_terminals(value)),
            Some(Topic::Terminal(owner, terminal)) => {
                let (owner, terminal) = (owner.clone(), terminal.clone());
                self.hear_terminal(&owner, &terminal, &values);
            }
            Some(Topic::Config) => values.into_iter().for_each(|value| self.configure(value)),
            Some(Topic::Clients) => values.iter().for_each(|value| self.machine.hear(value)),
            Some(Topic::Clones) => values.iter().for_each(|value| self.hear_clones(value)),
            Some(Topic::SignIn(id)) => {
                let id = id.clone();
                self.hear_sign_in(&id, values);
            }
            Some(Topic::PageEvents) => values.iter().for_each(|value| self.hear_page_event(value)),
            Some(Topic::PageQuestions) => values.iter().for_each(|value| self.hear_page_question(value)),
            Some(Topic::Thread(thread)) if Some(thread) == self.open.as_ref() => {
                let worked = self.conversation.live_run().is_some();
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
                self.keep_order();
                self.learn_shortcuts(config);
                let environment = config["environment"]["environmentId"].as_str().unwrap_or_default();
                self.config.environment = environment.to_owned();
                self.config.machine = config["environment"]["label"].as_str().unwrap_or_default().to_owned();
                self.config.home = config["homeDirectory"].as_str().unwrap_or_default().to_owned();
                self.config.version = config["environment"]["serverVersion"].as_str().unwrap_or_default().to_owned();
                self.config.new_projects = config["newProjectsRoot"].as_str().unwrap_or_default().to_owned();
                if let Value::Array(providers) = config["providers"].take() {
                    self.config.providers = providers;
                }
            }
            Some("settingsUpdated") => {
                self.config.settings = value["payload"]["settings"].take();
                self.keep_order();
            }
            Some("hostPressureUpdated") => self.config.pressure = Some(value["payload"].take()),
            Some("keybindingsUpdated") => self.learn_shortcuts(&value["payload"]),
            Some("providerStatuses" | "providersUpdated") => {
                if let Value::Array(providers) = value["payload"]["providers"].take() {
                    self.config.providers = providers;
                }
            }
            _ => {}
        }
    }

    pub fn finish(&mut self, id: u64, outcome: Result<Value, String>) {
        if let Some(Asked { topic, place }) = self.topics.remove(&id)
            && topic.fits(&place, &self.place())
        {
            self.conclude(topic, outcome);
        }
    }

    pub fn expire_cli(&mut self) {
        let now = Instant::now();
        let expired: Vec<_> = self
            .topics
            .iter()
            .filter_map(|(id, asked)| match &asked.topic {
                Topic::CliReply { deadline, .. } if now >= *deadline => Some(*id),
                _ => None,
            })
            .collect();
        for id in expired {
            if let Some(client) = &self.client {
                client.cancel(id);
            }
            self.finish(id, Err("Timed out waiting for the server.".into()));
        }
    }

    fn conclude(&mut self, topic: Topic, outcome: Result<Value, String>) {
        match (Some(topic), outcome) {
            (Some(Topic::Laptop), Ok(answer)) => {
                self.laptop = answer["projectId"].as_str().map(str::to_owned);
                self.settle_tabs();
            }
            (Some(Topic::Host), Ok(answer)) => {
                self.host = Host::after(&self.host, &answer);
            }
            (Some(Topic::Today), Ok(answer)) => self.today.hear(&answer),
            (Some(Topic::Memory), outcome) => self.hear_memory(outcome),
            (Some(Topic::Line(number)), outcome) => {
                let line = outcome.ok().and_then(|made| made["line"].as_str().map(str::to_owned));
                self.talk_answer = Some((number, line));
            }
            (Some(Topic::Item(item)), outcome) => {
                let mut full = outcome.unwrap_or_else(Value::String);
                crate::timeline::without_pictures(&mut full);
                self.timeline.outputs.insert(item, Some(full));
            }
            (Some(Topic::OpenTerminal(owner, id)), outcome) => self.attach_terminal(owner, id, outcome),
            (Some(Topic::Written(owner, id)), outcome) => self.hear_written(owner, id, outcome),
            (Some(Topic::Folder(path)), outcome) => self.hear_folder(path, outcome),
            (Some(Topic::Picked(words)), outcome) => self.hear_picked(&words, outcome),
            (Some(Topic::Found(query)), outcome) => self.hear_found(&query, outcome),
            (Some(Topic::Named { path, line }), outcome) => self.hear_named(path, line, outcome),
            (Some(Topic::File(path)), outcome) => self.hear_file(path, outcome),
            (Some(Topic::ProjectIcon(key)), outcome) => self.hear_project_icon(key, outcome),
            (Some(Topic::Picture(key)), outcome) => self.hear_picture(key, outcome),
            (Some(Topic::Pdf(path)), outcome) => self.hear_pdf(path, outcome),
            (Some(Topic::Whole(path)), outcome) => self.hear_whole(path, outcome),
            (Some(Topic::Linked(key)), outcome) => self.hear_link_of_file(key, outcome),
            (Some(Topic::Poster { key, name }), outcome) => self.hear_poster(key, name, outcome),
            (Some(Topic::Changes(asked)), outcome) => self.hear_changes(asked, outcome),
            (Some(Topic::Spend { asked, days, periods, again }), outcome) => {
                self.hear_spend(asked, days, periods, again, outcome);
            }
            (Some(Topic::Commits), outcome) => self.hear_commits(outcome),
            (Some(Topic::GitInit(folder)), outcome) => self.hear_git_init(&folder, outcome),
            (Some(Topic::Branches(folder)), outcome) => self.hear_branches(&folder, outcome),
            (Some(Topic::SwitchedBranch(folder)), outcome) => self.hear_switched_branch(&folder, outcome),
            (Some(Topic::Folders(path)), outcome) => self.hear_folders(&path, outcome),
            (Some(Topic::NewProject { id, page }), outcome) => self.hear_new_project(id, &page, outcome),
            (Some(Topic::CliReply { answer, .. }), outcome) => {
                let _ = answer.send(outcome);
            }
            (Some(Topic::CliProject { wanted, page, answer }), outcome) => {
                self.hear_cli_project(wanted, &page, answer, outcome);
            }
            (Some(Topic::Sent { draft, unsent, launch, stays }), outcome) => {
                self.message_sent(&draft, unsent, launch, stays, outcome);
            }
            (Some(Topic::GoesOn(thread, queue)), outcome) => self.hear_going_on(&thread, queue, outcome),
            (Some(Topic::Edited { thread, run, text }), outcome) => self.hear_edited(&thread, &run, &text, outcome),
            (Some(Topic::SteerBack { thread, message, text, before, next }), outcome) => {
                self.hear_steer_back(thread, message, text, before, next, outcome);
            }
            (Some(Topic::Declined { thread, unsent }), Err(problem)) => {
                self.put_back(&thread, unsent);
                self.say(format!("The answer did not reach the agent. {problem}"));
            }
            (Some(Topic::Access { thread, mode }), outcome) => self.hear_access(&thread, &mode, outcome),
            (Some(Topic::Answered { thread, request }), outcome) => self.hear_answered(thread, request, outcome),
            (Some(Topic::Rewound { thread, text, files, records }), outcome) => match outcome {
                Ok(_) => self.rewound(&thread, &text, files, records),
                Err(problem) => {
                    // The message may be out of the conversation already, and must not be nowhere.
                    if problem == client::LOST {
                        self.rewound(&thread, &text, files, records);
                    }
                    self.say(format!("The thread did not go back. {problem}"));
                }
            },
            (Some(Topic::Clients), _) => self.access_ended(),
            (Some(Topic::SignIn(id)), outcome) => self.sign_in_ended(id, outcome),
            (Some(Topic::SignInAsked { id, took }), outcome) => self.hear_sign_in_asked(&id, took, outcome),
            (Some(Topic::Agents), outcome) => self.hear_agents(outcome),
            (Some(Topic::ToolServers(saved)), outcome) => self.hear_tool_servers(saved, outcome),
            (Some(Topic::BackedUp), outcome) => self.hear_backed_up(outcome),
            (Some(Topic::Restored), outcome) => self.hear_restored(outcome),
            (Some(Topic::ChatWritten), outcome) => self.hear_chat_written(outcome),
            (Some(Topic::ToolServerChecked(name)), outcome) => self.hear_tool_check(name, outcome),
            (Some(Topic::ClaudeTools), outcome) => self.hear_claude_tools(outcome),
            (Some(Topic::ClaudeToolPage(key)), outcome) => self.hear_tool_page(key, outcome),
            (Some(Topic::ClaudeToolSignedIn(key)), outcome) => self.hear_tool_signed_in(key, outcome),
            (Some(Topic::AgentInstalled(driver)), outcome) => self.hear_agent_installed(driver, outcome),
            (Some(Topic::AccountAdded { id, sign_in }), outcome) => self.hear_new_account(id, sign_in, outcome),
            (Some(Topic::Ordered(number)), outcome) => self.hear_order(number, outcome),
            (Some(Topic::Reset(id)), outcome) => self.hear_reset(&id, outcome),
            (Some(Topic::Contents(number)), outcome) => self.hear_contents(number, outcome),
            (Some(Topic::Sessions(thread)), outcome) => self.hear_sessions(&thread, outcome),
            (Some(Topic::Shortcuts(asked)), outcome) => self.shortcuts_saved(asked, outcome),
            (Some(Topic::Moved { thread, title }), outcome) => self.hear_moved(&thread, &title, outcome),
            (Some(Topic::Search { query, projects }), outcome) => self.hear_search(query, projects, outcome),
            (Some(Topic::Saved(place)), outcome) => self.file_saved(&place, outcome),
            (Some(Topic::Side { id, parent, unsent, files, model, floats }), outcome) => match outcome {
                Ok(_) => self.side_started(&id, &parent, *unsent, files, &model, floats),
                Err(problem) => {
                    self.put_back(&parent, *unsent);
                    self.say(format!("The side chat did not start. {problem}"));
                }
            },
            (Some(Topic::PageOffered(tab)), outcome) => self.tab_taken_on(&tab, outcome),
            (Some(Topic::PageReported(tab)), Err(_)) => self.tab_forgotten(&tab),
            (Some(Topic::Restore(draft, file)), outcome) => self.hear_restore(&draft, file, outcome),
            (Some(Topic::Mention(query)), outcome) => self.hear_mention(&query, outcome),
            (Some(Topic::FolderCommands(folder)), outcome) => self.hear_folder_commands(folder, outcome),
            (Some(Topic::Continued { thread, from, unsent }), outcome) => {
                self.hear_continued(thread, &from, unsent, outcome);
            }
            (Some(Topic::Forked(id)), outcome) => match outcome {
                Ok(_) => self.show_thread(&id),
                Err(problem) => self.say(format!("The thread was not forked. {problem}")),
            },
            (Some(Topic::Upload(key)), outcome) => self.hear_upload(&key, outcome),
            (Some(Topic::ProviderSwitch(_)), Err(problem)) => {
                self.say(format!("The provider setting was not saved. {problem}"))
            }
            (Some(Topic::Action(what)), Err(problem)) => self.say(format!("{what}. {problem}")),
            (Some(Topic::Repositories(folder)), outcome) => self.hear_repos(&folder, outcome),
            (Some(Topic::RepoInspect(folder)), outcome) => self.hear_repo_inspect(&folder, outcome),
            (Some(Topic::RepoOverview), outcome) => self.hear_repo_overview(outcome),
            (Some(Topic::RepoBoard), outcome) => self.hear_repo_board(outcome),
            (Some(Topic::RepoPrDetail), outcome) => self.hear_repo_pr_detail(outcome),
            (Some(Topic::RepoCiJobs), outcome) => self.hear_repo_ci_jobs(outcome),
            (Some(Topic::RepoCiLog), outcome) => self.hear_repo_ci_log(outcome),
            (Some(Topic::RepoIssueDetail), outcome) => self.hear_repo_issue_detail(outcome),
            (Some(Topic::RepoReadme(path)), outcome) => self.hear_repo_readme(path, outcome),
            (Some(Topic::RepoSettings), outcome) => self.hear_repo_settings(outcome),
            (Some(Topic::RepoAction(refresh)), outcome) => self.hear_repo_action(refresh, outcome),
            (Some(Topic::Thread(_)), Err(problem)) if self.connected => {
                self.stream = None;
                self.say(problem);
            }
            _ => {}
        }
    }

    /// Tabs of projects that are gone close, and the first list opens what was open last time.
    pub fn settle_tabs(&mut self) {
        if !self.shell.loaded {
            return;
        }
        let laptop = self.laptop.clone();
        if !std::mem::replace(&mut self.stored.started, true) && self.stored.tabs.is_empty() {
            self.stored.tabs = self.shell.recent_projects().into_iter().map(ProjectTab::of).collect();
            let used = self.shell.projects.iter().any(|project| Some(&project.id) != laptop.as_ref());
            if !used && self.stored.tabs.is_empty() && self.is_own_machine() {
                self.open_welcome();
            }
        }
        let known = |id: &String| self.shell.project(id).is_some() && Some(id) != laptop.as_ref();
        self.stored.tabs.retain(|tab| known(&tab.project));
        if self.stored.active.as_ref().is_some_and(|active| self.stored.tab(active).is_none()) {
            self.stored.active = None;
        }
        if self.open.is_none() {
            let tab_thread = self.stored.active_tab().and_then(|tab| tab.thread.clone());
            let fallback = self
                .stored
                .active_tab()
                .is_none_or(|tab| !tab.is_distinct())
                .then(|| self.project_id().and_then(|project| self.stored.open.get(&project).cloned()))
                .flatten();
            if let Some(thread) = tab_thread.or(fallback)
                && self.shell.threads.contains_key(&thread)
            {
                self.show_thread(&thread);
            }
        }
    }

    /// The project on screen: that of the active tab, or the laptop's.
    pub fn project_id(&self) -> Option<String> {
        self.stored.active_project().map(str::to_owned).or_else(|| self.laptop.clone())
    }

    /// Picks a unique tab id for a new tab of `project`: reuses `project` if no tab has it yet,
    /// otherwise generates a fresh unique id.
    pub fn next_tab_id(&self, project: &str) -> String {
        if self.stored.tab(project).is_none() { project.to_owned() } else { new_id() }
    }

    /// Switches to a specific tab by its tab id (`None` = Home), restoring that tab's thread.
    pub fn show_tab(&mut self, tab_id: Option<String>) {
        if let Some(tab_id) = &tab_id
            && let Some(project) = self.stored.tab(tab_id).map(|tab| tab.project.clone())
        {
            self.stored.used.insert(project, self.now);
        }
        self.stored.active = tab_id;
        self.choosing = false;
        self.draft_pane = false;
        let tab_thread = self.stored.active_tab().and_then(|tab| tab.thread.clone());
        let fallback = self
            .stored
            .active_tab()
            .is_none_or(|tab| !tab.is_distinct())
            .then(|| self.project_id().and_then(|project| self.stored.open.get(&project).cloned()))
            .flatten();
        match tab_thread.or(fallback).filter(|thread| self.shell.threads.contains_key(thread)) {
            Some(thread) => self.show_thread(&thread),
            None => self.show_draft(),
        }
        self.restore_extra_threads_from_stored();
    }

    /// Opens a brand-new tab for `project`, even if another tab for the same project is already open.
    pub fn open_new_project_tab(&mut self, project: String, thread: Option<String>, at: Option<usize>) -> String {
        let id = self.next_tab_id(&project);
        let place = at.unwrap_or(self.stored.tabs.len()).min(self.stored.tabs.len());
        self.stored.tabs.insert(place, ProjectTab::with_id(id.clone(), project.clone(), thread));
        self.stored.used.insert(project, self.now);
        self.show_tab(Some(id.clone()));
        id
    }

    /// Duplicates an existing project tab right next to it, preserving its active thread.
    pub fn duplicate_tab(&mut self, tab_id: &str) -> Option<String> {
        let index = self.stored.tabs.iter().position(|tab| tab.id == tab_id)?;
        let project = self.stored.tabs[index].project.clone();
        let thread = if self.stored.active.as_deref() == Some(tab_id) {
            self.open.clone()
        } else {
            self.stored.tabs[index].thread.clone()
        };
        Some(self.open_new_project_tab(project, thread, Some(index + 1)))
    }

    pub fn show_project(&mut self, project: Option<String>) {
        let Some(project) = project else {
            self.show_tab(None);
            return;
        };
        if self.stored.active_project() == Some(project.as_str()) {
            let active = self.stored.active.clone();
            self.show_tab(active);
            return;
        }
        if let Some(existing) = self.stored.tabs.iter().find(|tab| tab.project == project).map(|tab| tab.id.clone()) {
            self.show_tab(Some(existing));
            return;
        }
        let id = self.next_tab_id(&project);
        self.stored.tabs.push(ProjectTab::with_id(id.clone(), project, None));
        self.show_tab(Some(id));
    }

    /// Opens a thread wherever it is, with a tab of its project.
    pub fn go_to_thread(&mut self, id: &str) {
        if self.go_to_thread_together(id) {
            return;
        }
        // A chat from outside belongs to no tab, so it opens in the one in front.
        let thread = self.shell.threads.get(id).filter(|thread| thread.outside.is_none());
        let project = thread.map(|thread| thread.project_id.clone());
        if let Some(project) = project.filter(|project| Some(project) != self.project_id().as_ref()) {
            if self.is_laptop(&project) {
                self.stored.open.insert(project, id.to_owned());
                self.show_tab(None);
            } else if let Some(tab) = self.stored.tabs.iter_mut().find(|tab| tab.project == project) {
                tab.thread = Some(id.to_owned());
                let tab_id = tab.id.clone();
                if !tab.is_distinct() {
                    self.stored.open.insert(project, id.to_owned());
                }
                self.show_tab(Some(tab_id));
            } else {
                self.stored.open.insert(project.clone(), id.to_owned());
                self.open_new_project_tab(project, Some(id.to_owned()), None);
            }
        }
        self.show_thread(id);
    }

    pub fn show_thread(&mut self, id: &str) {
        self.choosing = false;
        self.leave_list();
        self.composer.launching = None;
        if self.open.as_deref() == Some(id) {
            return;
        }
        self.draft_pane = false;
        self.visited.add(id);
        self.note_thread(id);
        self.put_views_away(Some(id));
        self.open = Some(id.to_owned());
        // A side chat or nested pane is not tracked as top-level crash-opening state.
        if !self.is_nested() {
            self.opened_at = Some(clock::now());
            safe::note_opening(&self.stored.folder, id, false);
        }
        self.conversation = Conversation::default();
        self.timeline.replace(Timeline::at(self.places.get(id).cloned()));
        self.find = None;
        self.composer.focus = true;
        self.area = Area::Chat;
        // The list does not know a thread yet that was started just now, in the project on the screen.
        let thread = self.shell.threads.get(id).filter(|thread| thread.outside.is_none());
        let project = thread.map(|thread| thread.project_id.clone());
        let target_project = project.or_else(|| self.project_id());
        let mut distinct = false;
        if let Some(active_id) = self.stored.active.clone()
            && let Some(tab) = self.stored.tab_mut(&active_id)
            && target_project.as_deref() == Some(tab.project.as_str())
        {
            tab.thread = Some(id.to_owned());
            distinct = tab.is_distinct();
        }
        if !distinct && let Some(project) = target_project {
            self.stored.open.insert(project, id.to_owned());
        }
        self.follow();
        self.leave_terminals();
        self.begin_reading();
    }

    /// Each thread has views of its own, as in the web app. The pictures are loaded again.
    fn put_views_away(&mut self, next: Option<&str>) {
        let views = next.and_then(|next| self.other_viewers.remove(next).or_else(|| self.stored.viewers_of(next)));
        let views = views.unwrap_or_default();
        self.save_edits();
        let floating = self.floats().map(str::to_owned);
        self.put_sides_away(|id| floating.as_deref() == Some(id));
        self.opened_at = None;
        if let Some(open) = &self.open {
            safe::note_opening(&self.stored.folder, open, true);
            match self.timeline.place.take() {
                Some(place) => drop(self.places.insert(open.clone(), place)),
                None => drop(self.places.remove(open)),
            }
        }
        let mut old = std::mem::replace(&mut self.viewers, views);
        old.forget_contents();
        if let Some(open) = self.open.clone().filter(|_| old.is_worth_keeping()) {
            self.other_viewers.insert(open, old);
        }
        self.pictures.clear();
    }

    /// The thread that a tab of the browser belongs to on the server, if any.
    pub fn thread_of_page(&self, page: &str) -> Option<String> {
        let tab = self.browser.tabs.get(page)?;
        tab.thread.clone().or_else(|| self.open.clone())
    }

    /// The views of a thread, on the screen or not.
    pub fn viewers_of(&mut self, thread: &str) -> &mut Viewers {
        if self.open.as_deref() == Some(thread) {
            return &mut self.viewers;
        }
        let stored = &self.stored;
        self.other_viewers.entry(thread.to_owned()).or_insert_with(|| stored.viewers_of(thread).unwrap_or_default())
    }

    pub fn has_viewers_of(&self, thread: &str) -> bool {
        self.open.as_deref() == Some(thread) || self.other_viewers.contains_key(thread)
    }

    /// Opens the thread that this page of a new thread became. Its views stay.
    pub fn go_on_as(&mut self, thread: &str) {
        if self.open.is_none() {
            for tab in self.browser.tabs.values_mut().filter(|tab| tab.thread.is_none()) {
                tab.thread = Some(thread.to_owned());
            }
            if self.viewers.is_worth_keeping() {
                let views = std::mem::take(&mut self.viewers);
                self.other_viewers.insert(thread.to_owned(), views);
            }
        }
        self.composer.moves = self.open.is_none();
        self.show_thread(thread);
    }

    /// Completes an optimistic launch from the draft page, swapping in the server's thread without
    /// restarting animations or flashing a blank conversation.
    pub fn finish_launch(&mut self, thread: &str, seamless: bool, answer: &Value) {
        let conversation = seamless.then(|| std::mem::take(&mut self.conversation));
        let timeline = seamless.then(|| std::mem::take(&mut self.timeline));
        self.go_on_as(thread);
        if let (Some(mut conversation), Some(mut timeline)) = (conversation, timeline) {
            self.composer.ready.clone_from(&self.open);
            self.composer.moves = false;
            timeline.forget_flow();
            self.timeline = timeline;
            conversation.loaded = false;
            self.conversation = conversation;
        }
        if answer["projection"].is_object() {
            let snapshot = json!({
                "kind": "snapshot",
                "snapshotSequence": answer["sequence"],
                "projection": answer["projection"],
            });
            let _ = self.conversation.apply(snapshot);
        }
    }

    fn settle_page_tabs(&mut self) {
        self.keep_page_tabs();
    }

    /// Writes down what the next start brings back, at most once a second.
    fn remember(&mut self, ui: &Ui) {
        if let Some(open) = &self.open {
            if self.viewers.shown() {
                self.stored.views.insert(open.clone(), (self.viewers.tabs.clone(), self.viewers.active));
            } else {
                self.stored.views.remove(open);
            }
            if self.viewers.beside.is_empty() {
                self.stored.beside.remove(open);
            } else {
                self.stored.beside.insert(open.clone(), self.viewers.beside.clone());
            }
        }
        if self.shell.loaded {
            self.stored.views.retain(|thread, _| self.shell.may_have(thread));
            self.stored.beside.retain(|thread, _| self.shell.may_have(thread));
            self.other_viewers.retain(|thread, _| self.shell.may_have(thread));
        }
        if self.conversation.loaded
            && let Some(open) = &self.open
            && self.opened_at.take_if(|at| self.now - *at > HARMLESS).is_some()
        {
            safe::note_opening(&self.stored.folder, open, true);
        }
        self.drop_old_edits();
        self.settle_page_tabs();
        let (size, pos, full, minimized) = ui.input(|input| {
            let window = input.viewport();
            (
                window.inner_rect.map(|rect| rect.size()),
                window.outer_rect.map(|rect| [rect.min.x.round(), rect.min.y.round()]),
                window.maximized.unwrap_or(false),
                window.minimized.unwrap_or(false),
            )
        });
        let before = self.stored.window.map(|(size, _)| size);
        // The size that a maximized window goes back to stays as it was.
        if let Some(size) = size.map(|size| [size.x.round(), size.y.round()]) {
            self.stored.window = Some((before.filter(|_| full).unwrap_or(size), full));
        }
        if !full
            && !minimized
            && let Some(pos) = pos
        {
            self.stored.window_pos = Some(pos);
        }
        // The picture after the last change comes at most a second later, and a window at rest asks for none.
        let wait = 1000 - (self.now - self.checked);
        if wait > 0 {
            ui.ctx().request_repaint_after(Duration::from_millis(wait.unsigned_abs()));
            return;
        }
        self.checked = self.now;
        self.write_aside();
        self.note_unsent();
        match self.stored.save() {
            Ok(_) => self.told_unwritten = false,
            Err(problem) => {
                if !std::mem::replace(&mut self.told_unwritten, true) {
                    self.say(format!("Your drafts could not be written down, and it is tried again. {problem}"));
                }
                ui.ctx().request_repaint_after(Duration::from_secs(1));
            }
        }
    }

    /// The page for a new thread.
    pub fn show_draft(&mut self) {
        self.choosing = false;
        self.leave_list();
        self.composer.launching = None;
        self.put_views_away(None);
        let model = self.open.is_some().then(|| crate::context::without_own_size(&self.chosen_model()));
        self.open = None;
        // A question that is open there says nothing about what was typed here.
        self.conversation = Conversation::default();
        // What was typed there keeps what was chosen for it.
        if let Some(model) = model.filter(|_| !self.has_text() && !self.has_files()) {
            let model = self.set_model().is_none().then_some(model);
            self.composer.start_over(&self.draft_key(), model);
        }
        self.composer.moves = true;
        self.timeline.replace(Timeline::default());
        self.find = None;
        self.composer.focus = true;
        self.area = Area::Chat;
        let mut distinct = false;
        if let Some(active_id) = self.stored.active.clone()
            && let Some(tab) = self.stored.tab_mut(&active_id)
        {
            tab.thread = None;
            distinct = tab.is_distinct();
        }
        if !distinct && let Some(project) = self.project_id() {
            self.stored.open.remove(&project);
        }
        self.follow();
        self.leave_terminals();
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
        crate::motion::follow_system();
        if let Some(old) = self.text_scale {
            let new = text_size::scale();
            if new != old {
                crate::zoom::follow_text_size(&self.ctx, new);
                self.text_scale = Some(new);
            }
        }
    }

    /// The taskbar shows the active project and how many threads of this window need the person.
    fn keep_title(&mut self, ctx: &egui::Context) {
        let waiting = self.waiting_threads();
        let active_label = self.stored.active.as_deref().map(|id| self.tab_label(id)).filter(|label| !label.is_empty());
        let base = match active_label {
            Some(label) => format!("{label} — Slop Factory"),
            None => "Slop Factory".to_owned(),
        };
        let title = if waiting > 0 { format!("({waiting}) {base}") } else { base };
        if self.told_title != title {
            self.told_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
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
        let focused = self.ctx.input(|input| input.focused) || self.browser.active;
        self.keep_limits(focused);
        self.keep_today(focused);
        // Memory and processor in the bottom bar, less often while nobody looks at them.
        let look = if focused { 2_000 } else { 5_000 };
        if self.connected && self.now - self.host_asked >= look {
            self.host_asked = self.now;
            self.ask("server.getHostResources", json!({}), Topic::Host);
        }
        if self
            .notice
            .as_ref()
            .is_some_and(|(words, since)| self.now - since > if words == SAVED { 2_000 } else { 8_000 })
        {
            self.notice = None;
        }
        // Counters of running threads move each second; the rest can wait for the next look at the computer.
        let counts = self.shell.threads.values().any(Thread::is_running);
        let wait = if counts { 1_000 - self.now.rem_euclid(1_000) } else { look };
        self.ctx.request_repaint_after(Duration::from_millis(wait as u64));
    }

    /// The old chat sits on the right, so its left edge is the one that moves.
    fn old_chat_edge(&mut self, ui: &mut Ui, chat: Rect) {
        let edge = Rect::from_min_max(chat.min - egui::vec2(3.0, 0.0), pos2(chat.left() + 3.0, chat.bottom()));
        let edge = ui.interact(edge, ui.scope_id().with("chat edge"), egui::Sense::drag());
        if edge.dragged() {
            self.stored.chat_width = Some((chat.width() - edge.drag_delta().x).clamp(280.0, 1200.0));
        }
        crate::reader::name(&edge, "Width of the chat");
        edge.on_hover_and_drag_cursor(egui::CursorIcon::ResizeHorizontal);
    }

    /// The old browser sits on the left. `right` is the panel beside it.
    fn old_browser_edge(&mut self, ui: &mut Ui, right: Rect, current: f32, least: f32, most: f32) {
        let edge = Rect::from_min_max(right.min - egui::vec2(3.0, 0.0), pos2(right.left() + 3.0, right.bottom()));
        let edge = ui.interact(edge, ui.scope_id().with("browser edge"), egui::Sense::drag());
        if edge.dragged() {
            self.stored.browser_width = Some((current + edge.drag_delta().x).clamp(least, most));
        }
        crate::reader::name(&edge, "Width of the browser");
        edge.on_hover_and_drag_cursor(egui::CursorIcon::ResizeHorizontal);
    }

    /// The edge between a view and the chat can be moved.
    /// The panel that ends at `ends` closes when it is pushed together.
    fn chat_edge(&mut self, ui: &mut Ui, chat: Rect, ends: f32) {
        let at = chat.right();
        let edge =
            ui.interact(viewers::edge_at(at, chat), ui.scope_id().with("chat edge"), egui::Sense::click_and_drag());
        crate::reader::name(&edge, "Width of the chat");
        viewers::edge_light(ui, &edge, at, chat);
        if let Some(mouse) = edge.interact_pointer_pos().filter(|_| edge.dragged()) {
            if ends - mouse.x < PANEL_CLOSES {
                return self.close_panel();
            }
            self.stored.chat_width = Some((mouse.x - chat.left()).clamp(crate::room::CHAT, 2400.0).round());
        } else if edge.double_clicked() {
            self.stored.chat_width = None;
        }
    }

    /// The edge between the browser and the panel left of it can be moved.
    fn browser_edge(&mut self, ui: &mut Ui, browser: Rect, least: f32, most: f32) {
        let edge = Rect::from_min_max(browser.min - egui::vec2(3.0, 0.0), pos2(browser.left() + 3.0, browser.bottom()));
        let edge = ui.interact(edge, ui.scope_id().with("browser edge"), egui::Sense::drag());
        if edge.dragged() {
            self.stored.browser_width = Some((browser.width() - edge.drag_delta().x).clamp(least, most));
        }
        crate::reader::name(&edge, "Width of the browser");
        edge.on_hover_and_drag_cursor(egui::CursorIcon::ResizeHorizontal);
    }

    /// What happened, above the Settings gear. Returns the edge for any notice stacked above it.
    pub fn show_notice(&mut self, ui: &mut Ui, area: Rect) -> f32 {
        let bottom = area.bottom() - FOOTER - 8.0;
        let hidden = egui::Id::unique("dismissed status");
        let shown = ui.scope_id().with("shown notice");
        if self.connected && self.update_check_notice().is_none() {
            ui.data_mut(|data| data.remove::<egui::Id>(hidden));
        }
        let (words, since) = match (&self.notice, self.update_check_notice()) {
            (Some((words, since)), _) => (words.as_str(), *since),
            (None, Some((words, since))) => (words, since),
            (None, None) if !self.connected => ("Connecting to the server…", 0),
            (None, None) => {
                ui.data_mut(|data| data.remove::<egui::Id>(shown));
                return bottom;
            }
        };
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("notice")));
        let text = theme::sm(theme::text()).wrap(&painter, words, 420f32.min(area.width() - 80.0));
        let saved = words == SAVED;
        let sides = if saved { 72.0 } else { 52.0 };
        let size = text.size() + egui::vec2(sides, 20.0);
        let id = egui::Id::unique(("notice slide", words, since));
        if self.notice.is_none() && ui.data(|data| data.get_temp::<egui::Id>(hidden)) == Some(id) {
            ui.data_mut(|data| data.remove::<egui::Id>(shown));
            return bottom;
        }
        let rect = notice_rect(area, bottom, size);
        let was_shown = ui.data(|data| data.get_temp::<egui::Id>(shown)) == Some(id);
        let (pressed, clicked, pos) = ui.input(|i| {
            let p = &i.pointer;
            (p.any_pressed(), p.any_click(), p.interact_pos())
        });
        if was_shown && pressed && pos.is_none_or(|at| !rect.contains(at)) {
            if self.notice.take().is_none() {
                ui.data_mut(|data| data.insert_temp(hidden, id));
            }
            ui.data_mut(|data| data.remove::<egui::Id>(shown));
            return bottom;
        }
        ui.data_mut(|data| data.insert_temp(shown, id));
        theme::float(&painter, rect, 12.0);
        let left = if saved { 36.0 } else { 16.0 };
        let mut above = ui.new_child(egui::UiBuilder::new().layer_id(painter.layer_id()).max_rect(rect));
        above.set_clip_rect(rect.intersect(area));
        above.interact(rect, id.with("card"), egui::Sense::click());
        theme::selectable(&above, rect.min + egui::vec2(left, 10.0), text, theme::text(), id.with("text"));
        if saved {
            theme::icons::CIRCLE_CHECK.at(&painter, rect.min + egui::vec2(12.0, 12.0), 16.0, theme::info_text());
        }
        let cross = crate::bar::square(rect.right() - 32.0, rect.center().y - 12.0, 24.0);
        let dismiss = crate::bar::icon_button(&above, cross, "Dismiss", theme::icons::X, 14.0, theme::muted());
        let tapped_inside = was_shown && clicked && pos.is_some_and(|at| rect.contains(at));
        if dismiss.clicked() || tapped_inside {
            if self.notice.take().is_none() {
                ui.data_mut(|data| data.insert_temp(hidden, id));
            }
            ui.data_mut(|data| data.remove::<egui::Id>(shown));
            ui.ctx().request_repaint();
        }
        rect.top() - 8.0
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
        let top = area.center().y - if area.height() > 460.0 { 10.0 } else { 90.0 };
        let painter = ui.painter().clone();
        let middle = |look: theme::Type, words: &str, y: f32| {
            let words = look.lay(&painter, words, 440.0);
            painter.galley(pos2(area.center().x - words.size().x / 2.0, y), words, look.color);
        };
        if area.height() > 460.0 && crate::look::current().mascot {
            crate::mascot::paint(ui, pos2(area.center().x, top - 92.0), 176.0, crate::mascot::Scene::Lock);
        }
        middle(theme::hero(theme::text()), "Connect to Slop Factory", top - 4.0);
        middle(theme::sm(theme::muted()), "Start the server and paste the link that it prints.", top + 38.0);
        let mut go = false;
        if let Page::SignIn { link, problem, answer } = &mut self.page {
            let field = Rect::from_min_size(pos2(left, top + 76.0), egui::vec2(400.0, 40.0));
            theme::fill(&painter, field, 11.0, theme::typing());
            theme::outline_of(&painter, field, 11.0, 1.5, theme::focus_line());
            let edit = egui::TextEdit::singleline(link)
                .id(field_id(ui, "link"))
                .frame(egui::Frame::NONE)
                .hint_text("http://127.0.0.1:13773/pair#token=…");
            let typed = ui.put(field.shrink2(egui::vec2(12.0, 10.0)), edit);
            if ui.memory(|memory| memory.focused().is_none()) && !typed.lost_focus() {
                typed.request_focus();
            }
            go = typed.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            if answer.is_some() {
                theme::sm(theme::muted()).at(&painter, pos2(left, top + 128.0), "Connecting…");
            } else if let Some(problem) = problem {
                let text = theme::sm(theme::error_text()).wrap(&painter, problem, 400.0);
                painter.galley(pos2(left, top + 128.0), text, theme::error_text());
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
        // The windows of the system stay where they are, and the pages come along.
        std::mem::swap(&mut self.browser.window, &mut other.browser.window);
        self.stored.take_place_of(&mut other.stored);
    }

    /// The window closes, or the whole program ends.
    pub fn leave(&mut self) {
        self.settle_page_tabs();
        for tab in self.browser.tabs.keys().cloned().collect::<Vec<_>>() {
            self.withdraw_tab(&tab);
        }
        self.browser.close_all();
        // Another program can have this folder open, and then its state counts and not the one read here.
        if !self.brought {
            (self.client, self.inside) = (None, None);
            return;
        }
        // What was typed is safe on the disk before anything else can take its time.
        self.note_unsent();
        let _ = self.stored.save();
        self.save_edits();
        self.put_sides_away(|_| false);
        self.sides.values_mut().for_each(|side| side.settle());
        self.put_sides_away(|_| false);
        self.put_all_panes_away();
        self.settle();
        self.note_unsent();
        if let Err(error) = self.stored.save() {
            eprintln!("The state of the window was not saved: {error}");
        }
        self.close_log();
        if !self.is_guest {
            self.end_log(Instant::now() + LAST_LOG);
        }
        self.client = None;
        // The server inside ends its agents and terminals before the program does.
        self.inside = None;
    }

    /// Wears the look the person chose, in this window and in all others.
    fn keep_look(&mut self, ctx: &egui::Context) {
        match crate::look::chosen() {
            Some(choice) if choice != self.stored.look => self.stored.look = choice,
            Some(_) => {}
            None => crate::look::choose(self.stored.look.clone()),
        }
        let dark = ctx.system_theme() != Some(egui::Theme::Light);
        crate::look::wear(crate::look::Look::of(&self.stored.look, dark));
        let now = crate::look::worn();
        if std::mem::take(&mut self.new_letters) {
            crate::look::letters_changed();
        }
        if self.dressed != Some(now) {
            self.dressed = Some(now);
            self.new_letters = true;
            theme::letter(ctx);
            theme::dress(ctx);
            ctx.request_repaint();
        }
    }

    /// Draws the window. If that fails the program goes on, with the server and the agents in it.
    pub fn window(&mut self, ui: &mut Ui) {
        self.keep_look(ui.ctx());
        self.follow_advanced();
        self.follow_dictation();
        self.share_screen_asks();
        if ui.ctx().text_edit_focused() {
            ui.input(crate::sounds::hear_keys);
        }
        if let Err(file) = self.speech.poll(ui.ctx())
            && !file.is_some_and(|path| self.open_document(&path))
        {
            self.say("Could not play the audio. Check the file or the voice of the computer.");
        }
        if safe::tried(|| self.whole_window(ui)).is_none() {
            // The state it failed in can fail again, so that is not tried without a net either.
            safe::tried(|| self.picture_failed());
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        self.show_drag_preview(ui.ctx());
        crate::hands::show(ui.ctx());
    }

    fn picture_failed(&mut self) {
        let now = clock::now();
        let (count, last) = self.failed;
        self.failed = (if now - last < 3_000 { count + 1 } else { 1 }, now);
        match self.failed.0 {
            1 => self.say("Something went wrong, and it is tried again."),
            // What lies over the window is closed first, and the thread after it.
            2 => {
                (self.sheet, self.find, self.enlarged, self.icon_picker) = (None, None, None, None);
                (self.new_project, self.question, self.rewind, self.renaming) = (None, None, None, None);
                self.welcome = None;
                self.palette = Palette::default();
                self.switcher = None;
                self.update.open = false;
                self.file_picker = Default::default();
                self.stored.floating.aside = true;
            }
            3 => {
                self.show_draft();
                self.say("This thread could not be shown, so it was closed. Nothing in it is lost.");
            }
            _ => {}
        }
    }

    fn whole_window(&mut self, ui: &mut Ui) {
        #[cfg(test)]
        assert!(self.open.as_deref() != Some(tests::FAILS));
        self.tell_status();
        self.hear_inside();
        self.listen();
        self.hear_pages(ui.ctx());
        self.hear_files_page(ui.ctx());
        self.offer_tabs();
        self.keep_time();
        self.keep_text_size();
        self.hear_activity();
        self.follow_upstream();
        self.hear_folder_choice();
        self.settle_stopped();
        let did = |event: &egui::Event| !matches!(event, egui::Event::WindowFocused(_) | egui::Event::PointerGone);
        let active = ui.input(|input| input.focused && input.events.iter().any(did)) || self.browser.active;
        self.read_open(ui.input(|input| input.focused) || self.browser.active, active);
        self.keep_log(active);
        self.keep_tips(ui);
        self.keep_title(ui.ctx());
        let area = ui.max_rect();
        crate::scene::keep(ui.ctx());
        crate::scene::page(ui.painter(), area);
        if let Page::Starting(problem) = &self.page {
            use crate::mascot::Scene;
            match problem.clone() {
                Some(problem) => {
                    crate::mascot::state(ui, area, Scene::Oops, "The server could not start", &problem);
                }
                None => crate::light::loading(ui, area, "Starting the factory…"),
            }
            self.hide_pages();
            return;
        }
        if matches!(self.page, Page::SignIn { .. }) {
            self.sign_in_page(ui);
            self.hide_pages();
            self.remember(ui);
            return;
        }
        crate::copied::begin(ui.ctx());
        self.keep_zoom(ui);
        self.box_key_pressed(ui);
        self.switcher_keys(ui);
        self.peek_begin(ui);
        self.cover_keyboard(ui);
        crate::keyboard::letter_keys(ui);
        self.watch_keyboard(ui);
        self.keys(ui);
        self.drawn_side = None;
        self.settle_sides();
        self.settle_panel();
        self.settle_panes();
        let window = area;
        let (tabs, area) = area.split_top_bottom_at_y(area.top() + self.top_height());
        self.measure_room(area.width() - self.rail_width());
        let side = if self.has_list() { self.list_width() } else { 0.0 };
        let (rail, rest) = area.split_left_right_at_x(area.left() + self.rail_width());
        let (left, middle) = rest.split_left_right_at_x(rest.left() + side);
        let old_chrome = crate::look::current().old_chrome;
        let (middle, foot) = if old_chrome {
            middle.split_top_bottom_at_y((middle.bottom() - FOOTER).max(middle.top()))
        } else {
            (middle, Rect::NOTHING)
        };
        let browser_shown = self.browser_shown();
        let views_shown = self.viewers.shown();
        let terminals = self.terminals.shown;
        // A question of the agent needs room above the box.
        let asks = self.conversation.open_request().is_some_and(|request| request.kind == "user_input");
        let above = middle.height() - if asks { 330.0 } else { 200.0 };
        let strip = if terminals { self.terminals.height.min(above).max(60.0) } else { 0.0 };
        let (middle, strip) = middle.split_top_bottom_at_y(middle.bottom() - strip);
        let narrow = self.is_narrow();
        let browser_full =
            browser_shown && (self.browser.full || (narrow && (!views_shown || self.area == Area::Browser)));
        let views_full = views_shown && !browser_full && (self.viewers.full || narrow);
        let has_column = !views_shown && self.column().is_some();
        let usual_chat = (middle.width() * 0.48).min(640.0);
        self.usual_chat = usual_chat;
        let mut browser_bounds = None;
        let (browser_rect, views_rect, chat, column) = if old_chrome && browser_full {
            (Some(middle), None, middle.with_min_x(middle.right()), None)
        } else if old_chrome && views_full {
            (None, Some(middle), middle.with_min_x(middle.right()), None)
        } else if old_chrome && browser_shown && (views_shown || has_column) {
            // Left to right: Browser | Views (or Side chat) | Main chat.
            let least = if middle.width() >= crate::room::VIEWS * 2.0 + crate::room::CHAT {
                crate::room::VIEWS
            } else {
                ((middle.width() - crate::room::CHAT) / 2.0).max(120.0)
            };
            let most_chat = (middle.width() - least * 2.0).max(crate::room::CHAT);
            let chat_w = self.stored.chat_width.unwrap_or(420.0).min(most_chat).max(crate::room::CHAT);
            let (left_of_chat, chat) = middle.split_left_right_at_x((middle.right() - chat_w).round());
            let avail = left_of_chat.width();
            let most_browser = (avail - least).max(least);
            let default_browser =
                if has_column { self.stored.side_width.map_or(avail * 0.5, |side| avail - side) } else { avail * 0.5 };
            let browser_w = self.stored.browser_width.unwrap_or(default_browser).clamp(least, most_browser);
            let (browser, right) = left_of_chat.split_left_right_at_x((left_of_chat.left() + browser_w).round());
            browser_bounds = Some((least, most_browser));
            if views_shown {
                (Some(browser), Some(right), chat, None)
            } else {
                (Some(browser), None, chat, Some(right))
            }
        } else if old_chrome && browser_shown {
            let most = (middle.width() - crate::room::VIEWS).max(crate::room::CHAT);
            let chat_w = self.stored.chat_width.unwrap_or(420.0).min(most).max(crate::room::CHAT);
            let (browser, chat) = middle.split_left_right_at_x((middle.right() - chat_w).round());
            (Some(browser), None, chat, None)
        } else if old_chrome && views_shown {
            let most = (middle.width() - crate::room::VIEWS).max(crate::room::CHAT);
            let chat_w = self.stored.chat_width.unwrap_or(420.0).min(most).max(crate::room::CHAT);
            let (views, chat) = middle.split_left_right_at_x((middle.right() - chat_w).round());
            (None, Some(views), chat, None)
        } else if browser_full {
            (Some(middle), None, middle.with_max_x(middle.left()), None)
        } else if views_full {
            (None, Some(middle), middle.with_max_x(middle.left()), None)
        } else if browser_shown && (views_shown || has_column) {
            // Left to right: Main chat | Views (or Side chat) | Browser.
            let least = if middle.width() >= crate::room::VIEWS * 2.0 + crate::room::CHAT {
                crate::room::VIEWS
            } else {
                ((middle.width() - crate::room::CHAT) / 2.0).max(120.0)
            };
            let most_chat = (middle.width() - least * 2.0).max(crate::room::CHAT);
            let chat_w = self.stored.chat_width.unwrap_or(usual_chat).min(most_chat).max(crate::room::CHAT);
            let (chat, beside) = middle.split_left_right_at_x((middle.left() + chat_w).round());
            let avail = beside.width();
            let most_browser = (avail - least).max(least);
            let default_browser =
                if has_column { self.stored.side_width.map_or(avail * 0.5, |side| avail - side) } else { avail * 0.5 };
            let browser_w = self.stored.browser_width.unwrap_or(default_browser).clamp(least, most_browser);
            let (right, browser) = beside.split_left_right_at_x((beside.right() - browser_w).round());
            browser_bounds = Some((least, most_browser));
            if views_shown {
                (Some(browser), Some(right), chat, None)
            } else {
                (Some(browser), None, chat, Some(right))
            }
        } else if browser_shown {
            let most = (middle.width() - crate::room::VIEWS).max(crate::room::CHAT);
            let chat_w = self.stored.chat_width.unwrap_or(usual_chat).min(most).max(crate::room::CHAT);
            let (chat, browser) = middle.split_left_right_at_x((middle.left() + chat_w).round());
            (Some(browser), None, chat, None)
        } else if views_shown {
            let most = (middle.width() - crate::room::VIEWS).max(crate::room::CHAT);
            let chat_w = self.stored.chat_width.unwrap_or(usual_chat).min(most).max(crate::room::CHAT);
            let (chat, views) = middle.split_left_right_at_x((middle.left() + chat_w).round());
            (None, Some(views), chat, None)
        } else {
            let (chat, column) = self.split_for_column(middle);
            (None, None, chat, column)
        };
        let away = self.slide_column(ui, column);
        let (header, content) = chat.split_top_bottom_at_y(middle.top() + HEADER);
        self.pictures.take_loaded(ui.ctx());
        self.want_project_icons();
        self.take_files(ui);
        self.take_commands();
        // A quick click is pressed and let go between two pictures.
        let pressed = ui.input(|input| {
            input.events.iter().rev().find_map(|event| match event {
                egui::Event::PointerButton { pos, pressed: true, .. } => Some(*pos),
                _ => None,
            })
        });
        let over = rest.with_max_x(rest.left() + self.list_width());
        if let Some(at) = pressed {
            let overlay = self.is_over_float(at) || self.is_over_list(at, over);
            self.area = if overlay || column.is_some_and(|it| it.contains(at)) {
                Area::Chat
            } else if terminals && strip.contains(at) {
                Area::Terminal
            } else if browser_rect.is_some_and(|it| it.contains(at)) {
                Area::Browser
            } else if views_rect.is_some_and(|it| it.contains(at)) {
                Area::View
            } else if chat.contains(at) || self.area == Area::Browser {
                Area::Chat
            } else {
                self.area
            };
            if browser_shown && self.area != Area::Browser {
                self.browser.keep_out();
                self.take_keyboard_back();
            }
        }
        let shades = self.shades();
        if tabs.height() > 0.0 {
            self.top_tabs(ui, tabs);
        } else {
            self.rail(ui, rail);
        }
        if side > 0.0 {
            self.sidebar(ui, left);
        }
        self.list_edge(ui, rest.left(), area);
        self.end_lost_rename();
        if old_chrome {
            shades.paint_old_band(ui.painter(), middle);
        }
        if let Some(browser) = browser_rect {
            self.browser_panel(ui, browser);
        }
        if let Some(views) = views_rect {
            let id = ui.scope_id().with("views beside the chat");
            let shown = crate::motion::shows(ui.ctx(), id, true, crate::motion::PAGE);
            let opacity = ui.opacity();
            ui.multiply_opacity(shown);
            self.view_panel(ui, views);
            ui.set_opacity(opacity);
            if let (Some(browser), Some((least, most))) = (browser_rect, browser_bounds) {
                if old_chrome {
                    viewers::border(ui, views, shades.band_line);
                    self.old_browser_edge(ui, views, browser.width(), least, most);
                } else {
                    viewers::border(ui, browser, shades.band_line);
                    self.browser_edge(ui, browser, least, most);
                }
            }
        }
        self.finish_thread_drag(ui, content);
        let grid = self.is_multi_chat() || self.panes_settling(ui);
        if chat.width() > 0.0 {
            if grid {
                self.header(ui, header);
                self.draw_multi_chat(ui, content);
            } else {
                self.note_single_view(ui);
                self.header(ui, header);
                let box_top = content.bottom() - self.room;
                let since = crate::motion::mark(ui);
                if self.open.is_none() && !self.is_launching() {
                    self.timeline.paint_old(ui, content, true);
                } else {
                    self.timeline(ui, content.with_max_y(box_top), self.room);
                    self.run_clicked();
                }
                self.room = self.composer(ui, content);
                if self.open.is_some() {
                    self.turn_map(ui, chat);
                    self.broken_bar(ui, content);
                }
                // The field that searches the thread keeps the top.
                let find = if self.find.is_some() { 46.0 } else { 0.0 };
                self.speech.bar(ui, content.with_min_y(content.top() + find));
                let within = content.with_max_x(middle.right());
                crate::motion::slide(ui.ctx(), ui.layer_id(), since, egui::vec2(away, 0.0), within);
            }
            if old_chrome {
                if browser_rect.is_some() || views_rect.is_some() {
                    viewers::border(ui, chat, shades.band_line);
                    self.old_chat_edge(ui, chat);
                }
            } else {
                let beside = views_rect.or(browser_rect.filter(|_| column.is_none()));
                if let Some(beside) = beside {
                    viewers::border(ui, beside, shades.band_line);
                    self.chat_edge(ui, chat, beside.right());
                }
            }
        }
        let between = browser_rect.is_some() && column.is_some();
        self.side_column(ui, column, middle, between);
        if let (Some(browser), Some(col), Some((least, most))) = (browser_rect, column, browser_bounds) {
            if old_chrome {
                self.old_browser_edge(ui, col, browser.width(), least, most);
            } else {
                viewers::border(ui, browser, shades.band_line);
                self.browser_edge(ui, browser, least, most);
                self.chat_edge(ui, chat.with_max_x(col.left()), browser.right());
            }
        }
        if terminals {
            self.terminal_strip(ui, strip);
        }
        if old_chrome {
            self.old_footer(ui, foot);
        }
        if chat.width() > 0.0 && !grid {
            self.agent_note(ui, content);
            self.floating_chat(ui, content, content);
        }
        self.show_drop(ui, content);
        self.draw_thread_drag(ui);
        self.list_over_chat(ui, over);
        self.clone_cards(ui, content);
        let above_notice = self.show_notice(ui, area);
        self.zoom_notice(ui, area, above_notice);
        self.screen_card(ui, area);
        self.find_bar(ui, content);
        self.follow_sign_in();
        self.sheet_window(ui);
        self.welcome_window(ui);
        self.choose_project(ui);
        self.palette_window(ui);
        self.file_picker_window(ui);
        self.add_project_window(ui);
        self.icon_window(ui);
        self.idea_window(ui);
        self.enlarged_picture(ui);
        self.ask_question(ui);
        self.update_window(ui);
        self.rewind_window(ui);
        self.peek_overlay(ui, window);
        crate::copied::show(ui);
        if self.speech.read_here(ui).is_err() {
            self.say("Could not read this aloud.");
        }
        self.follow_thread_links(ui.ctx());
        let kept: Vec<String> = self.sides.keys().filter(|id| self.keeps_side(id)).cloned().collect();
        self.put_sides_away(|id| kept.iter().any(|kept| kept == id));
        self.put_panes_away();
        crate::lens::take_rest(ui.ctx());
        // A side chat is drawn in the picture of its window.
        self.placed.clear();
        let page = self.place_pages(ui);
        let page = self.place_files_page(ui).or(page);
        self.finish_taking(ui.ctx());
        crate::motion::layers(ui.ctx(), page);
        self.note_keyboard(ui);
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

/// A window whose server is the test, for the tests of all parts.
#[cfg(test)]
pub mod fake {
    use super::*;
    use crate::client::Order;

    pub struct Wire {
        orders: tokio::sync::mpsc::UnboundedReceiver<Order>,
        _events: mpsc::Sender<Event>,
        /// What the window asked for and got no answer to.
        pub open: Vec<(u64, String, Value)>,
    }

    impl Wire {
        /// The payload of the only open question of this kind, with its number.
        pub fn asked(&mut self, tag: &str) -> (u64, Value) {
            while let Ok(order) = self.orders.try_recv() {
                match order {
                    Order::Request { id, tag, payload } => self.open.push((id, tag, payload)),
                    Order::Cancel(id) => self.open.retain(|(known, ..)| *known != id),
                    Order::Heard(_) => {}
                }
            }
            let place = self.open.iter().position(|(_, known, _)| *known == tag);
            let (id, _, payload) = self.open.remove(place.unwrap_or_else(|| panic!("{tag} was not asked for")));
            (id, payload)
        }

        /// Whether a command of this type was asked for since the last question.
        pub fn has_asked(&mut self, tag: &str, kind: &str) -> bool {
            while let Ok(order) = self.orders.try_recv() {
                if let Order::Request { id, tag, payload } = order {
                    self.open.push((id, tag, payload));
                }
            }
            let before = self.open.len();
            self.open.retain(|(_, known, payload)| *known != tag || payload["type"] != kind);
            self.open.len() < before
        }

        /// The next command, without those that only say what the person has seen.
        pub fn command(&mut self) -> (u64, Value) {
            loop {
                let (id, payload) = self.asked("orchestration.dispatchCommand");
                if payload["type"] != "thread.visit" {
                    return (id, payload);
                }
            }
        }
    }

    /// Two projects, `p` in `/p` with the threads `a` and `b`, and `q` in `/q` with the thread `c`.
    pub fn window() -> (App, Wire) {
        let mut app = App::with(&egui::Context::default(), Stored::default(), String::new());
        let (client, orders, events) = Client::for_test();
        (app.client, app.connected, app.page, app.brought) = (Some(client), true, Page::Main, true);
        let project = |id: &str| json!({ "id": id, "title": id, "workspaceRoot": format!("/{id}") });
        let model = json!({ "instanceId": "i", "model": "m" });
        let thread = |id: &str, project: &str| json!({ "id": id, "projectId": project, "modelSelection": model, "runtimeMode": "full-access", "lineage": {} });
        app.shell.apply(json!({ "kind": "snapshot", "snapshot": {
            "projects": [project("p"), project("q")], "threads": [thread("a", "p"), thread("b", "p"), thread("c", "q")],
        } }));
        app.stored.tabs = vec![ProjectTab::of("p"), ProjectTab::of("q")];
        app.go_to_thread("a");
        (app, Wire { orders, _events: events, open: Vec::new() })
    }
}

#[cfg(test)]
pub mod tests {
    use super::fake::window;
    use super::*;
    use crate::viewers::View;

    /// The id of a thread whose window cannot be drawn.
    pub const FAILS: &str = "a thread that fails";

    fn failed() -> Result<Value, String> {
        Err("No.".into())
    }

    #[test]
    fn a_window_that_cannot_be_drawn_closes_the_thread_and_goes_on() {
        let (mut app, _wire) = window();
        let ctx = app.ctx.clone();
        let draw = |app: &mut App| {
            ctx.run_ui(egui::RawInput::default(), |ui| {
                theme::install(ui.ctx());
                app.window(ui);
            })
            .textures_delta
            .clear();
        };
        draw(&mut app);
        draw(&mut app);
        app.open = Some(FAILS.into());
        app.stored.set_draft("a", "kept".into());
        (0..3).for_each(|_| draw(&mut app));
        assert_eq!(app.open, None);
        assert_eq!(app.failed.0, 3);
        draw(&mut app);
        assert_eq!(app.failed.0, 3);
        assert_eq!(app.stored.draft("a"), "kept");
    }

    #[test]
    fn a_message_that_fails_comes_back_below_newer_words() {
        let (mut app, mut wire) = window();
        let record = json!({ "contextId": "c1", "kind": "review-comment", "text": "why" });
        app.stored.records.insert("c1".into(), record.clone());
        app.stored.set_draft("a", "look [x](t3-context://v1/review-comment/c1)".into());
        app.send(false);
        let (id, sent) = wire.command();
        assert_eq!(sent["context"]["records"][0], record);
        assert_eq!(app.stored.draft("a"), "");
        // The state is written down meanwhile, which drops records that no draft names.
        app.note_unsent();
        app.stored.save().unwrap();
        assert!(app.stored.records.is_empty());
        app.stored.set_draft("a", "newer".into());
        app.finish(id, failed());
        assert_eq!(app.stored.draft("a"), "newer\n\nlook [x](t3-context://v1/review-comment/c1)");
        assert_eq!(app.stored.records["c1"], record);
    }

    #[test]
    fn nothing_that_was_typed_is_lost_without_a_server() {
        let (mut app, _wire) = window();
        app.stored.replies.insert("a".into(), json!({ "contextId": "response_1", "label": "Yes" }));
        app.stored.set_draft("a", "words".into());
        app.client = None;
        app.send(false);
        assert_eq!(app.stored.draft("a"), "words");
        assert_eq!(app.stored.replies["a"]["label"], "Yes");
    }

    #[test]
    fn what_is_under_way_when_the_connection_ends_comes_back() {
        let (mut app, mut wire) = window();
        app.stored.set_draft("a", "words".into());
        app.send(false);
        wire.command();
        app.settle();
        assert_eq!(app.stored.draft("a"), "words");
        assert!(!app.waits());
    }

    fn asks(app: &mut App, kind: &str) {
        let questions = json!([{ "id": "q1", "question": "Which?" }, { "id": "q2", "question": "And?" }]);
        let request = json!({ "id": "r1", "kind": kind, "status": "pending", "questions": questions });
        let thread = json!({ "id": "a", "projectId": "p", "lineage": {} });
        let projection = json!({ "thread": thread, "runtimeRequests": [request] });
        let _ = app.conversation.apply(json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": projection }));
    }

    #[test]
    fn a_draft_is_no_answer_and_typed_answers_are_kept() {
        let (mut app, mut wire) = window();
        app.stored.set_draft("a", "my draft".into());
        asks(&mut app, "user_input");
        assert!(!app.has_text());
        app.stored.set_draft(&app.box_key(), "first".into());
        app.send(false);
        // Another window takes the answer over in the middle of the questions.
        let (mut other, _wire) = window();
        other.stored.copy_unsent(&app.stored, "a");
        assert_eq!(other.stored.answers, app.stored.answers);
        app.stored.set_draft(&app.box_key(), "second".into());
        app.send(false);
        let (id, sent) = wire.command();
        assert_eq!(sent["answers"], json!({ "q1": "first", "q2": "second" }));
        app.finish(id, failed());
        app.send(false);
        assert_eq!(wire.command().1["answers"], sent["answers"]);
        assert_eq!(app.stored.draft("a"), "my draft");
        // Words for a question that is gone are not.
        app.stored.set_draft(&app.box_key(), "late".into());
        app.stored.end_answers("a", None);
        assert_eq!(app.stored.draft("a"), "my draft\n\nlate");
    }

    #[test]
    fn files_that_come_back_are_asked_for_until_they_are_here() {
        let (mut app, mut wire) = window();
        let file = json!({ "id": "f", "name": "a.png" });
        app.rewound("a", "words", vec![file.clone()], Vec::new());
        let (id, _) = wire.asked("assets.createUrl");
        app.finish(id, Err(client::LOST.into()));
        assert_eq!(app.stored.restoring["a"], [file]);
        assert!(app.files_to_send().is_err());
        app.fetch_restoring();
        let (id, _) = wire.asked("assets.createUrl");
        app.finish(id, failed());
        assert!(app.files_to_send().is_err());
    }

    #[test]
    fn what_comes_back_does_not_mix_with_a_waiting_message() {
        let (mut app, mut wire) = window();
        app.stored.set_draft("a", "failed".into());
        app.send(false);
        let (id, _) = wire.command();
        app.stored.editing.insert("a".into(), crate::drafts::Editing { run: "r".into(), before: "draft".into() });
        app.stored.set_draft("a", "waiting".into());
        app.finish(id, failed());
        assert_eq!(app.stored.draft("a"), "waiting");
        assert_eq!(app.stored.editing["a"].before, "draft\n\nfailed");
        // Another window takes all of it over as it is.
        let (mut other, _wire) = window();
        other.adopt(&mut app);
        assert_eq!(other.stored.draft("a"), "waiting");
        assert_eq!(other.stored.editing["a"].before, "draft\n\nfailed");
    }

    #[test]
    fn a_new_thread_does_not_take_the_person_away_from_another() {
        let (mut app, mut wire) = window();
        app.show_draft();
        let model = ModelSelection { instance_id: "i".into(), model: "m".into(), options: None };
        app.composer.put_choices("new:p", Some(model), None, None);
        app.stored.set_draft("new:p", "start".into());
        app.send(false);
        let (id, _) = wire.asked("orchestration.launchThread");
        app.show_thread("b");
        app.finish(id, Ok(json!({ "threadId": "a" })));
        assert_eq!(app.open.as_deref(), Some("b"));
    }

    #[test]
    fn a_new_project_does_not_take_the_person_away() {
        let (mut app, _wire) = window();
        let topic = || Topic::NewProject { id: "q".into(), page: "a".into() };
        app.show_thread("b");
        app.conclude(topic(), Ok(Value::Null));
        assert_eq!(app.open.as_deref(), Some("b"));
        app.show_thread("a");
        app.conclude(topic(), Ok(Value::Null));
        assert_eq!(app.stored.active.as_deref(), Some("q"));
    }

    #[test]
    fn words_typed_while_a_thread_starts_go_along_with_it() {
        let (mut app, mut wire) = window();
        app.show_draft();
        app.stored.set_draft("new:p", "start".into());
        app.send(false);
        app.stored.set_draft("new:p", "and then".into());
        let (id, _) = wire.asked("orchestration.launchThread");
        app.finish(id, Ok(json!({ "threadId": "a" })));
        assert_eq!(
            (app.open.as_deref(), app.stored.draft("a"), app.stored.draft("new:p")),
            (Some("a"), "and then", "")
        );
    }

    #[test]
    fn a_new_thread_starts_with_the_model_of_the_open_one_and_the_usual_access() {
        let (mut app, mut wire) = window();
        app.show_draft();
        assert_eq!(app.chosen_model().model, "m");
        app.change_mode("approval-required");
        app.stored.set_draft("new:p", "start".into());
        app.send(false);
        let (id, sent) = wire.asked("orchestration.launchThread");
        assert_eq!(sent["runtimeMode"], "approval-required");
        assert_eq!(app.chosen_mode(), "full-access");
        // What could not be sent has its access again.
        app.finish(id, failed());
        assert_eq!(app.chosen_mode(), "approval-required");
        // Words that were typed keep what was chosen for them, and an empty page starts over.
        app.show_thread("b");
        app.show_draft();
        assert_eq!(app.chosen_mode(), "approval-required");
        app.stored.set_draft("new:p", String::new());
        app.show_thread("b");
        app.show_draft();
        assert_eq!(app.chosen_mode(), "full-access");
    }

    #[test]
    fn an_open_question_does_not_reset_a_draft_that_waits() {
        let (mut app, _wire) = window();
        app.show_draft();
        app.change_mode("approval-required");
        app.stored.set_draft("new:p", "careful".into());
        app.show_thread("a");
        asks(&mut app, "user_input");
        app.show_draft();
        assert_eq!((app.chosen_mode().as_str(), app.stored.draft("new:p")), ("approval-required", "careful"));
    }

    #[test]
    fn a_closed_window_leaves_its_further_answers() {
        let of = |picked: &[&str], question: usize| {
            let picked: serde_json::Map<_, _> = picked.iter().map(|id| ((*id).to_owned(), json!([id]))).collect();
            serde_json::from_value::<crate::drafts::Answers>(json!({ "picked": picked, "question": question })).unwrap()
        };
        let ((mut first, _one), (mut second, _two)) = (window(), window());
        let key = crate::drafts::answer_key("a", "r1");
        first.stored.answers.insert(key.clone(), of(&["q1"], 0));
        second.stored.answers.insert(key.clone(), of(&["q1", "q2"], 2));
        first.adopt(&mut second);
        assert_eq!(first.stored.answers[&key], of(&["q1", "q2"], 2));
    }

    #[test]
    fn a_thread_comes_back_from_the_archive() {
        let (mut app, mut wire) = window();
        app.settle_open();
        assert_eq!(app.open.as_deref(), Some("a"));
        assert_eq!(wire.command().1["type"], "thread.settle");
        assert!(app.undo_last());
        assert_eq!(wire.command().1["type"], "thread.unsettle");
        assert!(!app.undo_last());
        app.settle_open();
        assert!(app.undo.list(app.now + 6_000).is_empty());
    }

    #[test]
    fn the_log_knows_the_part_that_a_key_opened() {
        let (mut app, _wire) = window();
        let mut seen = Vec::new();
        for step in 0..5 {
            match step {
                0 => app.open_view(View::Files),
                1 => app.open_view(View::Changes),
                2 => app.toggle_terminals(),
                3 => app.toggle_terminals(),
                _ => app.show_thread("b"),
            }
            let place = app.log_place();
            seen.push(place["panel"].as_str().unwrap().to_owned());
        }
        assert_eq!(seen, ["files", "diff", "terminal", "chat", "chat"]);
    }

    #[test]
    fn a_waiting_message_is_changed_in_its_own_thread() {
        let (mut app, mut wire) = window();
        app.stored.set_draft("a", "unsent".into());
        app.stored.editing.insert("a".into(), crate::drafts::Editing { run: "r".into(), before: "unsent".into() });
        app.stored.set_draft("a", "changed".into());
        app.show_thread("b");
        app.stored.set_draft("b", "for b".into());
        app.send(false);
        let (_, sent) = wire.command();
        assert_eq!((sent["type"].as_str(), sent["threadId"].as_str()), (Some("message.dispatch"), Some("b")));
        app.show_thread("a");
        app.send(false);
        let (id, sent) = wire.command();
        assert_eq!((sent["type"].as_str(), sent["threadId"].as_str()), (Some("queued-run.edit"), Some("a")));
        assert_eq!(app.stored.draft("a"), "changed");
        app.finish(id, Ok(Value::Null));
        assert_eq!((app.stored.draft("a"), app.stored.editing.len()), ("unsent", 0));
    }

    #[test]
    fn an_answer_for_another_place_does_not_come_to_the_screen() {
        let (mut app, mut wire) = window();
        app.open_view(View::File("README.md".into()));
        let (first, asked) = wire.asked("projects.readFile");
        assert_eq!(asked["cwd"], "/p");
        app.go_to_thread("c");
        app.open_view(View::File("README.md".into()));
        let (second, asked) = wire.asked("projects.readFile");
        assert_eq!(asked["cwd"], "/q");
        app.finish(first, Ok(json!({ "contents": "of p" })));
        assert!(app.edits.is_empty());
        app.finish(second, Ok(json!({ "contents": "of q" })));
        assert_eq!(app.edits.keys().collect::<Vec<_>>(), ["/q\0README.md"]);
    }

    #[test]
    fn access_is_changed_before_the_message_goes() {
        let (mut app, mut wire) = window();
        app.change_mode("approval-required");
        let (id, _) = wire.command();
        app.stored.set_draft("a", "careful".into());
        app.send(false);
        assert_eq!(app.stored.draft("a"), "");
        // What is typed after Enter is not sent, and the message goes also when another thread is open.
        app.stored.set_draft("a", "never sent".into());
        app.show_thread("b");
        app.finish(id, Ok(Value::Null));
        let sent = wire.command().1;
        assert_eq!((sent["threadId"].as_str(), sent["text"].as_str()), (Some("a"), Some("careful")));
        app.show_thread("a");
        assert_eq!(app.stored.draft("a"), "never sent");
        app.stored.set_draft("a", String::new());
        assert_eq!(app.open_thread().unwrap().runtime_mode, "approval-required");
        // The output of a command and a side chat wait for it as well.
        app.change_mode("auto");
        let (id, _) = wire.command();
        app.send_text_to("a", "output".into());
        app.stored.set_draft("a", "/side why".into());
        app.send(false);
        app.stored.set_draft("a", "more".into());
        app.finish(id, Ok(Value::Null));
        assert_eq!(wire.command().1["text"], "output");
        let (fork, sent) = wire.command();
        assert_eq!((sent["type"].as_str(), sent["sourceThreadId"].as_str()), (Some("thread.fork"), Some("a")));
        app.finish(fork, Ok(Value::Null));
        assert_eq!(wire.command().1["text"], "why");
        assert_eq!(app.stored.draft("a"), "more");
        app.stored.set_draft("a", String::new());
        // A refused change leaves the old access on the screen and the message in the box.
        app.change_mode("full-access");
        let (id, _) = wire.command();
        app.stored.set_draft("a", "again".into());
        app.send(false);
        app.finish(id, failed());
        assert_eq!(app.stored.draft("a"), "again");
        assert_eq!(app.chosen_mode(), "auto");
    }

    #[test]
    fn a_closed_window_leaves_all_its_words_to_the_other() {
        let (mut first, _one) = window();
        let (mut second, _two) = window();
        first.stored.set_draft("a", "one".into());
        first.stored.replies.insert("a".into(), json!({ "contextId": "response_1", "label": "Yes" }));
        second.stored.set_draft("a", "two [x](t3-context://v1/review-comment/c1)".into());
        second.stored.records.insert("c1".into(), json!({ "contextId": "c1" }));
        second.stored.replies.insert("a".into(), json!({ "contextId": "response_2", "label": "No" }));
        first.adopt(&mut second);
        let text = first.stored.draft("a");
        assert!(text.starts_with("one\n\n") && text.contains("two [x]") && text.contains("[No]"), "{text}");
        first.stored.drop_old_records();
        assert_eq!(first.stored.records.keys().collect::<Vec<_>>(), ["c1", "response_2"]);
        assert_eq!(second.stored.draft("a"), "");
    }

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

    #[test]
    fn tapping_anywhere_dismisses_the_bottom_left_notice() {
        let (mut app, _wire) = window();
        theme::install(&app.ctx);
        let area = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 800.0));
        let draw = |app: &mut App, time: f64, events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(area), time: Some(time), events, ..Default::default() };
            app.ctx.clone().run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        };
        let click = |pos: egui::Pos2, pressed: bool| {
            let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
            egui::Event::PointerButton { pos, button, pressed, modifiers }
        };

        // A press on the same frame the notice appears does not dismiss it.
        app.say("Saved.");
        let away = pos2(800.0, 200.0);
        draw(&mut app, 1.0, vec![egui::Event::PointerMoved(away), click(away, true)]);
        assert!(app.notice.is_some());
        draw(&mut app, 1.1, vec![click(away, false)]);
        assert!(app.notice.is_some());

        // Tapping outside dismisses it at once.
        draw(&mut app, 1.5, vec![egui::Event::PointerMoved(away), click(away, true)]);
        assert!(app.notice.is_none());
        draw(&mut app, 1.6, vec![click(away, false)]);

        // Tapping on the notice itself also dismisses it.
        app.now += 1;
        app.say("Again.");
        draw(&mut app, 2.0, vec![]);
        draw(&mut app, 2.5, vec![]);
        let inside = pos2(40.0, area.bottom() - FOOTER - 24.0);
        draw(&mut app, 2.6, vec![egui::Event::PointerMoved(inside), click(inside, true)]);
        assert!(app.notice.is_some());
        draw(&mut app, 2.7, vec![click(inside, false)]);
        assert!(app.notice.is_none());
    }
}
