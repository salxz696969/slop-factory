//! What the server says about projects and threads, as far as the screens need it.

use crate::clock;
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

fn or_default<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(from: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(from)?.unwrap_or_default())
}

fn time<'de, D: Deserializer<'de>>(from: D) -> Result<Option<i64>, D::Error> {
    Ok(Option::<String>::deserialize(from)?.and_then(|text| clock::parse(&text)))
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Project {
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub title: String,
    #[serde(deserialize_with = "or_default")]
    pub workspace_root: String,
    pub default_model_selection: Option<ModelSelection>,
    pub project_icon: Option<Value>,
    /// The file with the icon, if the person named one.
    pub favicon_path: Option<String>,
    #[serde(deserialize_with = "time")]
    pub archived_at: Option<i64>,
}

#[derive(Clone, Debug, Default, Deserialize, serde::Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelSelection {
    pub instance_id: String,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<Value>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Pending {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    pub kind: String,
}

/// A thread as its row in the list needs it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Thread {
    pub id: String,
    pub project_id: String,
    #[serde(deserialize_with = "or_default")]
    pub title: String,
    #[serde(deserialize_with = "or_default")]
    pub provider_instance_id: String,
    #[serde(deserialize_with = "or_default")]
    pub model_selection: ModelSelection,
    #[serde(deserialize_with = "or_default")]
    pub runtime_mode: String,
    #[serde(deserialize_with = "or_default")]
    pub interaction_mode: String,
    pub branch: Option<String>,
    pub worktree_path: Option<String>,
    pub lineage: Lineage,
    pub latest_run_id: Option<String>,
    pub last_provider_usage: Value,
    #[serde(deserialize_with = "time")]
    pub latest_run_requested_at: Option<i64>,
    #[serde(deserialize_with = "time")]
    pub latest_run_started_at: Option<i64>,
    #[serde(deserialize_with = "time")]
    pub latest_run_completed_at: Option<i64>,
    #[serde(deserialize_with = "or_default")]
    pub latest_run_quiet: bool,
    #[serde(deserialize_with = "or_default")]
    pub latest_run_stop_requested: bool,
    pub active_run_id: Option<String>,
    #[serde(deserialize_with = "time")]
    pub activity_run_started_at: Option<i64>,
    pub activity_run_status: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub blocked_on_thread_wait: bool,
    #[serde(deserialize_with = "or_default")]
    pub status: String,
    pub last_error: Option<String>,
    pub last_error_class: Option<String>,
    /// Whether the thread goes on by itself when a limit is reset.
    pub limit_recovery: Value,
    pub pending_runtime_request: Option<Pending>,
    #[serde(deserialize_with = "or_default")]
    pub pending_guest_message_count: u32,
    #[serde(deserialize_with = "or_default")]
    pub pending_background_tasks: Vec<Value>,
    #[serde(deserialize_with = "or_default")]
    pub has_actionable_proposed_plan: bool,
    #[serde(deserialize_with = "time")]
    pub latest_user_message_at: Option<i64>,
    #[serde(deserialize_with = "time")]
    pub created_at: Option<i64>,
    #[serde(deserialize_with = "time")]
    pub updated_at: Option<i64>,
    #[serde(deserialize_with = "time")]
    pub archived_at: Option<i64>,
    #[serde(deserialize_with = "time")]
    pub settled_at: Option<i64>,
    pub ending: Option<Ending>,
    #[serde(deserialize_with = "time")]
    pub pinned_at: Option<i64>,
    #[serde(deserialize_with = "time")]
    pub last_visited_at: Option<i64>,
    #[serde(deserialize_with = "time")]
    pub deleted_at: Option<i64>,
    pub outside: Option<Outside>,
}

/// Where a chat is from that another program started.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Outside {
    /// The name of its program.
    pub agent: String,
    /// The folder it is listed under, and its name.
    pub group: String,
    pub name: String,
    pub project: Option<String>,
    /// An agent of this app can go on from a copy.
    pub continues: bool,
}

/// How a reply that ended normally left the work, as a small model of the server read it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Ending {
    pub run_id: String,
    /// `done`, `asks`, `unfinished` or `unknown`.
    pub kind: String,
    /// What it asks for, or what is left.
    #[serde(deserialize_with = "or_default")]
    pub why: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Lineage {
    pub parent_thread_id: Option<String>,
    pub relationship_to_parent: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub side_chat: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Approval,
    Input,
    Action,
    Request,
    Preparing,
    Working,
    Waiting,
    /// The reply ended, and the server still reads whether it is done.
    Checking,
    Failed,
    Limited,
    Stopped,
    /// The reply ended with a question in its words.
    Asks,
    Unfinished,
    /// Nobody could say how the reply ended.
    Unchecked,
    Ready,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Done,
    Input,
    Working,
    Archive,
}

impl Group {
    pub fn name(self) -> &'static str {
        match self {
            Group::Done => "Recently done",
            Group::Input => "Needs my input",
            Group::Working => "Working",
            Group::Archive => "Archive",
        }
    }
}

impl Thread {
    /// A background task holds the thread open, and may need something only the person can do.
    fn background(&self, field: &str) -> bool {
        self.pending_background_tasks.iter().any(|task| task[field] == true)
    }

    fn holds_completion(&self) -> bool {
        self.pending_background_tasks
            .iter()
            .any(|task| task["awaited"] == true || task["kind"] == "subagent" || task["kind"] == "background_task")
    }

    fn runtime(&self) -> Option<&str> {
        // While the agent works itself, that counts more than what it has running beside that.
        if let Some(active) = &self.activity_run_status {
            return Some(active);
        }
        let idle = self.status != "failed" && self.holds_completion();
        if self.latest_run_id.is_none() && !idle {
            return None;
        }
        Some(if idle { "idle" } else { &self.status })
    }

    fn asks(&self) -> Option<&str> {
        self.pending_runtime_request.as_ref().map(|request| request.kind.as_str())
    }

    pub fn status(&self) -> Status {
        match self.asks() {
            Some("user_input") => return Status::Input,
            Some("auth_refresh") | None => {}
            Some(_) => return Status::Approval,
        }
        if self.background("needsUserAction") {
            return Status::Action;
        }
        if self.pending_guest_message_count > 0 {
            return Status::Request;
        }
        match self.runtime() {
            Some("running") if self.blocked_on_thread_wait => Status::Waiting,
            Some("preparing") => Status::Preparing,
            Some("queued" | "starting" | "running" | "waiting") => Status::Working,
            Some("idle") => Status::Waiting,
            // What the person put into Archive needs nothing any more.
            _ if self.settled_at.is_some() => Status::Ready,
            Some("failed") if self.last_error_class.as_deref() == Some("usage_limit") => Status::Limited,
            Some("failed") => Status::Failed,
            Some("interrupted" | "cancelled" | "rolled_back") => Status::Stopped,
            Some("completed") => self.ended(),
            _ => Status::Ready,
        }
    }

    /// An agent ends its reply in the same way when it is done and when it asks something.
    fn ended(&self) -> Status {
        let is_of_last = |ending: &&Ending| Some(&ending.run_id) == self.latest_run_id.as_ref();
        match self.ending.as_ref().filter(is_of_last).map(|ending| ending.kind.as_str()) {
            Some("done") => Status::Ready,
            Some("asks") => Status::Asks,
            Some("unfinished") => Status::Unfinished,
            Some(_) => Status::Unchecked,
            // The server reads no side chats, and nothing that was read before it did this.
            None if self.is_unread() && !self.lineage.side_chat => Status::Checking,
            None => Status::Ready,
        }
    }

    /// What the thread waits for, in words for its row.
    pub fn reason(&self) -> Option<String> {
        let (begin, alone) = match self.status() {
            Status::Asks => ("Asks", "Asks you"),
            Status::Unfinished => ("Not finished", "Not finished"),
            _ => return None,
        };
        let why = self.ending.as_ref().map_or("", |ending| ending.why.trim());
        Some(if why.is_empty() { alone.to_owned() } else { format!("{begin}: {why}") })
    }

    pub fn is_unread(&self) -> bool {
        let quiet = self.latest_run_quiet || matches!(self.status.as_str(), "interrupted" | "cancelled");
        !quiet && self.latest_run_completed_at.is_some_and(|done| self.last_visited_at.is_none_or(|seen| done > seen))
    }

    /// A plan waits for the person to say yes.
    fn has_plan(&self) -> bool {
        self.interaction_mode == "plan" && self.has_actionable_proposed_plan
    }

    pub fn is_archived(&self) -> bool {
        self.settled_at.is_some()
    }

    /// Whether an agent of this app works.
    pub fn is_running(&self) -> bool {
        self.outside.is_none()
            && matches!(self.runtime(), Some("preparing" | "queued" | "starting" | "running" | "waiting"))
    }

    /// Whether it can go on in another project: not while it works or asks something, and not when it
    /// belongs to another thread.
    pub fn can_move(&self) -> bool {
        let helps = self.lineage.side_chat || self.lineage.relationship_to_parent.as_deref() == Some("subagent");
        !helps && self.archived_at.is_none() && self.asks().is_none() && !self.is_running()
    }

    /// Only a result that stands there can be marked, and a stopped reply is none.
    pub fn can_be_unread(&self) -> bool {
        let stopped = matches!(self.status.as_str(), "interrupted" | "cancelled");
        self.latest_run_completed_at.is_some() && !self.is_running() && !stopped
    }

    pub fn group(&self) -> Group {
        if self.is_archived() {
            return Group::Archive;
        }
        match self.status() {
            Status::Approval | Status::Input | Status::Action | Status::Request => Group::Input,
            Status::Failed | Status::Limited | Status::Stopped => Group::Input,
            Status::Asks | Status::Unfinished | Status::Unchecked => Group::Input,
            Status::Preparing | Status::Working | Status::Waiting | Status::Checking => Group::Working,
            Status::Ready if self.has_plan() => Group::Input,
            Status::Ready => Group::Done,
        }
    }

    /// What the row counts from: the last message of the person, or the end of the reply.
    pub fn active_at(&self) -> i64 {
        let run = self.latest_run_completed_at.or(self.latest_run_started_at).or(self.latest_run_requested_at);
        run.max(self.latest_user_message_at).or(self.created_at).unwrap_or(0)
    }

    pub fn finished_at(&self) -> i64 {
        self.latest_run_completed_at.or(self.created_at).unwrap_or(0)
    }

    /// Helpers of a thread have rows of their own nowhere in the list.
    pub fn is_listed(&self) -> bool {
        self.outside.is_none()
            && self.deleted_at.is_none()
            && self.archived_at.is_none()
            && self.lineage.relationship_to_parent.as_deref() != Some("subagent")
            && !self.lineage.side_chat
            && self.latest_run_id.is_some()
    }
}

/// Everything the thread list shows.
#[derive(Default)]
pub struct Shell {
    pub loaded: bool,
    /// The list of the chats from outside came. It takes a little longer than the other one.
    pub outside_loaded: bool,
    pub projects: Vec<Project>,
    pub threads: HashMap<String, Thread>,
    /// How often the server told something new.
    pub changes: u64,
}

impl Shell {
    /// Whether there is such a thread, or could be.
    pub fn may_have(&self, id: &str) -> bool {
        self.threads.contains_key(id) || (!self.outside_loaded && id.starts_with("outside:"))
    }

    /// The projects that were used last, at most eight.
    pub fn recent_projects(&self) -> Vec<String> {
        let mut latest: BTreeMap<&str, i64> = BTreeMap::new();
        for thread in self.threads.values().filter(|it| it.deleted_at.is_none() && it.outside.is_none()) {
            let used = thread.latest_user_message_at.or(thread.created_at).unwrap_or(0);
            let known = latest.entry(&thread.project_id).or_insert(used);
            *known = used.max(*known);
        }
        let mut projects: Vec<_> = latest.into_iter().collect();
        projects.sort_by_key(|(_, used)| -used);
        projects.into_iter().take(8).map(|(id, _)| id.to_owned()).collect()
    }

    pub fn apply(&mut self, mut item: Value) {
        self.changes += 1;
        match item["kind"].as_str() {
            // The server sends projects again once it knows their repositories, without the threads.
            Some("snapshot") if item.get("resolvedRepositoryIdentityRoots").is_some() => {
                for project in read(item["snapshot"]["projects"].take()) {
                    self.put(project);
                }
            }
            Some("snapshot") => {
                let snapshot = &mut item["snapshot"];
                self.projects = read(snapshot["projects"].take());
                let threads: Vec<Thread> = read(snapshot["threads"].take());
                self.threads.retain(|_, thread| thread.outside.is_some());
                let threads = threads.into_iter().map(|thread| (thread.id.clone(), thread));
                self.threads.extend(threads);
                self.loaded = true;
            }
            Some("outside") => {
                self.outside_loaded = true;
                for id in item["removed"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    self.threads.remove(id);
                }
                for thread in read::<Thread>(item["threads"].take()) {
                    self.threads.insert(thread.id.clone(), thread);
                }
            }
            Some("project.updated") => {
                if let Some(project) = known(item["project"].take()) {
                    self.put(project);
                }
            }
            Some("project.removed" | "project.deleted") => {
                self.projects.retain(|project| item["projectId"] != project.id.as_str());
            }
            Some("thread.updated") => {
                if let Some(thread) = known::<Thread>(item["thread"].take()) {
                    self.threads.insert(thread.id.clone(), thread);
                }
            }
            Some("thread.removed" | "thread.deleted") => {
                self.threads.remove(item["threadId"].as_str().unwrap_or_default());
            }
            _ => {}
        }
    }

    fn put(&mut self, project: Project) {
        match self.projects.iter_mut().find(|known| known.id == project.id) {
            Some(known) => *known = project,
            None => self.projects.push(project),
        }
    }

    pub fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|project| project.id == id)
    }

    /// The threads of a project in one group, in the order of the list.
    pub fn in_group(&self, project: &str, group: Group) -> Vec<&Thread> {
        self.listed(&[project], group)
    }

    /// The same for several projects.
    pub fn listed(&self, projects: &[impl AsRef<str>], group: Group) -> Vec<&Thread> {
        let is_there = |thread: &Thread| projects.iter().any(|project| project.as_ref() == thread.project_id);
        let mut threads: Vec<_> = self
            .threads
            .values()
            .filter(|thread| is_there(thread) && thread.is_listed() && thread.group() == group)
            .collect();
        threads.sort_by_key(|thread| {
            let time = match group {
                Group::Done => thread.finished_at(),
                Group::Archive => thread.settled_at.unwrap_or(0),
                _ => thread.created_at.unwrap_or(0),
            };
            (thread.pinned_at.is_none(), -time, thread.id.clone())
        });
        threads
    }

    pub fn after_archive(&self, current: &Thread) -> Option<&Thread> {
        let group = current.group();
        let other = match group {
            Group::Done => Group::Input,
            Group::Input => Group::Done,
            _ => return None,
        };
        let project = &current.project_id;
        let rows = self.in_group(project, group);
        let index = rows.iter().position(|row| row.id == current.id)?;
        rows.get(index + 1)
            .copied()
            .or_else(|| self.in_group(project, other).pop())
            .or_else(|| rows[..index].last().copied())
            .or_else(|| self.in_group(project, Group::Working).into_iter().next())
    }

    pub fn waiting(&self, project: &str) -> usize {
        self.in_group(project, Group::Input).len()
    }
}

/// Entries this program does not understand are left out, and it says so.
fn read<T: serde::de::DeserializeOwned>(list: Value) -> Vec<T> {
    let Value::Array(items) = list else { return Vec::new() };
    items.into_iter().filter_map(known).collect()
}

fn known<T: serde::de::DeserializeOwned>(value: Value) -> Option<T> {
    serde_json::from_value(value)
        .inspect_err(|error| eprintln!("Not understood, {}: {error}", std::any::type_name::<T>()))
        .ok()
}

/// One entry of a conversation: a message, a tool call or a note.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Item {
    pub id: String,
    pub run_id: Option<String>,
    pub ordinal: i64,
    #[serde(deserialize_with = "or_default")]
    pub status: String,
    pub title: Option<String>,
    #[serde(deserialize_with = "time")]
    pub started_at: Option<i64>,
    #[serde(deserialize_with = "time")]
    pub completed_at: Option<i64>,
    #[serde(rename = "type")]
    pub kind: String,
    pub message_id: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub text: String,
    #[serde(deserialize_with = "or_default")]
    pub streaming: bool,
    pub parent_item_id: Option<String>,
    pub request_id: Option<String>,
    /// The fields only one kind of entry has.
    #[serde(flatten)]
    pub more: serde_json::Map<String, Value>,
    /// Grows with each change, so that what was drawn before can be kept.
    #[serde(skip)]
    pub version: u64,
    /// It came while the conversation was open, and no picture has shown it yet.
    #[serde(skip)]
    pub is_new: bool,
}

impl Item {
    pub fn field(&self, name: &str) -> &str {
        self.more.get(name).and_then(Value::as_str).unwrap_or_default()
    }

    pub fn is_running(&self) -> bool {
        matches!(self.status.as_str(), "pending" | "running" | "waiting" | "queued" | "in_progress")
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Run {
    pub id: String,
    pub ordinal: i64,
    #[serde(deserialize_with = "or_default")]
    pub status: String,
    pub user_message_id: Option<String>,
    pub queue_position: Option<i64>,
    #[serde(deserialize_with = "or_default")]
    pub queue_held: bool,
    #[serde(deserialize_with = "time")]
    pub requested_at: Option<i64>,
    #[serde(deserialize_with = "time")]
    pub started_at: Option<i64>,
    #[serde(deserialize_with = "time")]
    pub completed_at: Option<i64>,
}

impl Run {
    pub fn is_live(&self) -> bool {
        matches!(self.status.as_str(), "preparing" | "starting" | "running" | "waiting")
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Request {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub run_id: Option<String>,
    #[serde(flatten)]
    pub more: serde_json::Map<String, Value>,
}

/// The open conversation.
#[derive(Default)]
pub struct Conversation {
    pub loaded: bool,
    pub sequence: i64,
    pub thread: Thread,
    pub runs: BTreeMap<String, Run>,
    /// In the order they are shown.
    pub items: Vec<Item>,
    pub requests: Vec<Request>,
    /// Messages that have no entry yet, such as those that wait in the queue.
    pub messages: HashMap<String, String>,
    /// What those messages name by their links.
    pub records: HashMap<String, Vec<Value>>,
    pub usage: Option<(i64, i64)>,
    /// Output tokens reported for the live provider turn: `(turn_id, committed_steps, current_step)`.
    turn_output: Option<(String, i64, i64)>,
    pub history: Option<String>,
    /// Snapshots of the folder and the conversation after each turn, and of what they are parts of.
    checkpoints: Vec<Value>,
    scopes: Vec<Value>,
    versions: u64,
}

/// The stream no longer fits what is held, so it must start again.
pub struct Lost;

impl Conversation {
    /// A new thread that was just sent from the draft page, shown at once before the server answers.
    pub fn launching(thread: Thread, message_id: String, text: String, attachments: Vec<Value>, now: i64) -> Self {
        let mut more = serde_json::Map::new();
        if !attachments.is_empty() {
            more.insert("attachments".into(), Value::Array(attachments));
        }
        let item = Item {
            id: format!("launching:{message_id}"),
            run_id: Some(String::new()),
            ordinal: 1,
            status: "completed".into(),
            started_at: Some(now),
            kind: "user_message".into(),
            message_id: Some(message_id.clone()),
            text,
            more,
            version: 1,
            ..Item::default()
        };
        let run = Run {
            id: String::new(),
            ordinal: 1,
            status: "starting".into(),
            user_message_id: Some(message_id),
            requested_at: Some(now),
            started_at: Some(now),
            ..Run::default()
        };
        let mut runs = BTreeMap::new();
        runs.insert(String::new(), run);
        Conversation { loaded: true, thread, runs, items: vec![item], versions: 1, ..Conversation::default() }
    }

    pub fn apply(&mut self, mut change: Value) -> Result<(), Lost> {
        let sequence = change["sequence"].as_i64();
        if change["kind"] != "snapshot" && sequence.is_some_and(|sequence| sequence <= self.sequence) {
            return Ok(());
        }
        match change["kind"].as_str() {
            Some("snapshot") => {
                self.sequence = change["snapshotSequence"].as_i64().unwrap_or(0);
                self.history = match change["hasMoreHistory"].as_bool() {
                    Some(true) => change["historyCursor"].as_str().map(str::to_owned),
                    _ => None,
                };
                self.start(change["projection"].take());
            }
            Some("event") => {
                self.sequence = change["sequence"].as_i64().unwrap_or(self.sequence);
                let kind = change["event"]["type"].as_str().unwrap_or_default().to_owned();
                self.event(&kind, change["event"]["payload"].take());
            }
            Some("text-delta") => return self.grow(&change),
            _ => {}
        }
        Ok(())
    }

    fn start(&mut self, mut projection: Value) {
        self.loaded = true;
        self.thread = known(projection["thread"].take()).unwrap_or_default();
        self.runs = read::<Run>(projection["runs"].take()).into_iter().map(|run| (run.id.clone(), run)).collect();
        self.requests = read(projection["runtimeRequests"].take());
        self.items = match projection["visibleTurnItems"].take() {
            Value::Array(shown) if !shown.is_empty() => {
                shown.into_iter().filter_map(|mut entry| known(entry["item"].take())).collect()
            }
            _ => read(projection["turnItems"].take()),
        };
        for item in &mut self.items {
            self.versions += 1;
            item.version = self.versions;
        }
        let list = |value: Value| if let Value::Array(all) = value { all } else { Vec::new() };
        self.checkpoints = list(projection["checkpoints"].take());
        self.scopes = list(projection["checkpointScopes"].take());
        self.usage = None;
        self.turn_output = None;
        self.messages.clear();
        self.records.clear();
        if let Value::Array(messages) = projection["messages"].take() {
            messages.iter().for_each(|message| self.hold(message));
        }
        if let Value::Array(turns) = projection["providerTurns"].take() {
            turns.iter().for_each(|turn| self.count(turn));
        }
    }

    /// Puts an older page before what is shown.
    pub fn add_older(&mut self, mut page: Value) {
        self.history = match page["hasMoreHistory"].as_bool() {
            Some(true) => page["nextCursor"].as_str().map(str::to_owned),
            _ => None,
        };
        let known_ids: std::collections::HashSet<String> = self.items.iter().map(|item| item.id.clone()).collect();
        let Value::Array(shown) = page["items"].take() else { return };
        let older = shown.into_iter().filter_map(|mut entry| known::<Item>(entry["item"].take()));
        let mut older: Vec<Item> = older.filter(|item| !known_ids.contains(&item.id)).collect();
        for item in &mut older {
            self.versions += 1;
            item.version = self.versions;
        }
        self.items.splice(0..0, older);
    }

    fn hold(&mut self, message: &Value) {
        if message["role"] == "user"
            && let (Some(id), Some(text)) = (message["id"].as_str(), message["text"].as_str())
        {
            self.messages.insert(id.to_owned(), text.to_owned());
            match message["context"]["records"].as_array() {
                Some(records) => drop(self.records.insert(id.to_owned(), records.clone())),
                None => drop(self.records.remove(id)),
            }
        }
    }

    fn count(&mut self, turn: &Value) {
        let usage = &turn["tokenUsage"];
        if let (Some(used), Some(most)) = (usage["usedTokens"].as_i64(), usage["maxTokens"].as_i64()) {
            self.usage = Some((used, most));
        }
        let id = turn["id"].as_str().unwrap_or_default();
        let status = turn["status"].as_str().unwrap_or_default();
        let live = status.is_empty() || matches!(status, "preparing" | "starting" | "running" | "waiting");
        if !live {
            if self.turn_output.as_ref().is_some_and(|(known, ..)| known == id) {
                self.turn_output = None;
            }
            return;
        }
        let output = usage["outputTokens"].as_i64().unwrap_or(0).max(0);
        let reasoning = usage["reasoningOutputTokens"].as_i64().unwrap_or(0).max(0);
        let step = output.max(reasoning);
        if step <= 0 || id.is_empty() {
            return;
        }
        match &mut self.turn_output {
            Some((known, committed, current)) if known == id => {
                if step >= *current {
                    *current = step;
                } else {
                    *committed += *current;
                    *current = step;
                }
            }
            slot => *slot = Some((id.to_owned(), 0, step)),
        }
    }

    /// Output tokens generated so far in a live run: the greater of server-reported output tokens and a live estimate
    /// from streamed text, thoughts, and tool inputs so every provider ticks up smoothly while working.
    pub fn live_output_tokens(&self, run_id: &str) -> i64 {
        let reported = if self.runs.get(run_id).is_some_and(Run::is_live) {
            self.turn_output.as_ref().map_or(0, |(_, committed, current)| committed + current)
        } else {
            0
        };
        let mut chars: usize = 0;
        for item in &self.items {
            if item.run_id.as_deref() != Some(run_id) {
                continue;
            }
            match item.kind.as_str() {
                "assistant_message" | "reasoning" => chars += item.text.len(),
                "command_execution" | "file_change" | "file_search" | "web_search" | "dynamic_tool" | "subagent" => {
                    let mut counted = false;
                    for key in ["input", "command", "patch", "diff", "content"] {
                        if let Some(value) = item.more.get(key) {
                            match value {
                                Value::String(text) if !text.is_empty() => {
                                    chars += text.len();
                                    counted = true;
                                }
                                Value::Object(_) | Value::Array(_) => {
                                    chars += value.to_string().len();
                                    counted = true;
                                }
                                _ => {}
                            }
                        }
                    }
                    if !counted && let Some(title) = &item.title {
                        chars += title.len();
                    }
                }
                _ => {}
            }
        }
        let estimated = if chars > 0 { chars.div_ceil(4) as i64 } else { 0 };
        reported.max(estimated)
    }

    fn event(&mut self, kind: &str, payload: Value) {
        match kind {
            "turn-item.updated" | "turn-item.created" => {
                if let Some(item) = known::<Item>(payload) {
                    self.put(item);
                }
            }
            "run.updated" | "run.created" => {
                if let Some(run) = known::<Run>(payload) {
                    self.runs.insert(run.id.clone(), run);
                }
            }
            "checkpoint.captured" => replace(&mut self.checkpoints, payload),
            "checkpoint-scope.created" => replace(&mut self.scopes, payload),
            "provider-turn.updated" => self.count(&payload),
            "message.updated" | "message.created" => self.hold(&payload),
            kind if kind.starts_with("runtime-request.") => {
                if let Some(request) = known::<Request>(payload) {
                    match self.requests.iter_mut().find(|known| known.id == request.id) {
                        Some(known) => *known = request,
                        None => self.requests.push(request),
                    }
                }
            }
            kind if kind.starts_with("thread.") => {
                if let Some(thread) = known::<Thread>(payload)
                    && thread.id == self.thread.id
                {
                    self.thread = thread;
                }
            }
            _ => {}
        }
    }

    fn put(&mut self, mut item: Item) {
        self.versions += 1;
        item.version = self.versions;
        // The changed entry is nearly always one of the last.
        if let Some(known) = self.items.iter_mut().rev().find(|known| known.id == item.id) {
            item.is_new = known.is_new;
            *known = item;
            return;
        }
        let end = self.items.iter().rposition(|known| known.ordinal <= item.ordinal).map_or(0, |last| last + 1);
        item.is_new = true;
        self.items.insert(end, item);
    }

    /// Adds the next piece of a reply to its text.
    fn grow(&mut self, change: &Value) -> Result<(), Lost> {
        self.sequence = change["sequence"].as_i64().unwrap_or(self.sequence);
        let id = change["mirrorItemId"].as_str().or(change["id"].as_str()).unwrap_or_default();
        self.versions += 1;
        let version = self.versions;
        let found =
            self.items.iter_mut().rev().find(|item| {
                item.id == id || (change["target"] == "message" && item.message_id.as_deref() == Some(id))
            });
        let Some(item) = found else {
            // A plan and a message that is not shown have no entry here.
            return if change["target"] == "turn-item" { Err(Lost) } else { Ok(()) };
        };
        let offset = change["offset"].as_u64().unwrap_or(0) as usize;
        let place = byte_of(&item.text, offset).ok_or(Lost)?;
        item.text.truncate(place);
        item.text.push_str(change["chunk"].as_str().unwrap_or_default());
        item.version = version;
        if change["done"] == true {
            item.streaming = false;
        }
        Ok(())
    }

    /// The snapshot of the thread after its turn with this number. Number 0 is its beginning.
    pub fn snapshot_after(&self, turn: i64) -> Option<&Value> {
        let elsewhere = |scope: &Value| {
            let known = self.scopes.iter().find(|known| known["id"] == *scope);
            known.is_some_and(|known| known["repositoryPath"].is_string())
        };
        self.checkpoints.iter().rev().find(|it| {
            let fits = match it["appRunOrdinal"].as_i64() {
                Some(ordinal) => ordinal == turn,
                None => it["ordinalWithinScope"] == turn && (turn == 0 || it["conversationOnly"] == true),
            };
            fits && it["status"] != "stale" && !elsewhere(&it["scopeId"])
        })
    }

    /// Turns that were taken back stay in the records and are not shown.
    pub fn is_taken_back(&self, item: &Item) -> bool {
        let run = item.run_id.as_ref().and_then(|run| self.runs.get(run));
        run.is_some_and(|run| run.status == "rolled_back")
    }

    pub fn live_run(&self) -> Option<&Run> {
        self.runs.values().filter(|run| run.is_live()).max_by_key(|run| run.ordinal)
    }

    pub fn queued(&self) -> Vec<&Run> {
        let mut queued: Vec<_> = self.runs.values().filter(|run| run.status == "queued").collect();
        queued.sort_by_key(|run| (run.queue_position, run.ordinal));
        queued
    }

    pub fn open_request(&self) -> Option<&Request> {
        self.requests.iter().find(|request| request.status == "pending")
    }
}

/// Puts something in the place of its older version.
fn replace(all: &mut Vec<Value>, new: Value) {
    match all.iter_mut().find(|known| known["id"] == new["id"]) {
        Some(known) => *known = new,
        None => all.push(new),
    }
}

/// The server counts text in the units of JavaScript, which are UTF-16.
fn byte_of(text: &str, units: usize) -> Option<usize> {
    if text.is_ascii() {
        return (units <= text.len()).then_some(units);
    }
    let mut passed = 0;
    for (place, character) in text.char_indices() {
        if passed == units {
            return Some(place);
        }
        passed += character.len_utf16();
    }
    (passed == units).then_some(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn thread(more: Value) -> Thread {
        let mut base = json!({
            "id": "t", "projectId": "p", "title": "A", "latestRunId": "r", "status": "completed",
            "latestRunCompletedAt": "2026-01-01T00:00:10.000Z", "createdAt": "2026-01-01T00:00:00.000Z",
            "lastVisitedAt": "2026-01-01T00:00:05.000Z", "lineage": {},
        });
        for (key, value) in more.as_object().unwrap() {
            base[key] = value.clone();
        }
        serde_json::from_value(base).unwrap()
    }

    #[test]
    fn threads_are_in_the_group_of_what_they_need() {
        assert_eq!(thread(ended("done")).group(), Group::Done);
        assert!(thread(ended("done")).is_unread());
        let asks = json!({ "status": "waiting", "pendingRuntimeRequest": { "kind": "command" } });
        assert_eq!(thread(asks.clone()).status(), Status::Approval);
        assert_eq!(thread(asks).group(), Group::Input);
        let question = json!({ "activityRunStatus": "waiting", "pendingRuntimeRequest": { "kind": "user_input" } });
        assert_eq!(thread(question).status(), Status::Input);
        assert_eq!(thread(json!({ "activityRunStatus": "running" })).group(), Group::Working);
        assert_eq!(thread(json!({ "settledAt": "2026-01-02T00:00:00.000Z" })).group(), Group::Archive);
    }

    #[test]
    fn archiving_moves_down_then_to_the_other_group_then_to_work() {
        let mut shell = Shell::default();
        for (id, state) in [("a", ended("done")), ("b", ended("done")), ("c", ended("asks")), ("d", ended("asks"))] {
            let mut row = thread(state);
            row.id = id.to_owned();
            shell.threads.insert(row.id.clone(), row);
        }
        let next = |shell: &Shell, id: &str| shell.after_archive(&shell.threads[id]).map(|row| row.id.clone());
        assert_eq!(next(&shell, "a").as_deref(), Some("b"));
        assert_eq!(next(&shell, "b").as_deref(), Some("d"));
        assert_eq!(next(&shell, "d").as_deref(), Some("b"));
        shell.threads.retain(|id, _| id == "a");
        let mut work = thread(json!({ "activityRunStatus": "running" }));
        work.id = "w".into();
        shell.threads.insert(work.id.clone(), work);
        assert_eq!(next(&shell, "a").as_deref(), Some("w"));
    }

    fn ended(kind: &str) -> Value {
        json!({ "ending": { "runId": "r", "kind": kind, "why": "update now?" } })
    }

    /// The same thread after the person has read it.
    fn read(mut thread: Thread) -> Thread {
        thread.last_visited_at = clock::parse("2026-01-01T00:00:20.000Z");
        thread
    }

    #[test]
    fn only_what_is_done_is_under_recently_done() {
        for status in ["failed", "interrupted", "cancelled"] {
            let stopped = thread(json!({ "status": status }));
            assert_eq!((stopped.group(), read(stopped).group()), (Group::Input, Group::Input), "{status}");
        }
        for kind in ["asks", "unfinished", "unknown"] {
            let waits = thread(ended(kind));
            assert_eq!((waits.group(), read(waits).group()), (Group::Input, Group::Input), "{kind}");
        }
        assert_eq!(thread(ended("asks")).reason().as_deref(), Some("Asks: update now?"));
        assert_eq!(thread(ended("done")).reason(), None);
        // Until the server has read the reply. What it said about the reply before does not count.
        assert_eq!(thread(json!({})).group(), Group::Working);
        let mut old = ended("done");
        old["ending"]["runId"] = json!("q");
        assert_eq!(thread(old).status(), Status::Checking);
        // From before there were endings, and a side chat, which nobody judges.
        assert_eq!(read(thread(json!({}))).group(), Group::Done);
        assert_eq!(thread(json!({ "lineage": { "sideChat": true } })).status(), Status::Ready);
    }

    #[test]
    fn reading_a_done_thread_leaves_it_in_recently_done() {
        let done = read(thread(ended("done")));
        assert_eq!(done.group(), Group::Done);
        assert_eq!(Thread { status: "running".into(), ..done.clone() }.group(), Group::Working);
        let plan = Thread { interaction_mode: "plan".into(), has_actionable_proposed_plan: true, ..done };
        assert_eq!(plan.group(), Group::Input);
        // What the person moved there by hand says nothing about how it ended.
        let settled = thread(json!({ "status": "failed", "settledAt": "2026-01-02T00:00:00.000Z" }));
        assert_eq!((settled.group(), settled.status()), (Group::Archive, Status::Ready));
    }

    #[test]
    fn news_about_repositories_keeps_the_threads() {
        let mut shell = Shell::default();
        let thread = json!({ "id": "t", "projectId": "p", "lineage": {} });
        let projects = json!([{ "id": "p", "title": "A" }, { "id": "q", "title": "B" }]);
        shell.apply(json!({ "kind": "snapshot", "snapshot": { "threads": [thread], "projects": projects } }));
        let known = json!({ "threads": [], "projects": [{ "id": "p", "title": "C" }] });
        shell.apply(json!({ "kind": "snapshot", "resolvedRepositoryIdentityRoots": [], "snapshot": known }));
        assert_eq!((shell.threads.len(), shell.projects.len()), (1, 2));
        assert_eq!(shell.projects[0].title, "C");
    }

    #[test]
    fn pieces_of_a_reply_join_at_their_place() {
        let mut open = Conversation::default();
        open.put(Item { id: "i".into(), text: "a😀".into(), ..Item::default() });
        let piece = |offset, chunk| json!({ "kind": "text-delta", "target": "message", "id": "m", "mirrorItemId": "i", "offset": offset, "chunk": chunk });
        assert!(open.apply(piece(3, "b")).is_ok());
        assert_eq!(open.items[0].text, "a😀b");
        assert!(open.apply(piece(9, "c")).is_err());
        assert!(open.apply(piece(1, "z")).is_ok());
        assert_eq!(open.items[0].text, "az");
    }

    #[test]
    fn live_output_tokens_combine_server_usage_and_streamed_text() {
        let mut open = Conversation::default();
        open.runs.insert("r".into(), Run { id: "r".into(), status: "running".into(), ..Run::default() });
        open.put(Item {
            id: "a".into(),
            run_id: Some("r".into()),
            kind: "assistant_message".into(),
            text: "x".repeat(400),
            ..Item::default()
        });
        // Without provider usage yet, streamed characters estimate output tokens.
        assert_eq!(open.live_output_tokens("r"), 100);
        // Server-reported output tokens take precedence when higher.
        open.count(&json!({ "id": "pt1", "status": "running", "tokenUsage": { "outputTokens": 350, "usedTokens": 1350, "maxTokens": 200000 } }));
        assert_eq!(open.live_output_tokens("r"), 350);
        // A second step inside the same turn (outputTokens drops back to 12) accumulates across steps.
        open.count(&json!({ "id": "pt1", "status": "running", "tokenUsage": { "outputTokens": 12, "usedTokens": 1800, "maxTokens": 200000 } }));
        assert_eq!(open.live_output_tokens("r"), 362);
        open.count(&json!({ "id": "pt1", "status": "running", "tokenUsage": { "outputTokens": 200, "usedTokens": 2000, "maxTokens": 200000 } }));
        assert_eq!(open.live_output_tokens("r"), 550);
        // Reasoning-only updates (e.g. Gemini/ACP thinking tokens) count too.
        open.count(&json!({ "id": "pt2", "status": "running", "tokenUsage": { "outputTokens": 0, "reasoningOutputTokens": 600 } }));
        assert_eq!(open.live_output_tokens("r"), 600);
    }
}
