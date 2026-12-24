//! The terminals at the bottom of a thread. Whoever may use them can run any command here, as in
//! the original: what keeps others out is the `terminal:operate` permission on every request.

mod environment;
mod pty;
mod text;
mod watch;

use crate::App;
use crate::db::Failure;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::{Reply, failed};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use pty::{Launch, Output, Process};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};
use text::{History, Sanitizer};
use tokio::sync::{Notify, broadcast};
use watch::{Running, Table};

/// Together with the size of one read, this bounds what waits for a slow window to 8 MB. A window
/// that falls further behind gets the screen as it is then.
const WAITING_EVENTS: usize = 1024;
const MAX_CHUNK: usize = 64 * 1024;
const GATHER: Duration = Duration::from_millis(10);
const SAVE_AFTER: Duration = Duration::from_millis(250);
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// A paste that stops halfway is closed after this, so that others can type again.
const PASTE_IDLE: Duration = Duration::from_secs(15);
const PASTE_START: &str = "\u{1b}[200~";
const PASTE_END: &str = "\u{1b}[201~";
const MAX_INACTIVE: usize = 128;
const MAX_FILE_NAME: usize = 143;
const MAX_WRITE: usize = 65_536;
const FIRST_SIZE: (u16, u16) = (120, 30);

type Key = (String, String);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Running,
    Exited,
    Error,
}

struct Session {
    cwd: String,
    worktree: Option<String>,
    status: Status,
    /// Counts the shells of this session, so that what an old one still says is not heard.
    run: u64,
    process: Option<Process>,
    history: History,
    sanitizer: Sanitizer,
    generation: String,
    exit: (Option<i64>, Option<i64>),
    updated: String,
    sequence: u64,
    /// How often someone typed, which tells whether the terminal rests.
    typed: u64,
    cols: u16,
    rows: u16,
    running: Running,
    environment: BTreeMap<String, String>,
    unset: Vec<String>,
    stop_on_settle: bool,
    error: Option<String>,
}

/// One connection that shows a terminal, possibly more than once.
#[derive(Default)]
struct Viewer {
    streams: usize,
    size: Option<(u16, u16)>,
    answers: bool,
}

/// A long text that comes in several writes. Nobody else types into the middle of it.
struct Paste {
    owner: u64,
    bracketed: bool,
    last: Instant,
    end: String,
}

#[derive(Default)]
struct State {
    session: Option<Session>,
    viewers: HashMap<u64, Viewer>,
    paste: Option<Paste>,
    /// Numbers the events, so a window skips those that its first picture already shows.
    stamp: u64,
}

#[derive(Clone)]
enum Event {
    Output(u64, Arc<str>),
    /// The terminal started again: windows need a new picture.
    Fresh,
    Other(Arc<str>),
}

struct Slot {
    key: Key,
    state: Mutex<State>,
    events: broadcast::Sender<(u64, Event)>,
    /// The size of the history file. Held while the file is written.
    file: Mutex<usize>,
    paste_over: Notify,
}

struct Inner {
    id: String,
    folder: PathBuf,
    slots: Mutex<HashMap<Key, Arc<Slot>>>,
    closed: Mutex<HashSet<Key>>,
    /// One change at a time for each thread.
    threads: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    list: broadcast::Sender<Key>,
    unsaved: Mutex<HashMap<Key, Arc<Slot>>>,
    to_save: Notify,
    started: Notify,
    next: AtomicU64,
}

#[derive(Clone)]
pub struct Terminals(Arc<Inner>);

fn one_to<const MAX: u16>(value: &Option<u16>) -> bool {
    value.is_none_or(|value| (1..=MAX).contains(&value))
}

/// What the app sends, with every field that any of the methods has.
#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
struct Input {
    thread_id: String,
    terminal_id: Option<String>,
    cwd: Option<String>,
    /// Absent keeps what the terminal has; null takes it away.
    #[serde(deserialize_with = "present")]
    worktree_path: Option<Option<String>>,
    cols: Option<u16>,
    rows: Option<u16>,
    env: BTreeMap<String, String>,
    provider_instance_id: Option<String>,
    stop_on_settle: Option<bool>,
    max_history_bytes: Option<usize>,
    after_sequence: Option<u64>,
    session_generation: Option<String>,
    restart_if_not_running: bool,
    resume: bool,
    data: String,
    bracketed_paste: Option<String>,
    plain_write: Option<String>,
    binary: bool,
    reply: bool,
    expected_pid: Option<u32>,
    delete_history: bool,
    #[serde(skip)]
    unset: Vec<String>,
}

fn present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

impl Input {
    /// The limits that the contract sets.
    fn read(payload: Value, method: &str) -> Result<Self, Value> {
        // Without the reason: it repeats what was sent, which can be typed text.
        let invalid = || crate::rpc::defect("The terminal request is not valid.");
        let mut input: Input = serde_json::from_value(payload).map_err(|_| invalid())?;
        input.thread_id = input.thread_id.trim().to_owned();
        let id = input.terminal_id.take().map(|id| id.trim().to_owned());
        let names_one = id
            .as_ref()
            .is_some_and(|id| !id.is_empty() && id.encode_utf16().count() <= 128);
        input.terminal_id = id;
        let whole_thread = method == "terminal.close" && input.terminal_id.is_none();
        let blank =
            |text: &Option<String>| text.as_ref().is_some_and(|text| text.trim().is_empty());
        let good_name = |name: &str| {
            name.len() <= 128
                && !name.starts_with(|first: char| first.is_ascii_digit())
                && !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        };
        let good_environment = input.env.len() <= 128
            && input
                .env
                .iter()
                .all(|(name, value)| good_name(name) && value.encode_utf16().count() <= 8_192);
        // A NUL would end a text early in the middle of the system's own functions.
        let no_nul = !input
            .cwd
            .iter()
            .chain(input.env.values())
            .any(|text| text.contains('\0'));
        let phase = |phase: &Option<String>| {
            phase
                .as_ref()
                .is_none_or(|phase| matches!(&**phase, "start" | "continue" | "end" | "abort"))
        };
        let good = !input.thread_id.is_empty()
            && (names_one || whole_thread)
            && !blank(&input.cwd)
            && !input.worktree_path.as_ref().is_some_and(blank)
            && one_to::<1000>(&input.cols)
            && one_to::<500>(&input.rows)
            && good_environment
            && no_nul
            && phase(&input.bracketed_paste)
            && phase(&input.plain_write)
            && input.data.encode_utf16().count() <= MAX_WRITE;
        if good { Ok(input) } else { Err(invalid()) }
    }

    fn key(&self) -> Key {
        let terminal = self.terminal_id.clone().unwrap_or_default();
        (self.thread_id.clone(), terminal)
    }
}

fn tagged(tag: &str, key: &Key, more: Value) -> Value {
    let mut error = json!({ "_tag": tag, "threadId": key.0, "terminalId": key.1 });
    if let (Some(error), Value::Object(more)) = (error.as_object_mut(), more) {
        error.extend(more);
    }
    failed(error)
}

fn unknown(key: &Key) -> Value {
    tagged("TerminalSessionLookupError", key, Value::Null)
}

fn defect_of(message: &str) -> Value {
    json!({ "name": "Error", "message": message })
}

/// "Terminal 2" for `term-2`, which can have a random part at the end.
fn plain_label(id: &str) -> String {
    let lower = id.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("terminal-")
        .or_else(|| lower.strip_prefix("term-"));
    let number = rest.and_then(|rest| {
        let end = rest
            .find(|character: char| !character.is_ascii_digit())
            .unwrap_or(rest.len());
        let (number, random) = rest.split_at(end);
        let shape: Vec<usize> = random.split('-').skip(1).map(str::len).collect();
        let hex = random
            .bytes()
            .all(|byte| byte == b'-' || byte.is_ascii_hexdigit());
        let good =
            random.is_empty() || (hex && random.starts_with('-') && shape == [8, 4, 4, 4, 12]);
        (good && !number.is_empty()).then(|| number.to_owned())
    });
    number.map_or_else(|| shorten(id), |number| format!("Terminal {number}"))
}

fn shorten(label: &str) -> String {
    let mut units = 0;
    label
        .chars()
        .take_while(|character| {
            units += character.len_utf16();
            units <= 128
        })
        .collect()
}

impl Session {
    fn label(&self, key: &Key) -> String {
        match &self.running.command {
            Some(command) if self.running.busy && !command.trim().is_empty() => {
                shorten(command.trim())
            }
            _ => plain_label(&key.1),
        }
    }

    fn status(&self) -> &'static str {
        match self.status {
            Status::Running => "running",
            Status::Exited => "exited",
            Status::Error => "error",
        }
    }

    fn pid(&self) -> Option<u32> {
        self.process.as_ref().map(|process| process.pid)
    }

    fn step(&mut self) -> u64 {
        self.sequence += 1;
        self.updated = crate::time::now();
        self.sequence
    }

    fn summary(&self, key: &Key) -> Value {
        json!({
            "threadId": key.0, "terminalId": key.1, "cwd": self.cwd,
            "worktreePath": self.worktree, "status": self.status(), "pid": self.pid(),
            "exitCode": self.exit.0, "exitSignal": self.exit.1,
            "hasRunningSubprocess": self.running.busy, "label": self.label(key),
            "updatedAt": self.updated,
        })
    }

    fn snapshot(&self, key: &Key, input: &Input) -> Value {
        let max = input.max_history_bytes;
        let missed = input
            .after_sequence
            .filter(|_| {
                input.session_generation.as_ref() == Some(&self.generation)
                    && self.sanitizer.is_clean()
            })
            .and_then(|after| {
                self.history
                    .since(after, self.sequence, max.unwrap_or(usize::MAX))
            });
        let incremental = missed.is_some();
        let history = missed.unwrap_or_else(|| {
            let whole = self.history.text() + &self.sanitizer.replay();
            match max {
                Some(max) => text::tail(&whole, max).to_owned(),
                None => whole,
            }
        });
        let mut snapshot = json!({
            "threadId": key.0, "terminalId": key.1, "cwd": self.cwd,
            "worktreePath": self.worktree, "status": self.status(), "pid": self.pid(),
            "supportsConditionalWrites": true, "history": history,
            "exitCode": self.exit.0, "exitSignal": self.exit.1, "label": self.label(key),
            "updatedAt": self.updated, "sequence": self.sequence,
            "sessionGeneration": self.generation, "cols": self.cols, "rows": self.rows,
        });
        if incremental {
            snapshot["incremental"] = true.into();
        }
        if let Some(error) = &self.error {
            snapshot["error"] = error.as_str().into();
        }
        snapshot
    }
}

impl State {
    /// The smallest window, so that every one of them can show the whole screen.
    fn shared_size(&self) -> Option<(u16, u16)> {
        let sizes = self.viewers.values().filter_map(|viewer| viewer.size);
        sizes.reduce(|one, other| (one.0.min(other.0), one.1.min(other.1)))
    }

    /// Every window answers the questions of a program. Only the first one is passed on.
    fn may_answer(&mut self, viewer: u64) -> bool {
        if !self.viewers.contains_key(&viewer) {
            return false;
        }
        let another = |(id, other): (&u64, &Viewer)| *id != viewer && other.answers;
        if self.viewers.iter().any(another) {
            return false;
        }
        if let Some(viewer) = self.viewers.get_mut(&viewer) {
            viewer.answers = true;
        }
        true
    }
}

impl Slot {
    fn new(key: Key) -> Self {
        Slot {
            key,
            state: Mutex::default(),
            events: broadcast::channel(WAITING_EVENTS).0,
            file: Mutex::new(0),
            paste_over: Notify::new(),
        }
    }

    fn publish(&self, state: &mut State, event: Event) {
        state.stamp += 1;
        // Nobody may be looking, which is fine.
        let _ = self.events.send((state.stamp, event));
    }

    fn publish_other(&self, state: &mut State, kind: &str, sequence: u64, more: Value) {
        let event = json!({
            "threadId": self.key.0, "terminalId": self.key.1, "sequence": sequence, "type": kind,
        });
        let event = merge(event, more).to_string().into();
        self.publish(state, Event::Other(event));
    }

    fn publish_activity(&self, state: &mut State, more: Value) {
        let Some(session) = &mut state.session else {
            return;
        };
        let sequence = session.step();
        let about = json!({
            "hasRunningSubprocess": session.running.busy, "label": session.label(&self.key),
        });
        self.publish_other(state, "activity", sequence, merge(about, more));
    }
}

fn merge(mut value: Value, more: Value) -> Value {
    if let (Some(value), Value::Object(more)) = (value.as_object_mut(), more) {
        value.extend(more);
    }
    value
}

fn plain(text: &str) -> String {
    URL_SAFE_NO_PAD.encode(text)
}

fn hash(text: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(text))
}

fn joined(thread: &str, key: &Key, encode: fn(&str) -> String) -> String {
    if key.1 == "term-1" {
        format!("terminal_{thread}.log")
    } else {
        format!("terminal_{thread}_{}.log", encode(&key.1))
    }
}

fn long_name(key: &Key) -> String {
    joined(&plain(&key.0), key, plain)
}

fn file_name(key: &Key) -> String {
    let name = long_name(key);
    if name.len() <= MAX_FILE_NAME {
        return name;
    }
    joined(&format!("sha256.{}", hash(&key.0)), key, hash)
}

/// The name that the first versions of the original gave the only terminal of a thread. One that
/// looks like a name of now could belong to another thread.
fn first_name(thread: &str) -> Option<String> {
    let safe = |sign: char| {
        if sign.is_ascii_alphanumeric() || "._-".contains(sign) {
            sign.to_string()
        } else {
            "_".repeat(sign.len_utf16())
        }
    };
    let name: String = thread.chars().map(safe).collect();
    let taken = name.to_ascii_lowercase().starts_with("terminal_");
    (!taken).then(|| name + ".log")
}

/// Takes the shell out of a session. The caller ends it after letting go of the lock.
fn detach(state: &mut State, slot: &Slot) -> Option<Process> {
    state.paste = None;
    slot.paste_over.notify_waiters();
    let session = state.session.as_mut()?;
    session.run += 1;
    let process = session.process.take()?;
    session.running = Running::default();
    session.status = Status::Exited;
    session.sanitizer.reset();
    session.updated = crate::time::now();
    Some(process)
}

/// One window's hold on a terminal. Letting go can make the terminal larger for the others.
struct Watching {
    terminals: Terminals,
    slot: Arc<Slot>,
    viewer: u64,
}

impl Drop for Watching {
    fn drop(&mut self) {
        let mut state = lock(&self.slot.state);
        if let Some(viewer) = state.viewers.get_mut(&self.viewer) {
            viewer.streams -= 1;
            if viewer.streams == 0 {
                state.viewers.remove(&self.viewer);
                self.terminals.fit(&self.slot, &mut state, None);
            }
        }
        drop(state);
        self.terminals.forget_unused(&self.slot);
    }
}

impl Terminals {
    pub fn new(data_dir: &Path) -> Result<Self, Failure> {
        let folder = data_dir.join("logs").join("terminals");
        std::fs::create_dir_all(&folder)?;
        let terminals = Terminals(Arc::new(Inner {
            id: crate::time::uuid(),
            folder,
            slots: Mutex::default(),
            closed: Mutex::default(),
            threads: Mutex::default(),
            list: broadcast::channel(256).0,
            unsaved: Mutex::default(),
            to_save: Notify::new(),
            started: Notify::new(),
            next: AtomicU64::new(1),
        }));
        tokio::spawn(terminals.clone().save_changes());
        tokio::spawn(terminals.clone().watch_commands());
        Ok(terminals)
    }

    fn slot(&self, key: &Key) -> Arc<Slot> {
        let mut slots = lock(&self.0.slots);
        let slot = slots
            .entry(key.clone())
            .or_insert_with(|| Arc::new(Slot::new(key.clone())));
        slot.clone()
    }

    fn found(&self, key: &Key) -> Option<Arc<Slot>> {
        lock(&self.0.slots).get(key).cloned()
    }

    fn slots_of(&self, thread: Option<&str>) -> Vec<Arc<Slot>> {
        let slots = lock(&self.0.slots);
        let wanted = slots
            .values()
            .filter(|slot| thread.is_none_or(|thread| slot.key.0 == thread));
        wanted.cloned().collect()
    }

    fn forget_unused(&self, slot: &Arc<Slot>) {
        let mut slots = lock(&self.0.slots);
        let state = lock(&slot.state);
        if state.session.is_none()
            && state.viewers.is_empty()
            && slots
                .get(&slot.key)
                .is_some_and(|held| Arc::ptr_eq(held, slot))
        {
            slots.remove(&slot.key);
        }
    }

    fn turn(&self, thread: &str) -> Arc<Mutex<()>> {
        let mut threads = lock(&self.0.threads);
        threads.retain(|name, turn| name == thread || Arc::strong_count(turn) > 1);
        threads.entry(thread.to_owned()).or_default().clone()
    }

    fn generation(&self) -> String {
        let next = self.0.next.fetch_add(1, Ordering::Relaxed);
        format!("{}:{next}", self.0.id)
    }

    fn changed(&self, key: &Key) {
        let _ = self.0.list.send(key.clone());
    }

    /// Gives the shell the size all windows can show, or the one asked for when none has said.
    fn fit(&self, slot: &Slot, state: &mut State, asked: Option<(u16, u16)>) {
        let Some((cols, rows)) = state.shared_size().or(asked) else {
            return;
        };
        let Some(session) = &mut state.session else {
            return;
        };
        let Some(process) = &session.process else {
            return;
        };
        if (session.cols, session.rows) == (cols, rows) {
            return;
        }
        if let Err(error) = process.resize(cols, rows) {
            eprintln!("A terminal could not change its size: {error}");
            return;
        }
        (session.cols, session.rows) = (cols, rows);
        slot.publish_activity(state, json!({ "cols": cols, "rows": rows }));
        self.changed(&slot.key);
    }

    fn file(&self, key: &Key) -> PathBuf {
        self.0.folder.join(file_name(key))
    }

    /// The file of a terminal, first under the name it has now and then under earlier ones.
    fn files(&self, key: &Key) -> Vec<PathBuf> {
        let mut names = vec![file_name(key), long_name(key)];
        names.extend(first_name(&key.0).filter(|_| key.1 == "term-1"));
        names.dedup();
        names.iter().map(|name| self.0.folder.join(name)).collect()
    }

    fn read_history(&self, key: &Key) -> Result<String, Value> {
        let read = || -> std::io::Result<String> {
            let path = self.file(key);
            if !path.exists()
                && let Some(earlier) = self.files(key).iter().find(|path| path.exists())
            {
                std::fs::rename(earlier, &path)?;
            }
            let mut file = std::fs::File::open(path)?;
            let length = file.metadata()?.len();
            file.seek(SeekFrom::Start(
                length.saturating_sub(text::MAX_BYTES as u64),
            ))?;
            let mut bytes = Vec::new();
            file.take(text::MAX_BYTES as u64).read_to_end(&mut bytes)?;
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        };
        match read() {
            Ok(text) => Ok(text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(error) => {
                let more = json!({ "operation": "read", "cause": defect_of(&error.to_string()) });
                Err(tagged("TerminalHistoryError", key, more))
            }
        }
    }

    fn save(&self, slot: &Slot) {
        let mut size = lock(&slot.file);
        let (text, append) = {
            let mut state = lock(&slot.state);
            let Some(session) = &mut state.session else {
                return;
            };
            if !session.history.is_unsaved() {
                return;
            }
            session.history.take_unsaved(*size)
        };
        let path = self.file(&slot.key);
        let written = if append {
            std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(&path)
                .and_then(|mut file| file.write_all(text.as_bytes()))
        } else {
            std::fs::write(&path, &text)
        };
        match written {
            Ok(()) => *size = text.len() + if append { *size } else { 0 },
            Err(error) => {
                eprintln!("A terminal's history was not saved: {error}");
                // Nobody knows how much arrived, so the next time writes all of it.
                if let Some(session) = &mut lock(&slot.state).session {
                    session.history.save_again();
                }
            }
        }
    }

    fn save_soon(&self, slot: &Arc<Slot>) {
        let mut unsaved = lock(&self.0.unsaved);
        if !unsaved.contains_key(&slot.key) {
            unsaved.insert(slot.key.clone(), slot.clone());
            self.0.to_save.notify_one();
        }
    }

    async fn save_changes(self) {
        loop {
            self.0.to_save.notified().await;
            tokio::time::sleep(SAVE_AFTER).await;
            let slots = std::mem::take(&mut *lock(&self.0.unsaved));
            let terminals = self.clone();
            let _ = tokio::task::spawn_blocking(move || {
                slots.values().for_each(|slot| terminals.save(slot));
            })
            .await;
        }
    }

    /// Hears what a shell prints and that it ended.
    fn hear(&self, slot: &Arc<Slot>, run: u64, output: Output) {
        let mut state = lock(&slot.state);
        let Some(session) = state.session.as_mut().filter(|session| session.run == run) else {
            return;
        };
        match output {
            Output::Text(text) => {
                let visible = session.sanitizer.push(&text);
                let sequence = session.step();
                let clean = session.sanitizer.is_clean();
                session.history.record(sequence, &visible, clean);
                slot.publish(&mut state, Event::Output(sequence, text.into()));
                drop(state);
                self.save_soon(slot);
            }
            Output::Exit { code, signal } => {
                session.process = None;
                session.running = Running::default();
                session.status = Status::Exited;
                session.sanitizer.reset();
                session.exit = (Some(code), signal);
                let sequence = session.step();
                state.paste = None;
                slot.paste_over.notify_waiters();
                let more = json!({ "exitCode": code, "exitSignal": signal });
                slot.publish_other(&mut state, "exited", sequence, more);
                drop(state);
                self.changed(&slot.key);
                self.drop_oldest();
            }
        }
    }

    /// Ended terminals keep their text in memory, but not without end.
    fn drop_oldest(&self) {
        let mut ended: Vec<_> = self
            .slots_of(None)
            .into_iter()
            .filter_map(|slot| {
                let state = lock(&slot.state);
                let session = state.session.as_ref()?;
                let updated = (session.status != Status::Running).then(|| session.updated.clone());
                drop(state);
                Some((updated?, slot.clone()))
            })
            .collect();
        ended.sort_by(|one, other| (&one.0, &one.1.key).cmp(&(&other.0, &other.1.key)));
        let extra = ended.len().saturating_sub(MAX_INACTIVE);
        for (updated, slot) in &ended[..extra] {
            // Whoever opens or ends terminals of this thread now goes first, and may be waiting for
            // this very shell to end.
            let turn = self.turn(&slot.key.0);
            let _turn = match turn.try_lock() {
                Ok(turn) => turn,
                Err(TryLockError::Poisoned(turn)) => turn.into_inner(),
                Err(TryLockError::WouldBlock) => continue,
            };
            self.save(slot);
            let mut state = lock(&slot.state);
            let rests = state.session.as_ref().is_some_and(|session| {
                session.status != Status::Running && session.updated == *updated
            });
            if !rests {
                continue;
            }
            state.session = None;
            drop(state);
            lock(&self.0.closed).insert(slot.key.clone());
            self.changed(&slot.key);
            self.forget_unused(slot);
        }
    }

    /// Starts a shell in a session that has none.
    fn start(&self, slot: &Arc<Slot>, folder: &str, (cols, rows): (u16, u16)) {
        let (run, environment) = {
            let mut state = lock(&slot.state);
            let Some(session) = &mut state.session else {
                return;
            };
            session.run += 1;
            session.cwd = folder.to_owned();
            (session.cols, session.rows) = (cols, rows);
            (session.exit, session.error) = ((None, None), None);
            let environment = environment::build(&session.environment, &session.unset, &slot.key.0);
            (session.run, environment)
        };
        let chosen = |name: &str| {
            let found = environment::get(&environment, name)
                .map(|value| value.to_string_lossy().into_owned());
            // This one is a setting of the server and not passed on, but a project may set it.
            found.or_else(|| std::env::var(name).ok())
        };
        let shells = pty::shells(cfg!(windows), chosen);
        let launch = Launch {
            shells: &shells,
            folder,
            environment: &environment,
            cols,
            rows,
        };
        let (terminals, heard) = (self.clone(), slot.clone());
        // Held until the start is announced, so that no output comes before it.
        let mut state = lock(&slot.state);
        let result = Process::start(&launch, move |output| terminals.hear(&heard, run, output));
        let generation = self.generation();
        let Some(session) = &mut state.session else {
            drop(state);
            if let Ok(process) = result {
                process.stop();
            }
            return;
        };
        session.generation = generation;
        let sequence = session.step();
        session.history.restart(sequence);
        match result {
            Ok(process) => {
                session.process = Some(process);
                session.status = Status::Running;
                slot.publish(&mut state, Event::Fresh);
            }
            Err(error) => {
                let message = error.to_string();
                session.status = Status::Error;
                session.error = Some(message.clone());
                slot.publish_other(&mut state, "error", sequence, json!({ "message": message }));
            }
        }
        drop(state);
        self.changed(&slot.key);
        self.0.started.notify_one();
    }

    /// Opens a terminal, or goes on with the one that is there. The thread's turn is held.
    fn open(&self, slot: &Arc<Slot>, input: &Input) -> Result<(), Value> {
        let folder = input.cwd.clone().unwrap_or_default();
        match std::fs::metadata(&folder) {
            Ok(info) if info.is_dir() => {}
            Ok(_) => {
                let error = json!({ "_tag": "TerminalCwdNotDirectoryError", "cwd": folder });
                return Err(failed(error));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let error = json!({ "_tag": "TerminalCwdNotFoundError", "cwd": folder });
                return Err(failed(error));
            }
            Err(error) => {
                return Err(failed(json!({
                    "_tag": "TerminalCwdStatError", "cwd": folder,
                    "cause": defect_of(&error.to_string()),
                })));
            }
        }
        let mut state = lock(&slot.state);
        let asked =
            |usual: (u16, u16)| (input.cols.unwrap_or(usual.0), input.rows.unwrap_or(usual.1));
        let shared = state.shared_size();
        let Some(session) = &mut state.session else {
            drop(state);
            let old = self.read_history(&slot.key)?;
            let session = Session {
                cwd: folder.clone(),
                worktree: input.worktree_path.clone().flatten(),
                status: Status::Exited,
                run: 0,
                process: None,
                history: History::new(&text::inherited(&old)),
                sanitizer: Sanitizer::default(),
                generation: self.generation(),
                exit: (None, None),
                updated: crate::time::now(),
                sequence: 0,
                typed: 0,
                cols: 0,
                rows: 0,
                running: Running::default(),
                environment: input.env.clone(),
                unset: input.unset.clone(),
                stop_on_settle: input.stop_on_settle.unwrap_or(false),
                error: None,
            };
            lock(&slot.state).session = Some(session);
            lock(&self.0.closed).remove(&slot.key);
            self.start(slot, &folder, shared.unwrap_or_else(|| asked(FIRST_SIZE)));
            return Ok(());
        };
        if let Some(stop) = input.stop_on_settle {
            session.stop_on_settle = stop;
        }
        let worktree = match &input.worktree_path {
            Some(path) => path.clone(),
            None => session.worktree.clone(),
        };
        let size = shared.unwrap_or_else(|| asked((session.cols, session.rows)));
        let same = session.cwd == folder
            && session.environment == input.env
            && session.unset == input.unset
            && session.worktree == worktree;
        if same && session.status == Status::Running {
            self.fit(slot, &mut state, Some(size));
            return Ok(());
        }
        let old = detach(&mut state, slot);
        if let Some(session) = &mut state.session {
            session.worktree = worktree;
            session.environment = input.env.clone();
            session.unset = input.unset.clone();
            let sequence = session.sequence;
            session.history.clear(sequence, true);
            session.sanitizer.reset();
        }
        drop(state);
        if let Some(old) = old {
            old.stop();
        }
        self.save(slot);
        self.start(slot, &folder, size);
        Ok(())
    }

    /// Ends a terminal. The thread's turn is held.
    fn close_one(&self, key: &Key, delete_history: bool) {
        if let Some(slot) = self.found(key) {
            let process = detach(&mut lock(&slot.state), &slot);
            if let Some(process) = process {
                process.stop();
            }
            self.save(&slot);
            let mut state = lock(&slot.state);
            if let Some(mut session) = state.session.take() {
                slot.publish_other(&mut state, "closed", session.step(), Value::Null);
                lock(&self.0.closed).insert(key.clone());
                self.changed(key);
            }
            drop(state);
            self.forget_unused(&slot);
            // A save that had begun ends before the file goes.
            drop(lock(&slot.file));
        }
        if delete_history {
            self.files(key).iter().for_each(|path| remove(path));
        }
    }

    fn close(&self, input: &Input) {
        let turn = self.turn(&input.thread_id);
        let _turn = lock(&turn);
        if input.terminal_id.is_some() {
            return self.close_one(&input.key(), input.delete_history);
        }
        for slot in self.slots_of(Some(&input.thread_id)) {
            self.close_one(&slot.key, false);
        }
        if input.delete_history {
            // Every terminal the thread had, also those from before this server started.
            // Names that were too long are hashed, for each terminal by itself.
            let (whole, hashed) = (plain(&input.thread_id), hash(&input.thread_id));
            let threads = [whole, format!("sha256.{hashed}")].map(|id| format!("terminal_{id}"));
            let first = first_name(&input.thread_id);
            for entry in std::fs::read_dir(&self.0.folder)
                .into_iter()
                .flatten()
                .flatten()
            {
                let name = entry.file_name().to_string_lossy().into_owned();
                let of_thread = threads.iter().any(|thread| {
                    let rest = name.strip_prefix(thread);
                    rest.is_some_and(|rest| rest == ".log" || rest.starts_with('_'))
                });
                if of_thread || first.as_ref() == Some(&name) {
                    remove(&entry.path());
                }
            }
        }
    }

    /// For a thread that is deleted: its terminals end, also busy ones, and nothing of them stays.
    pub fn close_for_good(&self, thread: &str) {
        self.close(&Input {
            thread_id: thread.to_owned(),
            delete_history: true,
            ..Input::default()
        });
    }

    fn look(&self, slot: &Slot, table: &Table) -> Option<Running> {
        let state = lock(&slot.state);
        let process = state.session.as_ref()?.process.as_ref()?;
        Some(table.inspect(
            process.pid,
            &process.shell,
            process.foreground(),
            cfg!(windows),
        ))
    }

    /// Whether a command runs in one of a thread's terminals that settling would not close.
    #[allow(dead_code)] // For the thread actions, which are written on the other branch.
    pub fn is_busy(&self, thread: &str) -> bool {
        let table = Table::read(&mut sysinfo::System::new());
        self.slots_of(Some(thread)).iter().any(|slot| {
            let stays = lock(&slot.state)
                .session
                .as_ref()
                .is_some_and(|session| !session.stop_on_settle);
            stays && self.look(slot, &table).is_some_and(|running| running.busy)
        })
    }

    /// When a thread is done, its terminals end, except those where a command still runs.
    #[allow(dead_code)] // For the thread actions, which are written on the other branch.
    pub fn close_on_settle(&self, thread: &str) {
        let turn = self.turn(thread);
        let _turn = lock(&turn);
        let slots = self.slots_of(Some(thread));
        if slots.is_empty() {
            return;
        }
        let table = Table::read(&mut sysinfo::System::new());
        for slot in slots {
            let always = lock(&slot.state)
                .session
                .as_ref()
                .is_some_and(|session| session.stop_on_settle);
            if always
                || self
                    .look(&slot, &table)
                    .is_some_and(|running| !running.busy)
            {
                self.close_one(&slot.key, false);
            }
        }
    }

    /// Ends every shell, for when the server stops. What they printed is saved.
    pub fn stop_all(&self) {
        std::thread::scope(|scope| {
            for slot in self.slots_of(None) {
                scope.spawn(move || {
                    let process = detach(&mut lock(&slot.state), &slot);
                    if let Some(process) = process {
                        process.stop();
                    }
                    self.save(&slot);
                });
            }
        });
    }

    async fn watch_commands(self) {
        // What each terminal was doing at the last look, and for how many looks.
        let mut seen: HashMap<(Key, u64), (u64, Running, u32)> = HashMap::new();
        let mut system = Some(sysinfo::System::new());
        let mut skipped = 0;
        loop {
            let mut now = Vec::new();
            for slot in self.slots_of(None) {
                let state = lock(&slot.state);
                if let Some(session) = &state.session
                    && session.process.is_some()
                {
                    let mark = session.sequence + session.typed;
                    now.push((slot.clone(), session.run, mark));
                }
            }
            if now.is_empty() {
                seen.clear();
                self.0.started.notified().await;
                continue;
            }
            tokio::time::sleep(LOOK_EVERY).await;
            // The list of all programs is not free, so terminals at rest are looked at less.
            let wait =
                now.iter().map(
                    |(slot, run, mark)| match seen.get(&(slot.key.clone(), *run)) {
                        Some((last, running, 2..)) if last == mark => {
                            if running.busy {
                                5
                            } else {
                                30
                            }
                        }
                        _ => 1,
                    },
                );
            skipped += 1;
            if skipped < wait.min().unwrap_or(1) {
                continue;
            }
            skipped = 0;
            let mut reader = system.take().unwrap_or_default();
            let read = tokio::task::spawn_blocking(move || (Table::read(&mut reader), reader));
            let Ok((table, reader)) = read.await else {
                continue;
            };
            system = Some(reader);
            let mut next = HashMap::new();
            for (slot, run, mark) in now {
                let Some(running) = self.look(&slot, &table) else {
                    continue;
                };
                let mut state = lock(&slot.state);
                let Some(session) = state
                    .session
                    .as_mut()
                    .filter(|session| session.run == run && session.process.is_some())
                else {
                    continue;
                };
                let mut mark = mark;
                if session.running != running {
                    session.running = running.clone();
                    slot.publish_activity(&mut state, Value::Null);
                    self.changed(&slot.key);
                    mark += 1;
                }
                let id = (slot.key.clone(), run);
                let looks = match seen.get(&id) {
                    Some((last, before, looks)) if *last == mark && *before == running => looks + 1,
                    _ => 1,
                };
                next.insert(id, (mark, running, looks));
            }
            seen = next;
        }
    }

    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Terminals) -> T + Send + 'static,
    ) -> Result<T, Failure> {
        let terminals = self.clone();
        Ok(tokio::task::spawn_blocking(move || work(&terminals)).await?)
    }

    pub async fn handle(
        &self,
        method: &str,
        payload: Value,
        reply: &Reply,
    ) -> Result<Result<String, Value>, Failure> {
        let input = match Input::read(payload, method) {
            Ok(input) => input,
            Err(invalid) => return Ok(Err(invalid)),
        };
        let done = Ok(Ok("null".to_owned()));
        match method {
            "terminal.open" => {
                if input.cwd.is_none() {
                    return Err("a terminal needs a folder".into());
                }
                self.blocking(move |terminals| {
                    let turn = terminals.turn(&input.thread_id);
                    let _turn = lock(&turn);
                    let slot = terminals.slot(&input.key());
                    let opened = terminals.open(&slot, &input).map(|()| {
                        let state = lock(&slot.state);
                        let session = state.session.as_ref();
                        session
                            .map(|session| session.snapshot(&slot.key, &Input::default()))
                            .unwrap_or_default()
                            .to_string()
                    });
                    terminals.forget_unused(&slot);
                    opened
                })
                .await
            }
            "terminal.attach" => self.show(input, reply, true).await,
            "terminal.observe" => self.show(input, reply, false).await,
            "terminal.write" => Ok(self.write(&input, reply.connection).await),
            "terminal.resize" => {
                let viewer = reply.connection;
                self.blocking(move |terminals| terminals.resize(&input, viewer))
                    .await?;
                done
            }
            "terminal.clear" => {
                self.blocking(move |terminals| terminals.clear(&input))
                    .await
            }
            "terminal.close" => {
                self.blocking(move |terminals| terminals.close(&input))
                    .await?;
                done
            }
            _ => Err("not a terminal method".into()),
        }
    }

    fn resize(&self, input: &Input, viewer: u64) {
        let turn = self.turn(&input.thread_id);
        let _turn = lock(&turn);
        let (Some(slot), Some(cols), Some(rows)) =
            (self.found(&input.key()), input.cols, input.rows)
        else {
            return;
        };
        let mut state = lock(&slot.state);
        if let Some(viewer) = state.viewers.get_mut(&viewer) {
            viewer.size = Some((cols, rows));
        }
        self.fit(&slot, &mut state, Some((cols, rows)));
    }

    fn clear(&self, input: &Input) -> Result<String, Value> {
        let turn = self.turn(&input.thread_id);
        let _turn = lock(&turn);
        let key = input.key();
        let slot = self.found(&key).ok_or_else(|| unknown(&key))?;
        let mut state = lock(&slot.state);
        let generation = self.generation();
        let session = state.session.as_mut().ok_or_else(|| unknown(&key))?;
        session.sanitizer.cleared();
        let sequence = session.step();
        let clean = session.sanitizer.is_clean();
        session.history.clear(sequence, clean);
        session.generation = generation;
        let held = session.sanitizer.replay();
        let more = if held.is_empty() {
            Value::Null
        } else {
            json!({ "pendingControlSequence": held })
        };
        slot.publish_other(&mut state, "cleared", sequence, more);
        drop(state);
        self.save_soon(&slot);
        Ok("null".into())
    }

    /// Opens or finds the terminal and gives the first picture of it, with what follows it.
    #[allow(clippy::type_complexity)]
    fn first(
        &self,
        input: &Input,
        may_open: bool,
        watching: &Option<Watching>,
    ) -> Result<Option<(Arc<Slot>, Value, u64, broadcast::Receiver<(u64, Event)>)>, Value> {
        let turn = self.turn(&input.thread_id);
        let _turn = lock(&turn);
        let key = input.key();
        let slot = match watching {
            Some(watching) => watching.slot.clone(),
            None => self.found(&key).ok_or_else(|| unknown(&key))?,
        };
        if may_open {
            let mut state = lock(&slot.state);
            // Resizes own a window's size after the first, because a retry repeats the old one.
            if let (Some(watching), Some(cols), Some(rows)) = (watching, input.cols, input.rows)
                && let Some(viewer) = state.viewers.get_mut(&watching.viewer)
            {
                viewer.size.get_or_insert((cols, rows));
            }
            let there = state
                .session
                .as_ref()
                .map(|session| session.process.is_some());
            let open = match there {
                None if input.resume && lock(&self.0.closed).contains(&key) => return Ok(None),
                None if input.cwd.is_none() => return Err(unknown(&key)),
                None => true,
                Some(running) => {
                    !running && !input.resume && input.cwd.is_some() && input.restart_if_not_running
                }
            };
            if !open {
                let asked = input.cols.zip(input.rows);
                self.fit(&slot, &mut state, asked);
                if let (Some(session), Some(stop), false) =
                    (&mut state.session, input.stop_on_settle, input.resume)
                {
                    session.stop_on_settle = stop;
                }
            }
            drop(state);
            if open {
                self.open(&slot, input)?;
            }
        }
        let state = lock(&slot.state);
        let session = state.session.as_ref().ok_or_else(|| unknown(&key))?;
        let snapshot = session.snapshot(&key, input);
        // Taken together with the picture, so nothing is missed and nothing comes twice.
        let events = slot.events.subscribe();
        let stamp = state.stamp;
        drop(state);
        Ok(Some((slot, snapshot, stamp, events)))
    }

    async fn show(
        &self,
        mut input: Input,
        reply: &Reply,
        may_open: bool,
    ) -> Result<Result<String, Value>, Failure> {
        let done = Ok(Ok("null".to_owned()));
        let key = input.key();
        let closed = json!({ "type": "closed", "threadId": key.0, "terminalId": key.1 });
        let watching = may_open.then(|| {
            let slot = {
                // Counted while the list is held, so that nobody forgets the slot in between.
                let mut slots = lock(&self.0.slots);
                let slot = slots
                    .entry(key.clone())
                    .or_insert_with(|| Arc::new(Slot::new(key.clone())))
                    .clone();
                lock(&slot.state)
                    .viewers
                    .entry(reply.connection)
                    .or_default()
                    .streams += 1;
                slot
            };
            Watching {
                terminals: self.clone(),
                slot,
                viewer: reply.connection,
            }
        });
        let asked = input.clone();
        let first = self
            .blocking(move |terminals| {
                let first = terminals.first(&asked, may_open, &watching);
                (watching, first)
            })
            .await?;
        // Kept until the stream ends, however it ends.
        let (_watching, first) = first;
        let (slot, snapshot, mut floor, mut events) = match first {
            Err(error) => return Ok(Err(error)),
            Ok(None) => {
                reply.chunk(&closed.to_string()).await;
                return std::future::pending().await;
            }
            Ok(Some(first)) => first,
        };
        let picture =
            |snapshot: Value| json!({ "type": "snapshot", "snapshot": snapshot }).to_string();
        if !reply.chunk(&picture(snapshot)).await {
            return done;
        }
        // The place to go on from was only for the first picture.
        (input.after_sequence, input.session_generation) = (None, None);
        let mut sent = Instant::now();
        let mut waiting = None;
        loop {
            let next = match waiting.take() {
                Some(event) => Ok(event),
                None => events.recv().await,
            };
            let values = match next {
                Ok((stamp, _)) if stamp <= floor => continue,
                Ok((_, Event::Other(event))) => event.to_string(),
                Ok((_, Event::Output(mut sequence, text))) => {
                    // The first letter goes out at once; a flood goes out in larger pieces.
                    if let Some(rest) = GATHER.checked_sub(sent.elapsed()) {
                        tokio::time::sleep(rest).await;
                    }
                    let mut data = text.to_string();
                    while data.len() < MAX_CHUNK {
                        match events.try_recv() {
                            Ok((_, Event::Output(next, more))) => {
                                data.push_str(&more);
                                sequence = next;
                            }
                            Ok(other) => {
                                waiting = Some(other);
                                break;
                            }
                            Err(broadcast::error::TryRecvError::Lagged(_)) => {
                                // Said only once, so it is kept for the next round.
                                waiting = Some((u64::MAX, Event::Fresh));
                                break;
                            }
                            Err(_) => break,
                        }
                    }
                    json!({
                        "threadId": key.0, "terminalId": key.1, "sequence": sequence,
                        "type": "output", "data": data,
                    })
                    .to_string()
                }
                Ok((_, Event::Fresh)) | Err(broadcast::error::RecvError::Lagged(_)) => {
                    let state = lock(&slot.state);
                    events = slot.events.subscribe();
                    floor = state.stamp;
                    state.session.as_ref().map_or_else(
                        || closed.to_string(),
                        |session| picture(session.snapshot(&key, &input)),
                    )
                }
                Err(broadcast::error::RecvError::Closed) => return done,
            };
            if !reply.chunk(&values).await {
                return done;
            }
            sent = Instant::now();
        }
    }

    async fn write(&self, input: &Input, viewer: u64) -> Result<String, Value> {
        let key = input.key();
        let changed = || Err(failed(json!({ "_tag": "TerminalProcessChangedError" })));
        let Some(slot) = self.found(&key) else {
            return if input.expected_pid.is_some() {
                changed()
            } else {
                Err(unknown(&key))
            };
        };
        let phase = input
            .bracketed_paste
            .as_deref()
            .or(input.plain_write.as_deref());
        let bracketed = input.bracketed_paste.is_some();
        let bytes = |data: &str| -> Vec<u8> {
            if input.binary {
                // One byte per character, for programs that ask for such mouse reports.
                data.chars()
                    .map(|character| character as u32 as u8)
                    .collect()
            } else {
                data.as_bytes().to_vec()
            }
        };
        let mut first_run = None;
        loop {
            let over = slot.paste_over.notified();
            tokio::pin!(over);
            over.as_mut().enable();
            {
                let mut state = lock(&slot.state);
                let state = &mut *state;
                let answers = !input.reply || state.may_answer(viewer);
                let Some(session) = &mut state.session else {
                    return if input.expected_pid.is_some() {
                        changed()
                    } else {
                        Err(unknown(&key))
                    };
                };
                let pid = session.pid();
                if input.expected_pid.is_some() && pid != input.expected_pid {
                    return changed();
                }
                let not_running = || Err(tagged("TerminalNotRunningError", &key, Value::Null));
                // What waited for a paste was meant for the shell of that moment.
                let same = *first_run.get_or_insert(session.run) == session.run;
                let Some(process) = session.process.as_ref().filter(|_| same) else {
                    return if same && session.status == Status::Exited {
                        Ok("null".into())
                    } else {
                        not_running()
                    };
                };
                if !answers {
                    return Ok("null".into());
                }
                let wrong = |cause: &str| {
                    let more = json!({
                        "terminalPid": process.pid, "cause": defect_of(cause),
                    });
                    Err(tagged("TerminalWriteError", &key, more))
                };
                let mut send = |data: &str| {
                    session.typed += 1;
                    match process.write(bytes(data)) {
                        Ok(()) => Ok("null".into()),
                        Err(error) => wrong(&error.to_string()),
                    }
                };
                if phase.is_some()
                    && (input.binary || input.reply || (bracketed && input.plain_write.is_some()))
                {
                    return wrong("Invalid split terminal write");
                }
                let taken = state.paste.is_some();
                let mine = state.paste.as_mut().filter(|paste| paste.owner == viewer);
                match (phase, mine) {
                    (Some("continue" | "end" | "abort"), mine) => {
                        let Some(paste) = mine.filter(|paste| paste.bracketed == bracketed) else {
                            return if phase == Some("abort") {
                                Ok("null".into())
                            } else {
                                wrong("Split terminal write is no longer active")
                            };
                        };
                        paste.end = last_bytes(&(paste.end.clone() + &input.data));
                        paste.last = Instant::now();
                        if phase == Some("continue") {
                            return send(&input.data);
                        }
                        if phase == Some("end") && bracketed && !paste.end.ends_with(PASTE_END) {
                            return wrong("Missing end of bracketed paste");
                        }
                        state.paste = None;
                        slot.paste_over.notify_waiters();
                        return match phase {
                            Some("end") => send(&input.data),
                            _ if bracketed => send(PASTE_END),
                            _ => Ok("null".into()),
                        };
                    }
                    (Some(_), Some(_)) => return wrong("Split terminal write already active"),
                    _ if taken => {}
                    (Some(_), None) => {
                        if bracketed && !input.data.starts_with(PASTE_START) {
                            return wrong("Missing start of bracketed paste");
                        }
                        let sent = send(&input.data);
                        state.paste = Some(Paste {
                            owner: viewer,
                            bracketed,
                            last: Instant::now(),
                            end: last_bytes(&input.data),
                        });
                        let run = session.run;
                        tokio::spawn(end_paste(slot.clone(), viewer, run));
                        return sent;
                    }
                    (None, _) => return send(&input.data),
                }
            }
            over.await;
        }
    }

    /// The list of terminals, and every change to it.
    pub async fn follow_list(&self, reply: &Reply) -> Result<String, Value> {
        let mut changes = self.0.list.subscribe();
        let mut whole = true;
        loop {
            let values = if whole {
                let mut list: Vec<_> = self
                    .slots_of(None)
                    .iter()
                    .filter_map(|slot| {
                        let state = lock(&slot.state);
                        let session = state.session.as_ref()?;
                        Some((
                            session.updated.clone(),
                            slot.key.clone(),
                            session.summary(&slot.key),
                        ))
                    })
                    .collect();
                list.sort_by(|one, other| (&other.0, &one.1).cmp(&(&one.0, &other.1)));
                let list: Vec<_> = list.into_iter().map(|(_, _, summary)| summary).collect();
                whole = false;
                json!({ "type": "snapshot", "terminals": list, "managerId": self.0.id })
            } else {
                match changes.recv().await {
                    Ok(key) => {
                        let slot = self.found(&key);
                        let summary = slot.and_then(|slot| {
                            let state = lock(&slot.state);
                            Some(state.session.as_ref()?.summary(&key))
                        });
                        match summary {
                            Some(summary) => json!({ "type": "upsert", "terminal": summary }),
                            None => {
                                json!({ "type": "remove", "threadId": key.0, "terminalId": key.1 })
                            }
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        whole = true;
                        changes = self.0.list.subscribe();
                        continue;
                    }
                    Err(broadcast::error::RecvError::Closed) => return Ok("null".into()),
                }
            };
            if !reply.chunk(&values.to_string()).await {
                return Ok("null".into());
            }
        }
    }
}

fn last_bytes(text: &str) -> String {
    text::tail(text, PASTE_END.len()).to_owned()
}

/// Closes a paste whose sender has gone, or everything typed later would count as pasted.
async fn end_paste(slot: Arc<Slot>, viewer: u64, run: u64) {
    loop {
        let rest = {
            let mut state = lock(&slot.state);
            let Some(session) = state.session.as_ref().filter(|session| session.run == run) else {
                return;
            };
            let Some(paste) = state.paste.as_ref().filter(|paste| paste.owner == viewer) else {
                return;
            };
            let rest = PASTE_IDLE.checked_sub(paste.last.elapsed());
            if rest.is_none() {
                if let Some(process) = session.process.as_ref().filter(|_| paste.bracketed) {
                    let _ = process.write(PASTE_END.into());
                }
                state.paste = None;
                slot.paste_over.notify_waiters();
            }
            rest
        };
        match rest {
            Some(rest) => tokio::time::sleep(rest + Duration::from_millis(5)).await,
            None => return,
        }
    }
}

fn remove(path: &Path) {
    if let Err(error) = std::fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("A terminal's history was not deleted: {error}");
    }
}

pub fn register(registry: &mut Registry, data_dir: &Path) -> Result<(), Failure> {
    registry.share(Arc::new(Terminals::new(data_dir)?));
    let follow = |call: Call| async move {
        let terminals = call.app.shared::<Terminals>();
        Ok(terminals.follow_list(&call.reply).await)
    };
    registry.method("subscribeTerminalMetadata", "terminal:read", follow);
    for (method, scope) in [
        ("terminal.open", "terminal:operate"),
        ("terminal.attach", "terminal:operate"),
        ("terminal.observe", "terminal:read"),
        ("terminal.write", "terminal:operate"),
        ("terminal.resize", "terminal:operate"),
        ("terminal.clear", "terminal:operate"),
        ("terminal.close", "terminal:operate"),
    ] {
        registry.method(method, scope, move |call| handle(method, call));
    }
    Ok(())
}

async fn handle(method: &'static str, call: Call) -> Outcome {
    let payload = match method {
        "terminal.open" | "terminal.attach" => with_worktree(&call.app, call.payload).await?,
        _ => call.payload,
    };
    let terminals = call.app.shared::<Terminals>();
    terminals.handle(method, payload, &call.reply).await
}

/// A terminal inside a thread's own worktree belongs to that worktree, whatever the client says.
async fn with_worktree(app: &App, mut payload: Value) -> Result<Value, Failure> {
    let thread = payload["threadId"].as_str().unwrap_or_default().to_owned();
    let worktree = app
        .db
        .read(move |connection| crate::thread::worktree(connection, &thread))
        .await?;
    if let Some(worktree) = worktree
        && payload["cwd"]
            .as_str()
            .is_none_or(|cwd| Path::new(cwd).starts_with(&worktree))
    {
        payload["worktreePath"] = worktree.into();
    }
    Ok(payload)
}

#[cfg(test)]
mod tests;
