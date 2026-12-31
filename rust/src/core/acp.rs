//! Agents that speak the Agent Client Protocol: one connector for all of them, also for Google's.

use super::accounts::{self, Account, GOOGLE};
use super::acp_offer::{Offer, Wish};
use super::events::Event;
use super::google;
use super::ids;
use super::program::{self, Output, Program};
use super::runs::{self, End, Plan, text};
use super::streaming::{self, Mode, Writing};
use super::turn::{Asked, Item, Turn, failure};
use super::{prompt, store};
use crate::App;
use crate::db::Failure;
use crate::mcp_servers::Servers;
use crate::time;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::time::timeout;

const MAX_TOOL_OUTPUT: usize = 16_000;
/// `agy acp` 1.5.0+ treats an overlapping `session/prompt` as a mid-turn steer.
const PROMPT_STEERING_VERSION: (u64, u64, u64) = (1, 5, 0);
/// Maximum time to keep listening after a prompt settles while a non-daemon background tool runs.
const POST_SETTLE_HOLD: Duration = Duration::from_secs(30 * 60);
/// Grace period after the last outliving tool finishes to let `agy` start a follow-up reply.
const POST_SETTLE_GRACE: Duration = Duration::from_secs(5);

fn parse_acp_version(raw: &str) -> Option<(u64, u64, u64)> {
    for (idx, ch) in raw.char_indices() {
        if !ch.is_ascii_digit() {
            continue;
        }
        let rest = &raw[idx..];
        let mut parts = rest.split('.');
        let (Some(a), Some(b), Some(c)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let (Ok(major), Ok(minor)) = (a.parse::<u64>(), b.parse::<u64>()) else {
            continue;
        };
        let patch_digits: String = c.chars().take_while(|ch| ch.is_ascii_digit()).collect();
        if let Ok(patch) = patch_digits.parse::<u64>() {
            return Some((major, minor, patch));
        }
    }
    None
}

pub(super) fn supports_prompt_steering(init: &Value) -> bool {
    let version = text(&init["agentInfo"], "version");
    parse_acp_version(version).is_some_and(|v| v >= PROMPT_STEERING_VERSION)
}
struct PermissionOption {
    id: String,
    kind: String,
    name: String,
}

struct ElicitationChoice {
    const_val: String,
    label: String,
}

struct ElicitationField {
    id: String,
    multi_select: bool,
    has_other: bool,
    choices: Vec<ElicitationChoice>,
}

impl ElicitationField {
    fn resolve_choice(&self, raw: &str) -> Option<String> {
        self.choices
            .iter()
            .find(|c| c.const_val == raw || c.label == raw)
            .map(|c| c.const_val.clone())
    }

    fn apply_answer(&self, answers: &Value, content: &mut serde_json::Map<String, Value>) {
        let Some(raw) = answers.get(&self.id) else {
            return;
        };
        if self.choices.is_empty() {
            if let Some(s) = raw.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                content.insert(self.id.clone(), json!(s));
            }
            return;
        }
        if self.multi_select {
            let items: Vec<&str> = match raw {
                Value::Array(arr) => arr.iter().filter_map(Value::as_str).collect(),
                Value::String(s) => vec![s.as_str()],
                _ => Vec::new(),
            };
            let mut selected = Vec::new();
            let mut custom = Vec::new();
            for item in items {
                let trimmed = item.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Some(val) = self.resolve_choice(trimmed) {
                    if !selected.contains(&val) {
                        selected.push(val);
                    }
                } else if self.has_other {
                    custom.push(trimmed.to_owned());
                }
            }
            if !selected.is_empty() {
                content.insert(self.id.clone(), json!(selected));
            }
            if !custom.is_empty() {
                content.insert(format!("{}_other", self.id), json!(custom.join(", ")));
            }
            return;
        }
        let chosen = raw
            .as_str()
            .or_else(|| {
                raw.as_array()
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
            })
            .map(str::trim)
            .unwrap_or_default();
        if chosen.is_empty() {
            return;
        }
        if let Some(val) = self.resolve_choice(chosen) {
            content.insert(self.id.clone(), json!(val));
        } else if self.has_other {
            content.insert(format!("{}_other", self.id), json!(chosen));
        }
    }
}

enum WaitingKind {
    Permission {
        question_id: Option<String>,
        options: Vec<PermissionOption>,
    },
    Elicitation {
        fields: Vec<ElicitationField>,
    },
}

struct Waiting {
    rpc_id: Value,
    kind: WaitingKind,
}

impl Waiting {
    fn cancel(&self) -> Value {
        match &self.kind {
            WaitingKind::Permission { .. } => json!({
                "jsonrpc": "2.0",
                "id": self.rpc_id,
                "result": { "outcome": { "outcome": "cancelled" } },
            }),
            WaitingKind::Elicitation { .. } => json!({
                "jsonrpc": "2.0",
                "id": self.rpc_id,
                "result": { "action": "cancel" },
            }),
        }
    }

    fn respond(&self, answer: &Value) -> Value {
        match &self.kind {
            WaitingKind::Elicitation { fields } => {
                let mut content = serde_json::Map::new();
                for field in fields {
                    field.apply_answer(&answer["answers"], &mut content);
                }
                if content.is_empty() {
                    return self.cancel();
                }
                json!({
                    "jsonrpc": "2.0",
                    "id": self.rpc_id,
                    "result": { "action": "accept", "content": Value::Object(content) },
                })
            }
            WaitingKind::Permission {
                question_id,
                options,
            } => {
                if let Some(question_id) = question_id {
                    let chosen = answer["answers"][question_id]
                        .as_str()
                        .or_else(|| {
                            answer["answers"][question_id]
                                .as_array()
                                .and_then(|list| list.first())
                                .and_then(Value::as_str)
                        })
                        .unwrap_or_default();
                    let picked = options
                        .iter()
                        .find(|opt| opt.id == chosen || opt.name == chosen);
                    let outcome = match picked {
                        Some(opt) => json!({ "outcome": "selected", "optionId": opt.id }),
                        None => json!({ "outcome": "cancelled" }),
                    };
                    return json!({
                        "jsonrpc": "2.0",
                        "id": self.rpc_id,
                        "result": { "outcome": outcome },
                    });
                }
                let find_kind = |kind: &str| {
                    options
                        .iter()
                        .find(|opt| opt.kind == kind && !opt.id.is_empty())
                        .map(|opt| opt.id.as_str())
                };
                let decision = text(answer, "decision");
                let outcome = match decision {
                    "acceptForSession" | "acceptAlways" => find_kind("allow_always")
                        .or_else(|| find_kind("allow_once"))
                        .map(|id| json!({ "outcome": "selected", "optionId": id }))
                        .unwrap_or_else(|| json!({ "outcome": "cancelled" })),
                    "accept" => find_kind("allow_once")
                        .or_else(|| find_kind("allow_always"))
                        .map(|id| json!({ "outcome": "selected", "optionId": id }))
                        .unwrap_or_else(|| json!({ "outcome": "cancelled" })),
                    "decline" => find_kind("reject_once")
                        .or_else(|| find_kind("reject_always"))
                        .map(|id| json!({ "outcome": "selected", "optionId": id }))
                        .unwrap_or_else(|| json!({ "outcome": "cancelled" })),
                    _ => json!({ "outcome": "cancelled" }),
                };
                json!({
                    "jsonrpc": "2.0",
                    "id": self.rpc_id,
                    "result": { "outcome": outcome },
                })
            }
        }
    }
}

struct PendingSteer {
    prompt_id: u64,
    message_id: String,
    ready: bool,
}

struct PromptOutcome {
    all_done: bool,
    steered: Vec<String>,
}

struct SessionState {
    next_id: u64,
    in_flight: Vec<u64>,
    steers: Vec<PendingSteer>,
    ended: bool,
}

impl SessionState {
    fn new(next_id: u64, prompt_id: u64) -> Self {
        Self {
            next_id,
            in_flight: vec![prompt_id],
            steers: Vec::new(),
            ended: false,
        }
    }

    fn has_pending_steers(&self) -> bool {
        !self.steers.is_empty()
    }

    fn mark_steers_ready(&mut self) {
        for steer in &mut self.steers {
            steer.ready = true;
        }
    }

    fn take_ready_steers(&mut self, idle: bool) -> Vec<String> {
        if self.steers.is_empty() {
            return Vec::new();
        }
        let mut ready = Vec::new();
        let mut remaining = Vec::new();
        for steer in std::mem::take(&mut self.steers) {
            if idle || steer.ready {
                ready.push(steer.message_id);
            } else {
                remaining.push(steer);
            }
        }
        self.steers = remaining;
        ready
    }

    fn finish_prompt(&mut self, resp_id: u64, ok: bool, hold_open: bool) -> Option<PromptOutcome> {
        let pos = self.in_flight.iter().position(|id| *id == resp_id)?;
        self.in_flight.remove(pos);
        let mut steered = Vec::new();
        if let Some(idx) = self.steers.iter().position(|s| s.prompt_id == resp_id) {
            let steer = self.steers.remove(idx);
            if ok {
                steered.push(steer.message_id);
            }
        }
        let all_done = self.in_flight.is_empty();
        if all_done {
            if !hold_open {
                self.ended = true;
            }
            if ok {
                for steer in std::mem::take(&mut self.steers) {
                    steered.push(steer.message_id);
                }
            }
        } else {
            self.mark_steers_ready();
        }
        Some(PromptOutcome { all_done, steered })
    }
}

/// What a live process of an agent was started with. Changing any of these needs a fresh process.
#[derive(Clone, PartialEq)]
struct Launch {
    program: PathBuf,
    account: Account,
    cwd: String,
    full_access: bool,
    /// The tools of the person.
    servers: Servers,
}

/// Live session metadata kept between turns while the process stays warm.
struct Idle {
    next_id: u64,
    wish: Wish,
}

pub struct Session {
    pub instance: String,
    /// The agent's name, for the words that a person reads.
    who: &'static str,
    offer: Offer,
    session_id: String,
    launch: Launch,
    program: Program,
    can_steer: bool,
    gone: AtomicBool,
    stopped: AtomicBool,
    waiting: Mutex<HashMap<String, Waiting>>,
    state: Mutex<SessionState>,
    /// Receives parsed JSON-RPC messages from the background stdout reader during an active turn.
    sink: Mutex<Option<mpsc::UnboundedSender<Value>>>,
    /// Present only while the session is idle between turns and ready to be reused.
    idle: tokio::sync::Mutex<Option<Idle>>,
    /// Counts finished turns so `stop` can wait for the active turn to settle.
    ends: watch::Sender<u64>,
}

impl Session {
    /// Sends a follow-up `session/prompt` on the live session while a turn is running.
    pub async fn steer(&self, app: &App, message: &Value) -> Result<bool, Failure> {
        if !self.can_steer
            || self.stopped.load(Ordering::Acquire)
            || self.gone.load(Ordering::Acquire)
        {
            return Ok(false);
        }
        let read = prompt::read(&app.identity.data_dir, message);
        let body = read.text.clone();
        let blocks = read.for_acp(body).await;
        let mut state = self.state.lock().unwrap_or_else(|held| held.into_inner());
        if state.ended || self.stopped.load(Ordering::Acquire) || self.gone.load(Ordering::Acquire)
        {
            return Ok(false);
        }
        let prompt_id = state.next_id;
        state.next_id += 1;
        let sent = self.program.send(&json!({
            "jsonrpc": "2.0",
            "id": prompt_id,
            "method": "session/prompt",
            "params": {
                "sessionId": self.session_id,
                "prompt": blocks,
            },
        }));
        if !sent {
            return Ok(false);
        }
        state.in_flight.push(prompt_id);
        state.steers.push(PendingSteer {
            prompt_id,
            message_id: text(message, "id").to_owned(),
            ready: false,
        });
        Ok(true)
    }

    pub fn answer(&self, request: &str, answer: &Value) -> bool {
        let waiting = self
            .waiting
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .remove(request);
        let Some(waiting) = waiting else {
            return false;
        };
        self.program.send(&waiting.respond(answer))
    }

    fn cancel_waiting(&self) {
        let drained: Vec<Waiting> = {
            let mut waiting = self.waiting.lock().unwrap_or_else(|held| held.into_inner());
            waiting.drain().map(|(_, item)| item).collect()
        };
        for item in drained {
            let _ = self.program.send(&item.cancel());
        }
    }

    pub async fn stop(&self) -> bool {
        self.stopped.store(true, Ordering::Release);
        self.gone.store(true, Ordering::Release);
        self.cancel_waiting();
        let mut ends = self.ends.subscribe();
        let before = *ends.borrow_and_update();
        let active = !self
            .state
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .ended;
        if active
            && self.program.send(&json!({
                "jsonrpc": "2.0",
                "method": "session/cancel",
                "params": { "sessionId": self.session_id },
            }))
        {
            let _ = timeout(
                Duration::from_secs(3),
                ends.wait_for(|count| *count > before),
            )
            .await;
        }
        self.sink
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .take();
        self.idle.lock().await.take();
        self.program.kill().await;
        true
    }

    /// Closes an idle or retired process immediately.
    pub async fn close(&self) {
        self.gone.store(true, Ordering::Release);
        self.cancel_waiting();
        self.sink
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .take();
        self.idle.lock().await.take();
        self.program.kill().await;
    }
}

fn non_empty_error(program: &Program, fallback: &str) -> String {
    let complaint = program.complaint();
    let last = complaint
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty());
    match last {
        Some(detail) => format!("{fallback}: {detail}"),
        None => fallback.to_owned(),
    }
}

/// The code for "sign in first".
pub(super) const SIGNED_OUT: i64 = -32000;

pub(super) fn rpc_error_message(who: &str, error: &Value) -> String {
    if error["code"] == SIGNED_OUT && who != "Google" {
        return format!("Sign in to {who} first, in Settings under Providers.");
    }
    let message = text(error, "message");
    let detail = error["data"]
        .as_str()
        .or_else(|| error["data"]["details"].as_str())
        .unwrap_or_default()
        .trim();
    match (message.is_empty(), detail.is_empty()) {
        (false, false) if !message.contains(detail) => format!("{message}: {detail}"),
        (false, _) => message.to_owned(),
        (true, false) => detail.to_owned(),
        (true, true) => format!("{who} could not complete the request."),
    }
}

async fn next_event(output: &mut Output) -> Result<Option<Value>, Failure> {
    loop {
        let Some(line) = output.next_line().await? else {
            return Ok(None);
        };
        // Skip any non-JSON startup or launcher noise on stdout.
        if let Ok(value) = serde_json::from_str::<Value>(&line) {
            return Ok(Some(value));
        }
    }
}

/// Where the messages of an agent come from: its output, or what the reader of a live session passes on.
pub(super) trait Heard {
    async fn message(&mut self) -> Result<Option<Value>, Failure>;
}

impl Heard for Output {
    async fn message(&mut self) -> Result<Option<Value>, Failure> {
        next_event(self).await
    }
}

impl Heard for mpsc::UnboundedReceiver<Value> {
    async fn message(&mut self) -> Result<Option<Value>, Failure> {
        Ok(self.recv().await)
    }
}

/// An error of the agent itself keeps its code, because "sign in first" has one.
pub(super) enum Refused {
    Agent(Value),
    Link(String),
}

impl Refused {
    pub(super) fn words(&self, who: &str) -> String {
        match self {
            Refused::Agent(error) => rpc_error_message(who, error),
            Refused::Link(words) => words.clone(),
        }
    }
}

/// The two sides of a conversation with an agent while it is set up.
pub(super) struct Line<'a, H> {
    pub(super) who: &'static str,
    pub(super) program: &'a Program,
    pub(super) heard: &'a mut H,
    pub(super) next_id: &'a mut u64,
}

impl<H: Heard> Line<'_, H> {
    pub(super) async fn call(
        &mut self,
        method: &str,
        params: Value,
        wait: Duration,
    ) -> Result<Value, Failure> {
        let done = self.ask(method, params, wait).await;
        done.map_err(|refused| refused.words(self.who).into())
    }

    pub(super) async fn ask(
        &mut self,
        method: &str,
        params: Value,
        wait: Duration,
    ) -> Result<Value, Refused> {
        let id = *self.next_id;
        *self.next_id += 1;
        let closed = || {
            let words = format!("{} closed before answering", self.who);
            Refused::Link(non_empty_error(self.program, &words))
        };
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if !self.program.send(&message) {
            return Err(closed());
        }
        let received = timeout(wait, async {
            loop {
                let Ok(Some(value)) = self.heard.message().await else {
                    return Err(closed());
                };
                if value["method"].is_string() {
                    if !value["id"].is_null() {
                        let _ = self.program.send(&json!({
                            "jsonrpc": "2.0",
                            "id": value["id"],
                            "error": { "code": -32601, "message": "Method not supported during setup" },
                        }));
                    }
                    continue;
                }
                if value["id"].as_u64() == Some(id) {
                    if !value["error"].is_null() {
                        return Err(Refused::Agent(value["error"].clone()));
                    }
                    return Ok(value["result"].clone());
                }
            }
        })
        .await;
        received.unwrap_or_else(|_| {
            let words = format!("{} timed out during {method}.", self.who);
            Err(Refused::Link(words))
        })
    }

    pub(super) async fn hello(&mut self) -> Result<Value, Failure> {
        let mut can = json!({
            "fs": { "readTextFile": false, "writeTextFile": false },
            "terminal": false,
        });
        if self.who != "Google" {
            can["auth"] = json!({ "terminal": true });
        }
        let hello = json!({
            "protocolVersion": 1,
            "clientCapabilities": can,
            "clientInfo": {
                "name": "slop-factory",
                "title": "Slop Factory",
                "version": env!("CARGO_PKG_VERSION"),
            },
        });
        self.call("initialize", hello, Duration::from_secs(45))
            .await
    }

    /// Gives a session the model, effort and mode that a turn wants, where they are not so already.
    async fn set(
        &mut self,
        session: &str,
        offer: &Offer,
        now: Option<&Wish>,
        wish: &Wish,
    ) -> Result<(), Failure> {
        for (method, mut params, must) in offer.steps(now, wish) {
            params["sessionId"] = json!(session);
            let done = self.call(method, params, Duration::from_secs(20)).await;
            if must {
                done?;
            }
        }
        Ok(())
    }
}

fn mode_of(plan: &Plan) -> Result<(&'static str, &'static str), Failure> {
    match (
        text(&plan.thread, "interactionMode"),
        text(&plan.thread, "runtimeMode"),
    ) {
        ("plan", _) => Ok(("plan", "plan")),
        ("default", "auto") => Ok(("auto", "auto")),
        ("default", "auto-accept-edits") => Ok(("default", "auto-accept-edits")),
        ("default", "full-access") => Ok(("default", "full-access")),
        ("default", "approval-required") => Ok(("default", "approval-required")),
        _ => Err(super::UNKNOWN_MODE.into()),
    }
}

pub(super) fn build_command(
    program_path: &Path,
    account: &Account,
    cwd: &str,
    full_access: bool,
) -> tokio::process::Command {
    let mut command = program::command(program_path);
    account.prepare(&mut command);
    command
        .current_dir(cwd)
        .args(account.acp_words())
        .args(&account.arguments);
    if full_access && account.driver == GOOGLE {
        command.arg("--dangerously-skip-permissions");
    }
    command
}

struct Started {
    program: Program,
    output: Output,
    next_id: u64,
    session_id: String,
    resumed: bool,
    can_steer: bool,
    offer: Offer,
}

async fn start_acp(
    launch: &Launch,
    plan: &mut Plan,
    wish: &Wish,
    resume: Option<&str>,
) -> Result<Started, Failure> {
    let account = &launch.account;
    let command = build_command(&launch.program, account, &plan.turn.cwd, launch.full_access);
    let who = account.agent_name();
    let google = account.driver == GOOGLE;
    let (program, mut output) = Program::start(command)?;
    let mut next_id = 1u64;
    let setup = async {
        let mut line = Line {
            who,
            program: &program,
            heard: &mut output,
            next_id: &mut next_id,
        };
        let init = line.hello().await?;
        let can_steer = google && supports_prompt_steering(&init);
        // The other agents say in an answer when nobody is signed in, and asking them would open a page.
        if google
            && let Some(methods) = init["authMethods"].as_array()
            && !methods.is_empty()
        {
            let method_id = methods
                .iter()
                .filter_map(|m| m["id"].as_str())
                .find(|id| *id == "oauth-personal")
                .or_else(|| methods.first().and_then(|m| m["id"].as_str()))
                .unwrap_or("oauth-personal");
            let method = json!({ "methodId": method_id });
            line.call("authenticate", method, Duration::from_secs(30))
                .await?;
        }
        let servers = crate::mcp_servers::for_acp(&launch.servers, &init["agentCapabilities"]);
        let place = json!({ "cwd": plan.turn.cwd, "mcpServers": servers });
        let mut begun = None;
        let back = way_back(google, &init["agentCapabilities"]);
        if let Some(native) = resume {
            if let Some(method) = back {
                let mut asked = place.clone();
                asked["sessionId"] = json!(native);
                let wait = Duration::from_secs(if method == "session/load" { 90 } else { 30 });
                if let Ok(found) = line.call(method, asked, wait).await {
                    let id = found["sessionId"].as_str().filter(|id| !id.is_empty());
                    begun = Some((id.unwrap_or(native).to_owned(), true, found));
                }
            }
            if begun.is_none() {
                // The saved conversation is gone or unusable; start fresh and hand off prior history.
                plan.lost = true;
                plan.provider_thread["nativeThreadRef"] = Value::Null;
            }
        }
        let (session_id, resumed, answer) = match begun {
            Some(begun) => begun,
            None => {
                let created = line
                    .call("session/new", place, Duration::from_secs(60))
                    .await?;
                let id = created["sessionId"].as_str().filter(|id| !id.is_empty());
                let id = id.ok_or_else(|| format!("{who} did not return a session ID."))?;
                (id.to_owned(), false, created)
            }
        };
        let offer = Offer::read(google, &answer);
        line.set(&session_id, &offer, None, wish).await?;
        Ok::<_, Failure>((session_id, resumed, can_steer, offer))
    }
    .await;
    match setup {
        Ok((session_id, resumed, can_steer, offer)) => Ok(Started {
            program,
            output,
            next_id,
            session_id,
            resumed,
            can_steer,
            offer,
        }),
        Err(error) => {
            program.kill().await;
            Err(error)
        }
    }
}

/// How an agent goes on with a saved conversation, if it can.
fn way_back(google: bool, can: &Value) -> Option<&'static str> {
    if google || can["sessionCapabilities"]["resume"].is_object() {
        Some("session/resume")
    } else {
        (can["loadSession"] == true).then_some("session/load")
    }
}

fn spawn_reader(session: Arc<Session>, mut output: Output) {
    tokio::spawn(async move {
        while let Ok(Some(value)) = next_event(&mut output).await {
            let mut rejected = None;
            {
                let mut sink = session.sink.lock().unwrap_or_else(|held| held.into_inner());
                match sink.as_ref() {
                    Some(tx) => {
                        if let Err(err) = tx.send(value) {
                            *sink = None;
                            rejected = Some(err.0);
                        }
                    }
                    None => rejected = Some(value),
                }
            }
            if let Some(value) = rejected
                && value["method"].is_string()
                && !value["id"].is_null()
            {
                let _ = session.program.send(&json!({
                    "jsonrpc": "2.0",
                    "id": value["id"],
                    "error": { "code": -32601, "message": "Session is idle" },
                }));
            }
        }
        session.gone.store(true, Ordering::Release);
        session
            .sink
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .take();
    });
}

fn spawn_turn(
    session: Arc<Session>,
    app: App,
    turn: Turn,
    wish: Wish,
    runtime_mode: &'static str,
    mut rx: mpsc::UnboundedReceiver<Value>,
) {
    tokio::spawn(async move {
        let mut tracker = Active::new(turn.clone(), Mode::of(&app), wish.model.clone());
        let result = listen(&app, &session, &mut tracker, &mut rx, runtime_mode).await;
        session
            .sink
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .take();
        let next_id = {
            let mut state = session
                .state
                .lock()
                .unwrap_or_else(|held| held.into_inner());
            state.ended = true;
            state.next_id
        };
        let (status, problem) = if session.stopped.load(Ordering::Acquire) {
            ("interrupted", None)
        } else if let Err(error) = &result {
            let text = error.to_string();
            let detail = if text.is_empty() {
                non_empty_error(
                    &session.program,
                    &format!("{} could not complete the turn", session.who),
                )
            } else {
                text
            };
            ("failed", Some(classify_error(&detail)))
        } else if let Some(limit) = quota_notice(&tracker.said, time::now_ms()) {
            // Some agents end a turn at its quota as if it were done, with a warning as the reply.
            ("failed", Some(limit))
        } else {
            ("completed", None)
        };
        let reusable = matches!(result, Ok(true))
            && status == "completed"
            && !session.stopped.load(Ordering::Acquire)
            && !session.gone.load(Ordering::Acquire);
        if reusable {
            *session.idle.lock().await = Some(Idle { next_id, wish });
        } else {
            session.gone.store(true, Ordering::Release);
            session.cancel_waiting();
            session.program.kill().await;
        }
        session.ends.send_modify(|count| *count += 1);
        let (events, turn_fields, conversation) = tracker.finish(status);
        let end = End {
            status,
            failure: problem,
            turn: turn_fields,
            conversation,
        };
        if runs::finish(&app, &turn, end, events).await.is_err() {
            eprintln!("Could not store the end of a turn");
        }
        if turn.driver == GOOGLE {
            let refresh_app = app.clone();
            let instance_id = turn.instance.clone();
            tokio::spawn(async move {
                super::providers::look_at_instance_limits(&refresh_app, &instance_id).await;
            });
        }
    });
}

async fn try_reuse(
    session: &Arc<Session>,
    app: &App,
    plan: &Plan,
    wish: &Wish,
    runtime_mode: &'static str,
) -> Result<bool, Failure> {
    let Some(mut idle) = session.idle.lock().await.take() else {
        return Ok(false);
    };
    let (tx, mut rx) = mpsc::unbounded_channel();
    {
        let mut sink = session.sink.lock().unwrap_or_else(|held| held.into_inner());
        *sink = Some(tx);
    }
    let mut line = Line {
        who: session.who,
        program: &session.program,
        heard: &mut rx,
        next_id: &mut idle.next_id,
    };
    let configured = line
        .set(&session.session_id, &session.offer, Some(&idle.wish), wish)
        .await;
    if configured.is_err() || session.gone.load(Ordering::Acquire) {
        session
            .sink
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .take();
        return Ok(false);
    }
    let fresh = Fresh {
        attach: false,
        resumed: true,
    };
    let prepared = prepare(app, plan, &session.session_id, &session.offer, fresh).await;
    let prompt_blocks = match prepared {
        Ok(blocks) => blocks,
        Err(error) => {
            session.close().await;
            return Err(error);
        }
    };
    let prompt_id = idle.next_id;
    session.stopped.store(false, Ordering::Release);
    {
        let mut state = session
            .state
            .lock()
            .unwrap_or_else(|held| held.into_inner());
        *state = SessionState::new(prompt_id + 1, prompt_id);
    }
    let sent = session.program.send(&json!({
        "jsonrpc": "2.0",
        "id": prompt_id,
        "method": "session/prompt",
        "params": {
            "sessionId": session.session_id,
            "prompt": prompt_blocks,
        },
    }));
    if !sent {
        session.close().await;
        return Err(format!("{} closed before receiving the prompt.", session.who).into());
    }
    spawn_turn(
        session.clone(),
        app.clone(),
        plan.turn.clone(),
        wish.clone(),
        runtime_mode,
        rx,
    );
    Ok(true)
}

/// Starts a turn, reusing the live process when it fits.
pub async fn begin(
    app: &App,
    plan: &Plan,
    known: Option<Arc<Session>>,
) -> Result<Arc<Session>, Failure> {
    let account = accounts::find(app, &plan.turn.instance).ok_or(accounts::GONE)?;
    let program_path = account.program()?;
    let google = account.driver == GOOGLE;
    let choice = &plan.run["modelSelection"];
    if google && !text(choice, "model").starts_with("gemini-") {
        return Err("Choose a Gemini model for Google.".into());
    }
    let mut discovered: Vec<Value> = app
        .shared::<super::Core>()
        .providers
        .all()
        .into_iter()
        .find(|one| one["instanceId"] == account.id)
        .and_then(|one| one["models"].as_array().cloned())
        .unwrap_or_default();
    if google && discovered.is_empty() {
        let found = google::discover(&program_path, &account).await;
        discovered = found.unwrap_or_default();
    }
    let (mode, runtime_mode) = mode_of(plan)?;
    let wish = if google {
        Wish {
            model: google::resolve_model(choice, &discovered)?,
            options: Vec::new(),
            mode,
        }
    } else {
        Wish::read(choice, mode)
    };
    let full_access = runtime_mode == "full-access";
    let launch = Launch {
        program: program_path.clone(),
        account: account.clone(),
        cwd: plan.turn.cwd.clone(),
        full_access,
        servers: crate::mcp_servers::on(app),
    };
    let mut plan = plan.clone();
    plan.without_copy();
    if let Some(known) = known {
        let fits = known.launch == launch
            && plan.native_thread() == Some(known.session_id.as_str())
            && !known.gone.load(Ordering::Acquire);
        if fits && try_reuse(&known, app, &plan, &wish, runtime_mode).await? {
            return Ok(known);
        }
        known.close().await;
    }
    let resume = plan.native_thread().map(str::to_owned);
    let started = start_acp(&launch, &mut plan, &wish, resume.as_deref()).await?;
    let fresh = Fresh {
        attach: true,
        resumed: started.resumed,
    };
    let offer = &started.offer;
    let prepared = prepare(app, &plan, &started.session_id, offer, fresh).await;
    let prompt_blocks = match prepared {
        Ok(blocks) => blocks,
        Err(error) => {
            started.program.kill().await;
            return Err(error);
        }
    };
    let prompt_id = started.next_id;
    let (tx, rx) = mpsc::unbounded_channel();
    let session = Arc::new(Session {
        who: account.agent_name(),
        offer: started.offer,
        instance: account.id,
        session_id: started.session_id,
        launch,
        program: started.program,
        can_steer: started.can_steer,
        gone: AtomicBool::new(false),
        stopped: AtomicBool::new(false),
        waiting: Mutex::new(HashMap::new()),
        state: Mutex::new(SessionState::new(prompt_id + 1, prompt_id)),
        sink: Mutex::new(Some(tx)),
        idle: tokio::sync::Mutex::new(None),
        ends: watch::Sender::new(0),
    });
    spawn_reader(session.clone(), started.output);
    let sent = session.program.send(&json!({
        "jsonrpc": "2.0",
        "id": prompt_id,
        "method": "session/prompt",
        "params": {
            "sessionId": session.session_id,
            "prompt": prompt_blocks,
        },
    }));
    if !sent {
        session.close().await;
        return Err(format!("{} closed before receiving the prompt.", session.who).into());
    }
    spawn_turn(
        session.clone(),
        app.clone(),
        plan.turn.clone(),
        wish,
        runtime_mode,
        rx,
    );
    Ok(session)
}

/// How a turn finds its session.
struct Fresh {
    /// The process is new, so the thread gets to know of it.
    attach: bool,
    resumed: bool,
}

async fn prepare(
    app: &App,
    plan: &Plan,
    native: &str,
    offer: &Offer,
    Fresh { attach, resumed }: Fresh,
) -> Result<Value, Failure> {
    let (whole, id, scratch) = (
        plan.clone(),
        native.to_owned(),
        app.identity.scratch.to_string(),
    );
    let (before, computer) = app
        .db
        .read(move |tx| {
            let computer = prompt::whole_computer(
                tx,
                &scratch,
                text(&whole.thread, "projectId"),
                &whole.turn.cwd,
            )?;
            Ok((prompt::earlier(tx, &whole, &id)?, computer))
        })
        .await?;
    let message = prompt::read(&app.identity.data_dir, &plan.message);
    let body = before.note + &before.earlier.before(&message.text);
    let turn = &plan.turn;
    let now = time::now();
    let session = attach.then(|| {
        json!({
            "id": turn.session,
            "driver": turn.driver,
            "providerInstanceId": turn.instance,
            "status": "ready",
            "cwd": turn.cwd,
            "model": plan.run["modelSelection"]["model"],
            "lastError": null,
            "capabilities": super::providers::capabilities(turn.driver),
            "startupPhase": if resumed { "resume" } else { "launch" },
            "createdAt": now,
            "updatedAt": now,
        })
    });
    let mut events = runs::running(plan, native, session, &json!({}));
    events.push(turn.record(&json!({})));
    events.extend(before.earlier.delivered(native, "inline", &turn.run_meta()));
    runs::store_running(app, plan, native, events).await?;
    let body = match text(&plan.thread, "interactionMode") {
        "plan" if !offer.plans() => format!(
            "<system-reminder>Only make a plan now. Do not change files or run commands that change something.</system-reminder>\n{body}"
        ),
        _ => body,
    };
    // A command of the agent only counts at the very beginning.
    let is_command = turn.driver != GOOGLE && message.text.starts_with('/');
    let full_text = if is_command {
        message.text.clone()
    } else if resumed {
        body
    } else {
        let about = prompt::about_this_app(accounts::harness(turn.driver));
        format!("{about}\n{computer}\n{body}")
    };
    Ok(message.for_acp(full_text).await)
}

struct ToolState {
    name: String,
    kind_hint: String,
    title_hint: String,
    started: String,
    params: Value,
    /// The change of a file that the agent showed.
    change: Option<Change>,
}

struct ThoughtState {
    id: String,
    native: String,
    started: String,
    text: String,
}

struct Active {
    turn: Turn,
    mode: Mode,
    model: String,
    writing: Option<(String, Writing)>,
    thought: Option<ThoughtState>,
    tools: HashMap<String, ToolState>,
    plan_id: Option<(String, String)>,
    reply_open: bool,
    segment: u64,
    window: i64,
    /// Latest per-call context window usage reported by `usage_update`, kept separate from cumulative turn totals.
    context_used: Option<i64>,
    last_usage: Value,
    /// Usage accumulated from earlier `session/prompt` calls in a steered turn.
    base_input: i64,
    base_cached: i64,
    base_output: i64,
    base_thinking: i64,
    turn_input: i64,
    turn_cached: i64,
    turn_output: i64,
    turn_thinking: i64,
    has_usage: bool,
    /// What the agent wrote in this turn, up to `SAID`, to see whether it only says that a limit is reached.
    said: String,
}

/// How much of a reply is kept to read a notice of a limit in it.
const SAID: usize = 600;

impl Active {
    fn new(turn: Turn, mode: Mode, model: String) -> Self {
        // The others tell their window, or it stays unknown.
        let window = if turn.driver == GOOGLE {
            google::GEMINI_WINDOW
        } else {
            0
        };
        Self {
            turn,
            mode,
            model,
            writing: None,
            thought: None,
            tools: HashMap::new(),
            plan_id: None,
            reply_open: false,
            segment: 0,
            window,
            context_used: None,
            last_usage: Value::Null,
            base_input: 0,
            base_cached: 0,
            base_output: 0,
            base_thinking: 0,
            turn_input: 0,
            turn_cached: 0,
            turn_output: 0,
            turn_thinking: 0,
            has_usage: false,
            said: String::new(),
        }
    }

    /// Commits the current prompt's token totals before a follow-up prompt reports its own.
    fn commit_prompt_usage(&mut self) {
        self.base_input += self.turn_input;
        self.base_cached += self.turn_cached;
        self.base_output += self.turn_output;
        self.base_thinking += self.turn_thinking;
        self.turn_input = 0;
        self.turn_cached = 0;
        self.turn_output = 0;
        self.turn_thinking = 0;
    }

    /// Whether a non-daemon background command or scheduled wake is still running after a prompt settles.
    fn has_outliving_tools(&self) -> bool {
        self.tools.values().any(|tool| {
            if tool.name == "schedule"
                || matches!(
                    tool.title_hint.as_str(),
                    "Run schedule" | "Running schedule"
                )
            {
                return true;
            }
            let is_exec = tool.name == "run_command" || tool.kind_hint == "execute";
            is_exec && tool.params["IsDaemon"] != true
        })
    }

    /// Closes any open reply/thought at a steer boundary so post-steer output starts a fresh segment.
    fn begin_new_segment(&mut self) -> Vec<Event> {
        let mut events = self.close_thought("completed");
        events.extend(self.close_writing("completed"));
        self.segment += 1;
        self.reply_open = false;
        self.said.clear();
        events
    }

    fn due(&self) -> Option<std::time::Instant> {
        self.writing.as_ref().and_then(|(_, writing)| writing.due())
    }

    fn flush(&mut self) -> Vec<Event> {
        let Some((_, writing)) = self.writing.as_mut() else {
            return Vec::new();
        };
        let (native, started) = (writing.native.clone(), writing.started.clone());
        match writing.flush() {
            Some(shown) => self
                .turn
                .reply(&native, shown, "running", &started, &json!({})),
            None => Vec::new(),
        }
    }

    fn close_writing(&mut self, status: &str) -> Vec<Event> {
        let Some((_, writing)) = self.writing.take() else {
            return Vec::new();
        };
        if writing.text().is_empty() {
            return Vec::new();
        }
        self.turn.reply(
            &writing.native,
            writing.text(),
            status,
            &writing.started,
            &json!({}),
        )
    }

    fn close_thought(&mut self, status: &str) -> Vec<Event> {
        let Some(thought) = self.thought.take() else {
            return Vec::new();
        };
        let trimmed = thought.text.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let item = Item {
            native: &thought.native,
            reference: None,
            node: &self.turn.node,
            kind: "reasoning",
            status,
            started: &thought.started,
            title: json!("Thinking"),
            fields: json!({ "text": trimmed, "streaming": false }),
        };
        let id = ids::item("turn-item", self.turn.driver, &thought.native);
        vec![self.turn.item(&id, &item)]
    }

    fn record_usage(&mut self, used: Option<i64>, size: Option<i64>, usage: &Value) -> Vec<Event> {
        if let Some(size) = size.filter(|n| *n > 0) {
            self.window = size;
        }
        if let Some(used) = used.filter(|n| *n > 0) {
            self.context_used = Some(used);
        }
        let context_used = self.context_used;
        if let Some(counted) = counted_usage(usage, self.window, context_used) {
            self.has_usage = true;
            self.turn_input = counted.input_total;
            self.turn_cached = counted.cached;
            self.turn_output = counted.output;
            self.turn_thinking = counted.thinking;
            self.last_usage = counted.token_usage.clone();
            return vec![self.turn.record(&json!({
                "tokenUsage": counted.token_usage,
                "model": self.model,
            }))];
        }
        if let Some(used) = context_used {
            let token_usage = json!({
                "usedTokens": used,
                "maxTokens": known_window(self.window),
                "updatedAt": time::now(),
            });
            self.last_usage = token_usage.clone();
            return vec![self.turn.record(&json!({
                "tokenUsage": token_usage,
                "model": self.model,
            }))];
        }
        Vec::new()
    }

    fn handle_update(&mut self, update: &Value) -> Vec<Event> {
        match text(update, "sessionUpdate") {
            "agent_message_chunk" => {
                let mut events = self.close_thought("completed");
                let delta = chunk_text(&update["content"]);
                if delta.is_empty() {
                    return events;
                }
                self.reply_open = true;
                if self.said.len() < SAID {
                    self.said.push_str(delta);
                }
                let id = text(update, "messageId");
                let key = if id.is_empty() { "reply" } else { id };
                if self
                    .writing
                    .as_ref()
                    .is_some_and(|(current, _)| current != key)
                {
                    events.extend(self.close_writing("completed"));
                }
                let created = self.writing.is_none();
                let segment = self.segment;
                let (_, writing) = self.writing.get_or_insert_with(|| {
                    let native = if segment == 0 {
                        format!("{}:msg:{key}", self.turn.native)
                    } else {
                        format!("{}:msg:s{segment}:{key}", self.turn.native)
                    };
                    (key.to_owned(), Writing::new(native, self.mode))
                });
                if created {
                    events.push(self.turn.place(&writing.native));
                }
                let (native, started) = (writing.native.clone(), writing.started.clone());
                if let Some(shown) = writing.add(delta) {
                    events.extend(
                        self.turn
                            .reply(&native, shown, "running", &started, &json!({})),
                    );
                }
                events
            }
            "agent_thought_chunk" => {
                let mut events = self.close_writing("completed");
                let delta = chunk_text(&update["content"]);
                if delta.is_empty() {
                    return events;
                }
                self.reply_open = true;
                let id = text(update, "messageId");
                let key = if id.is_empty() { "thought" } else { id };
                if self
                    .thought
                    .as_ref()
                    .is_some_and(|current| current.id != key)
                {
                    events.extend(self.close_thought("completed"));
                }
                let segment = self.segment;
                let thought = self.thought.get_or_insert_with(|| ThoughtState {
                    id: key.to_owned(),
                    native: if segment == 0 {
                        format!("{}:thought:{key}", self.turn.native)
                    } else {
                        format!("{}:thought:s{segment}:{key}", self.turn.native)
                    },
                    started: time::now(),
                    text: String::new(),
                });
                thought.text.push_str(delta);
                events
            }
            "tool_call" | "tool_call_update" => {
                let mut events = self.close_thought("completed");
                events.extend(self.close_writing("completed"));
                let tool_id = text(update, "toolCallId");
                if tool_id.is_empty() {
                    return events;
                }
                let name = text(update, "name");
                let kind_hint = text(update, "kind");
                let title_hint = text(update, "title");
                let params = update
                    .get("rawInput")
                    .filter(|value| value.is_object())
                    .or_else(|| update.get("args").filter(|value| value.is_object()))
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let first = !self.tools.contains_key(tool_id);
                let tool = self
                    .tools
                    .entry(tool_id.to_owned())
                    .or_insert_with(|| ToolState {
                        name: name.to_owned(),
                        kind_hint: kind_hint.to_owned(),
                        title_hint: title_hint.to_owned(),
                        started: time::now(),
                        params: params.clone(),
                        change: None,
                    });
                if !name.is_empty() {
                    tool.name = name.to_owned();
                }
                if !kind_hint.is_empty() {
                    tool.kind_hint = kind_hint.to_owned();
                }
                if !title_hint.is_empty() {
                    tool.title_hint = title_hint.to_owned();
                }
                if !params.as_object().is_none_or(serde_json::Map::is_empty) {
                    tool.params = params;
                }
                if let Some(change) = Change::read(update) {
                    tool.change = Some(change);
                }
                let status = match text(update, "status") {
                    "completed" => "completed",
                    "failed" => "failed",
                    _ => "running",
                };
                let finished = status != "running";
                let output = finished.then(|| acp_tool_output(update));
                let (kind, title, fields) = tool.shown(output.as_deref());
                let native = format!("{}:tool:{tool_id}", self.turn.native);
                let mut shown = self.turn.tool(&Item {
                    native: &native,
                    reference: Some(tool_id),
                    node: &ids::item("node", self.turn.driver, &native),
                    kind,
                    status,
                    started: &tool.started,
                    title,
                    fields,
                });
                if !first && !finished {
                    shown.remove(0);
                }
                events.extend(shown);
                if finished {
                    self.tools.remove(tool_id);
                    self.reply_open = false;
                }
                events
            }
            "plan" => {
                let Some(entries) = update["entries"].as_array() else {
                    return Vec::new();
                };
                let steps: Vec<(String, String, String)> = entries
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, entry)| {
                        let content = text(entry, "content").trim();
                        if content.is_empty() {
                            return None;
                        }
                        let status = match text(entry, "status") {
                            "completed" => "completed",
                            "in_progress" => "in_progress",
                            _ => "pending",
                        };
                        Some((
                            format!("step-{}", idx + 1),
                            content.to_owned(),
                            status.to_owned(),
                        ))
                    })
                    .collect();
                if steps.is_empty() {
                    return Vec::new();
                }
                let (plan_id, started) = self
                    .plan_id
                    .get_or_insert_with(|| (self.turn.plan_id(), time::now()))
                    .clone();
                let native = format!("{}:plan", self.turn.native);
                self.turn
                    .todo((&native, None), &plan_id, &started, &steps, None)
            }
            "usage_update" => {
                self.reply_open = false;
                self.record_usage(
                    update["used"].as_i64(),
                    update["size"].as_i64(),
                    &update["_meta"]["antigravity"]["turnUsage"],
                )
            }
            _ => Vec::new(),
        }
    }

    fn finish(mut self, status: &str) -> (Vec<Event>, Value, Value) {
        let part = if status == "completed" {
            "completed"
        } else {
            "interrupted"
        };
        let mut events = self.close_thought(part);
        events.extend(self.close_writing(part));
        for (tool_id, tool) in std::mem::take(&mut self.tools) {
            let native = format!("{}:tool:{tool_id}", self.turn.native);
            let (kind, title, fields) = tool.shown(None);
            events.extend(self.turn.tool(&Item {
                native: &native,
                reference: Some(&tool_id),
                node: &ids::item("node", self.turn.driver, &native),
                kind,
                status: part,
                started: &tool.started,
                title,
                fields,
            }));
        }
        let mut turn_fields = json!({ "model": self.model });
        let mut conversation = json!({});
        if self.has_usage {
            turn_fields["turnTokenUsage"] = json!({
                "usageScope": "main_agent",
                "usageStatus": "complete",
                "hasSubagents": false,
                "inputTokens": self.base_input + self.turn_input,
                "cachedInputTokens": self.base_cached + self.turn_cached,
                "outputTokens": self.base_output + self.turn_output,
                "reasoningOutputTokens": self.base_thinking + self.turn_thinking,
                "models": [self.model],
            });
        }
        if self.last_usage.is_object() {
            turn_fields["tokenUsage"] = self.last_usage.clone();
            conversation["contextUsage"] = json!({
                "usedTokens": self.last_usage["usedTokens"],
                "maxTokens": self.last_usage["maxTokens"],
            });
        }
        (events, turn_fields, conversation)
    }
}

/// A change of a file, as the protocol gives it: the text before and after.
struct Change {
    path: String,
    is_new: bool,
    diff: String,
}

impl Change {
    fn read(update: &Value) -> Option<Self> {
        let content = update["content"].as_array()?;
        let all: Vec<&Value> = content.iter().filter(|it| it["type"] == "diff").collect();
        let first = all.first()?;
        let is_new = first["oldText"].as_str().is_none_or(str::is_empty);
        let diff = all
            .iter()
            .map(|it| changed_lines(text(it, "oldText"), text(it, "newText")));
        Some(Change {
            path: text(first, "path").to_owned(),
            is_new,
            diff: clip_tail(&diff.collect::<Vec<_>>().join("\n"), 10 * MAX_TOOL_OUTPUT),
        })
    }
}

/// What differs between two texts, as one part of a diff with up to three lines around it.
fn changed_lines(before: &str, after: &str) -> String {
    let (old, new): (Vec<&str>, Vec<&str>) = (before.lines().collect(), after.lines().collect());
    let same = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let rest = old.len().min(new.len()) - same;
    let tail = old.iter().rev().zip(new.iter().rev());
    let tail = tail.take(rest).take_while(|(a, b)| a == b).count();
    let from = same.saturating_sub(3);
    let (old_to, new_to) = (old.len() - tail, new.len() - tail);
    let after_it = tail.min(3);
    let count = |to: usize| to - from + after_it;
    let begin = |count: usize| if count == 0 { 0 } else { from + 1 };
    let (was, is) = (count(old_to), count(new_to));
    let mut out = vec![format!("@@ -{},{was} +{},{is} @@", begin(was), begin(is))];
    out.extend(old[from..same].iter().map(|line| format!(" {line}")));
    out.extend(old[same..old_to].iter().map(|line| format!("-{line}")));
    out.extend(new[same..new_to].iter().map(|line| format!("+{line}")));
    out.extend(
        old[old_to..old_to + after_it]
            .iter()
            .map(|line| format!(" {line}")),
    );
    out.join("\n")
}

impl ToolState {
    fn shown(&self, output: Option<&str>) -> (&'static str, Value, Value) {
        if let Some(change) = &self.change {
            let operation = if change.is_new { "create" } else { "edit" };
            let fields = json!({
                "fileName": change.path, "operation": operation, "diffStr": change.diff,
            });
            return ("file_change", Value::Null, fields);
        }
        tool_fields(
            &self.name,
            &self.kind_hint,
            &self.title_hint,
            &self.params,
            output,
        )
    }
}

fn parse_permission_options(params: &Value) -> Vec<PermissionOption> {
    params["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|opt| {
            let id = text(opt, "optionId").trim();
            if id.is_empty() {
                return None;
            }
            let kind = text(opt, "kind").trim().to_owned();
            let name = text(opt, "name").trim();
            let name = if name.is_empty() { id } else { name }.to_owned();
            Some(PermissionOption {
                id: id.to_owned(),
                kind,
                name,
            })
        })
        .collect()
}

fn permission_request_kind(tool_call: &Value) -> &'static str {
    match text(tool_call, "kind") {
        "read" | "search" => "file-read",
        "edit" => "file-change",
        _ => "command",
    }
}

fn should_auto_approve(runtime_mode: &str, tool_call: &Value) -> bool {
    if runtime_mode == "full-access" {
        return true;
    }
    if runtime_mode == "auto-accept-edits" {
        return matches!(text(tool_call, "kind"), "edit" | "read" | "search");
    }
    false
}

fn parse_elicitation_choices(entries: &Value) -> Vec<ElicitationChoice> {
    entries
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            if let Some(s) = entry.as_str() {
                let label = s.trim();
                if label.is_empty() {
                    return None;
                }
                return Some(ElicitationChoice {
                    const_val: s.to_owned(),
                    label: label.to_owned(),
                });
            }
            let const_val = entry["const"].as_str()?;
            let label = entry["title"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(const_val);
            Some(ElicitationChoice {
                const_val: const_val.to_owned(),
                label: label.to_owned(),
            })
        })
        .collect()
}

fn parse_elicitation_form(params: &Value) -> Option<(Vec<Value>, Vec<ElicitationField>)> {
    if text(params, "mode") != "form" {
        return None;
    }
    let props = params["requestedSchema"]["properties"].as_object()?;
    let is_other = |key: &str| {
        props
            .get(key)
            .is_some_and(|v| v["type"] == "string" && v["title"] == "Other")
    };
    let mut keys: Vec<&String> = props
        .keys()
        .filter(|key| {
            !key.strip_suffix("_other")
                .is_some_and(|base| props.contains_key(base) && is_other(key))
        })
        .collect();
    // `agy` sends `q1`, `q10`, `q2` in lexical order; sort numerically when all keys are `qN`.
    let q_index = |key: &str| key.strip_prefix('q').and_then(|n| n.parse::<usize>().ok());
    if keys.iter().all(|k| q_index(k).is_some()) {
        keys.sort_by_key(|k| q_index(k).unwrap_or(usize::MAX));
    }
    let mut questions = Vec::new();
    let mut fields = Vec::new();
    for (idx, key) in keys.into_iter().enumerate() {
        let Some(prop) = props.get(key) else {
            continue;
        };
        let other_key = format!("{key}_other");
        let has_other = is_other(&other_key);
        let field_type = text(prop, "type");
        let (multi_select, choices) = match field_type {
            "string" => {
                let choices = if prop["oneOf"].is_array() {
                    parse_elicitation_choices(&prop["oneOf"])
                } else {
                    parse_elicitation_choices(&prop["enum"])
                };
                (false, choices)
            }
            "array" => {
                let items = &prop["items"];
                let choices = if items["anyOf"].is_array() {
                    parse_elicitation_choices(&items["anyOf"])
                } else {
                    parse_elicitation_choices(&items["enum"])
                };
                (true, choices)
            }
            _ => continue,
        };
        let title = text(prop, "title").trim();
        let desc = text(prop, "description").trim();
        let question_text = if !desc.is_empty() {
            desc
        } else if !title.is_empty() {
            title
        } else {
            key.as_str()
        };
        let options: Vec<Value> = choices
            .iter()
            .map(|c| {
                json!({
                    "value": c.const_val,
                    "label": c.label,
                    "description": c.label,
                })
            })
            .collect();
        let allow_custom = choices.is_empty() || has_other;
        questions.push(json!({
            "id": key,
            "header": format!("Question {}", idx + 1),
            "question": question_text,
            "multiSelect": multi_select,
            "allowCustomAnswer": allow_custom,
            "options": options,
        }));
        fields.push(ElicitationField {
            id: key.clone(),
            multi_select,
            has_other,
            choices,
        });
    }
    if questions.is_empty() {
        return None;
    }
    Some((questions, fields))
}

async fn handle_elicitation(
    app: &App,
    session: &Session,
    active: &Active,
    rpc_id: Value,
    params: &Value,
) -> Result<(), Failure> {
    let Some((questions, fields)) = parse_elicitation_form(params) else {
        let _ = session.program.send(&json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "result": { "action": "cancel" },
        }));
        return Ok(());
    };
    let native = format!("{}:elicit:{}", active.turn.native, time::uuid());
    let asked = Asked::new(
        &active.turn,
        &native,
        "user_input",
        json!({ "questions": questions }),
    );
    let waiting = Waiting {
        rpc_id,
        kind: WaitingKind::Elicitation { fields },
    };
    let events = active.turn.request(&asked, &json!({}));
    session
        .waiting
        .lock()
        .unwrap_or_else(|held| held.into_inner())
        .insert(asked.id.clone(), waiting);
    store(app, &active.turn.thread, events).await
}

async fn handle_permission(
    app: &App,
    session: &Session,
    active: &Active,
    rpc_id: Value,
    params: &Value,
    runtime_mode: &str,
) -> Result<(), Failure> {
    let options = parse_permission_options(params);
    let tool_call = &params["toolCall"];
    let tool_id = text(tool_call, "toolCallId");
    let is_question = tool_id.starts_with("interaction_");
    if !is_question && should_auto_approve(runtime_mode, tool_call) {
        let picked = options
            .iter()
            .find(|opt| opt.kind == "allow_always")
            .or_else(|| options.iter().find(|opt| opt.kind == "allow_once"))
            .or_else(|| options.first());
        let outcome = match picked {
            Some(opt) => json!({ "outcome": "selected", "optionId": opt.id }),
            None => json!({ "outcome": "cancelled" }),
        };
        let _ = session.program.send(&json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "result": { "outcome": outcome },
        }));
        return Ok(());
    }
    let native = if tool_id.is_empty() {
        format!("{}:perm:{}", active.turn.native, time::uuid())
    } else {
        format!("{}:tool:{tool_id}", active.turn.native)
    };
    let (asked, waiting) = if is_question && !options.is_empty() {
        let question_text = text(tool_call, "title").trim();
        let question_text = if question_text.is_empty() {
            "Choose an option."
        } else {
            question_text
        };
        let choices: Vec<Value> = options
            .iter()
            .map(|opt| {
                json!({
                    "value": opt.id,
                    "label": opt.name,
                    "description": opt.name,
                })
            })
            .collect();
        let asked = Asked::new(
            &active.turn,
            &native,
            "user_input",
            json!({
                "questions": [{
                    "id": tool_id,
                    "header": "Question",
                    "question": question_text,
                    "multiSelect": false,
                    "allowCustomAnswer": false,
                    "options": choices,
                }]
            }),
        );
        let waiting = Waiting {
            rpc_id,
            kind: WaitingKind::Permission {
                question_id: Some(tool_id.to_owned()),
                options,
            },
        };
        (asked, waiting)
    } else {
        let raw_input = &tool_call["rawInput"];
        let prompt = first_text(
            raw_input,
            &[
                "CommandLine",
                "command_line",
                "commandLine",
                "command",
                "TargetFile",
                "Path",
                "path",
            ],
        )
        .or_else(|| {
            let title = text(tool_call, "title").trim();
            (!title.is_empty()).then_some(title)
        })
        .unwrap_or("Approve action");
        let mut ui_options = Vec::new();
        if options.iter().any(|opt| opt.kind == "allow_once") {
            ui_options.push(json!({ "decision": "accept", "label": "Allow once" }));
        }
        if options.iter().any(|opt| opt.kind == "allow_always") {
            ui_options.push(json!({
                "decision": "acceptForSession",
                "label": "Allow for this thread",
            }));
        }
        if options.iter().any(|opt| opt.kind == "reject_once") {
            ui_options.push(json!({ "decision": "decline", "label": "Deny" }));
        }
        ui_options.push(json!({ "decision": "cancel", "label": "Cancel" }));
        let asked = Asked::new(
            &active.turn,
            &native,
            permission_request_kind(tool_call),
            json!({
                "prompt": prompt,
                "options": ui_options,
            }),
        );
        let waiting = Waiting {
            rpc_id,
            kind: WaitingKind::Permission {
                question_id: None,
                options,
            },
        };
        (asked, waiting)
    };
    let events = active.turn.request(&asked, &json!({}));
    session
        .waiting
        .lock()
        .unwrap_or_else(|held| held.into_inner())
        .insert(asked.id.clone(), waiting);
    store(app, &active.turn.thread, events).await
}

fn is_forwarded_child_update(session_id: &str, params: &Value) -> bool {
    let sid = text(params, "sessionId");
    if !sid.is_empty() && sid != session_id {
        return true;
    }
    params["update"]["_meta"]["antigravity"]["subagentSessionId"].is_string()
}

fn earliest_instant(
    a: Option<std::time::Instant>,
    b: Option<std::time::Instant>,
) -> Option<std::time::Instant> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

async fn release_steers(
    app: &App,
    session: &Session,
    active: &mut Active,
    idle: bool,
) -> Result<(), Failure> {
    let ready = session
        .state
        .lock()
        .unwrap_or_else(|held| held.into_inner())
        .take_ready_steers(idle);
    if ready.is_empty() {
        return Ok(());
    }
    let mut events = active.begin_new_segment();
    events.extend(runs::steered(app, &active.turn, ready.into_iter()).await?);
    if !events.is_empty() {
        store(app, &active.turn.thread, events).await?;
    }
    Ok(())
}

async fn listen(
    app: &App,
    session: &Session,
    active: &mut Active,
    rx: &mut mpsc::UnboundedReceiver<Value>,
    runtime_mode: &str,
) -> Result<bool, Failure> {
    let mut post_settle_deadline: Option<std::time::Instant> = None;
    let mut post_settle_idle_at: Option<std::time::Instant> = None;
    loop {
        let flush_due = active.due();
        let hold_due = earliest_instant(post_settle_deadline, post_settle_idle_at);
        let next = tokio::select! {
            item = rx.recv() => item,
            () = streaming::until(flush_due) => {
                let events = active.flush();
                if !events.is_empty() {
                    store(app, &active.turn.thread, events).await?;
                }
                continue;
            }
            () = streaming::until(hold_due) => {
                let mut state = session
                    .state
                    .lock()
                    .unwrap_or_else(|held| held.into_inner());
                if state.in_flight.is_empty() {
                    state.ended = true;
                    return Ok(true);
                }
                post_settle_deadline = None;
                post_settle_idle_at = None;
                continue;
            }
        };
        let Some(value) = next else {
            if session.stopped.load(Ordering::Acquire) || post_settle_deadline.is_some() {
                return Ok(false);
            }
            return Err(format!("{} closed the conversation unexpectedly.", session.who).into());
        };
        let method = text(&value, "method");
        if method.is_empty() {
            let Some(resp_id) = value["id"].as_u64() else {
                continue;
            };
            let has_error = !value["error"].is_null();
            let result = &value["result"];
            let cancelled = text(result, "stopReason") == "cancelled";
            let ok = !has_error && !cancelled;
            let hold_open = ok && active.has_outliving_tools();
            let outcome = session
                .state
                .lock()
                .unwrap_or_else(|held| held.into_inner())
                .finish_prompt(resp_id, ok, hold_open);
            let Some(outcome) = outcome else {
                continue;
            };
            let mut events = Vec::new();
            if result["usage"].is_object() {
                events.extend(active.record_usage(None, None, &result["usage"]));
            }
            if !outcome.all_done || hold_open {
                active.commit_prompt_usage();
                if !outcome.all_done {
                    events.extend(active.begin_new_segment());
                }
            }
            if !outcome.steered.is_empty() {
                let ids = outcome.steered.into_iter();
                events.extend(runs::steered(app, &active.turn, ids).await?);
            }
            if !events.is_empty() {
                store(app, &active.turn.thread, events).await?;
            }
            if !outcome.all_done {
                post_settle_deadline = None;
                post_settle_idle_at = None;
                continue;
            }
            if hold_open {
                post_settle_deadline = Some(std::time::Instant::now() + POST_SETTLE_HOLD);
                post_settle_idle_at = None;
                continue;
            }
            if has_error {
                return Err(rpc_error_message(session.who, &value["error"]).into());
            }
            if cancelled {
                session.stopped.store(true, Ordering::Release);
                return Ok(false);
            }
            return Ok(true);
        }
        if !value["id"].is_null() {
            let rpc_id = value["id"].clone();
            post_settle_idle_at = None;
            match method {
                "session/request_permission" => {
                    release_steers(app, session, active, !active.reply_open).await?;
                    handle_permission(app, session, active, rpc_id, &value["params"], runtime_mode)
                        .await?;
                }
                "elicitation/create" => {
                    release_steers(app, session, active, !active.reply_open).await?;
                    handle_elicitation(app, session, active, rpc_id, &value["params"]).await?;
                }
                _ => {
                    let _ = session.program.send(&json!({
                        "jsonrpc": "2.0",
                        "id": rpc_id,
                        "error": { "code": -32601, "message": "Method not found" },
                    }));
                }
            }
            continue;
        }
        if method == "session/update" {
            let is_child = is_forwarded_child_update(&session.session_id, &value["params"]);
            let update = &value["params"]["update"];
            let kind = text(update, "sessionUpdate");
            let is_known_tool = matches!(kind, "tool_call" | "tool_call_update")
                && active.tools.contains_key(text(update, "toolCallId"));
            let starts_new_step = !is_child
                && (matches!(kind, "agent_message_chunk" | "agent_thought_chunk")
                    || (matches!(kind, "tool_call" | "tool_call_update") && !is_known_tool));
            if starts_new_step {
                post_settle_idle_at = None;
                release_steers(app, session, active, !active.reply_open).await?;
            }
            let mut events = active.handle_update(update);
            if !is_child && kind == "usage_update" {
                let (had_steers, finish_hold) = {
                    let mut state = session
                        .state
                        .lock()
                        .unwrap_or_else(|held| held.into_inner());
                    if state.has_pending_steers() {
                        state.mark_steers_ready();
                        (true, false)
                    } else if post_settle_deadline.is_some()
                        && state.in_flight.is_empty()
                        && !active.has_outliving_tools()
                    {
                        state.ended = true;
                        (false, true)
                    } else {
                        (false, false)
                    }
                };
                if had_steers {
                    events.extend(active.begin_new_segment());
                } else if finish_hold {
                    if !events.is_empty() {
                        store(app, &active.turn.thread, events).await?;
                    }
                    return Ok(true);
                }
            } else if !is_child
                && is_known_tool
                && matches!(text(update, "status"), "completed" | "failed")
                && !active.reply_open
            {
                let mut state = session
                    .state
                    .lock()
                    .unwrap_or_else(|held| held.into_inner());
                if state.has_pending_steers() {
                    state.mark_steers_ready();
                } else if post_settle_deadline.is_some()
                    && state.in_flight.is_empty()
                    && !active.has_outliving_tools()
                {
                    post_settle_idle_at = Some(std::time::Instant::now() + POST_SETTLE_GRACE);
                }
            }
            if !events.is_empty() {
                store(app, &active.turn.thread, events).await?;
            }
        }
    }
}

fn known_window(window: i64) -> Option<i64> {
    (window > 0).then_some(window)
}

fn chunk_text(content: &Value) -> &str {
    if content["type"] == "text" {
        text(content, "text")
    } else {
        content.as_str().unwrap_or_default()
    }
}

struct CountedUsage {
    input_total: i64,
    cached: i64,
    output: i64,
    thinking: i64,
    token_usage: Value,
}

fn counted_usage(usage: &Value, window: i64, used: Option<i64>) -> Option<CountedUsage> {
    if !usage.is_object() {
        return None;
    }
    let count = |camel: &str, snake: &str| {
        usage[camel]
            .as_i64()
            .or_else(|| usage[snake].as_i64())
            .unwrap_or(0)
            .max(0)
    };
    let uncached = count("inputTokens", "input_tokens");
    let cached_read = count("cachedReadTokens", "cache_read_tokens");
    let cached_write = count("cachedWriteTokens", "cache_write_tokens");
    let input_total = uncached + cached_read + cached_write;
    let output = count("outputTokens", "output_tokens");
    let thinking = count("thoughtTokens", "thinking_tokens");
    if input_total + output == 0 {
        return None;
    }
    let used_tokens = used.filter(|n| *n > 0).unwrap_or(input_total + output);
    let token_usage = json!({
        "usedTokens": used_tokens,
        "maxTokens": known_window(window),
        "inputTokens": input_total,
        "cachedInputTokens": cached_read,
        "outputTokens": output,
        "reasoningOutputTokens": thinking,
        "updatedAt": time::now(),
    });
    Some(CountedUsage {
        input_total,
        cached: cached_read,
        output,
        thinking,
        token_usage,
    })
}

/// A reply that only says that the quota is reached, such as "⚠️ Individual quota reached. … Resets in 2h8m55s.",
/// as the failure of a limit, with its reset time when it gives one.
fn quota_notice(said: &str, now_ms: i64) -> Option<Value> {
    let words = said
        .trim()
        .trim_start_matches(|letter: char| !letter.is_alphanumeric())
        .trim();
    let lower = words.to_ascii_lowercase();
    let quota = lower.contains("quota reached")
        || lower.contains("quota exceeded")
        || lower.contains("quota exhausted");
    if !quota || words.len() > 400 || words.contains("```") {
        return None;
    }
    let mut limit = failure("usage_limit", Some("rate_limit"), words);
    if let Some(after) = lower.split("resets in").nth(1) {
        let (mut seconds, mut number) = (0i64, None::<i64>);
        for letter in after.trim_start().chars() {
            match letter {
                '0'..='9' => {
                    number = Some(number.unwrap_or(0) * 10 + i64::from(letter as u8 - b'0'))
                }
                'h' | 'm' | 's' if number.is_some() => {
                    let unit = match letter {
                        'h' => 3600,
                        'm' => 60,
                        _ => 1,
                    };
                    seconds += number.take().unwrap_or(0) * unit;
                }
                ' ' => {}
                _ => break,
            }
        }
        if seconds > 0 {
            limit["resetAt"] = json!(time::iso(now_ms + seconds * 1000));
        }
    }
    Some(limit)
}

fn classify_error(message: &str) -> Value {
    let lower = message.to_ascii_lowercase();
    if lower.contains("rate limit")
        || lower.contains("quota")
        || lower.contains("resource_exhausted")
        || lower.contains("usage limit")
        || lower.contains("429")
    {
        failure("usage_limit", Some("rate_limit"), message)
    } else {
        failure("provider_error", None, message)
    }
}

fn first_text<'a>(input: &'a Value, names: &[&str]) -> Option<&'a str> {
    names
        .iter()
        .find_map(|name| input[name].as_str())
        .filter(|text| !text.is_empty())
}

fn clip_tail(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    format!("[Earlier output truncated]\n{}", &text[start..])
}

fn acp_tool_output(update: &Value) -> String {
    let raw = &update["rawOutput"];
    let text_out = if let Some(obj) = raw.as_object() {
        let from_obj = obj
            .get("error")
            .and_then(|err| err.as_str().or_else(|| err["message"].as_str()))
            .or_else(|| obj.get("output").and_then(Value::as_str))
            .or_else(|| obj.get("combinedOutput").and_then(Value::as_str))
            .or_else(|| obj.get("combined_output").and_then(Value::as_str))
            .or_else(|| obj.get("diff").and_then(Value::as_str))
            .filter(|s| !s.is_empty());
        from_obj.map(str::to_owned)
    } else {
        raw.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
    };
    if let Some(found) = text_out {
        return clip_tail(&found, MAX_TOOL_OUTPUT);
    }
    let parts: Vec<&str> = update["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            entry["content"]["text"]
                .as_str()
                .or_else(|| entry["text"].as_str())
                .filter(|s| !s.is_empty())
        })
        .collect();
    if parts.is_empty() {
        String::new()
    } else {
        clip_tail(&parts.join("\n"), MAX_TOOL_OUTPUT)
    }
}

fn tool_fields(
    name: &str,
    kind_hint: &str,
    title_hint: &str,
    params: &Value,
    output: Option<&str>,
) -> (&'static str, Value, Value) {
    match name {
        "run_command" => {
            let command = first_text(
                params,
                &[
                    "CommandLine",
                    "command_line",
                    "commandLine",
                    "command",
                    "cmd",
                ],
            )
            .or_else(|| (!title_hint.is_empty()).then_some(title_hint))
            .unwrap_or_default();
            let mut fields = json!({ "input": command });
            if let Some(about) = first_text(params, &["toolSummary", "description"]) {
                fields["description"] = json!(about);
            }
            if let Some(out) = output.filter(|s| !s.is_empty()) {
                fields["output"] = json!(out);
            }
            ("command_execution", Value::Null, fields)
        }
        "write_to_file"
        | "write_file"
        | "replace_file_content"
        | "multi_replace_file_content"
        | "edit_file"
        | "sed_file"
        | "notebook_edit" => {
            let path = first_text(
                params,
                &["Path", "TargetFile", "NotebookPath", "file_path", "path"],
            )
            .or_else(|| (!title_hint.is_empty()).then_some(title_hint))
            .unwrap_or("file");
            let operation = if matches!(name, "write_to_file" | "write_file") {
                "create"
            } else {
                "edit"
            };
            let mut fields = json!({ "fileName": path, "operation": operation });
            if let Some(out) = output.filter(|s| !s.is_empty()) {
                fields["diffStr"] = json!(out);
            }
            ("file_change", Value::Null, fields)
        }
        "search_web" | "read_url_content" | "read_browser_page" => {
            let asked = first_text(params, &["query", "Url", "url"]);
            let mut fields = json!({});
            if let Some(asked) = asked {
                fields["patterns"] = json!([asked]);
            }
            if let Some(out) = output.filter(|s| !s.trim().is_empty()) {
                let short: String = out.chars().take(2000).collect();
                let mut page = json!({ "snippet": short });
                if let Some(url) = first_text(params, &["Url", "url"]) {
                    page["url"] = json!(url);
                }
                fields["results"] = json!([page]);
            }
            let title = asked
                .map(|q| json!(format!("Searched {q}")))
                .unwrap_or_else(|| {
                    if title_hint.is_empty() {
                        Value::Null
                    } else {
                        json!(title_hint)
                    }
                });
            ("web_search", title, fields)
        }
        "read_file" | "view_file" => {
            let path = first_text(params, &["Path", "AbsolutePath", "file_path", "path"]);
            let mut fields = json!({ "toolName": "Read", "input": params });
            if let Some(out) = output.filter(|s| !s.is_empty()) {
                fields["output"] = json!(out);
            }
            let title = path
                .map(|p| json!(format!("Read {p}")))
                .unwrap_or(Value::Null);
            ("dynamic_tool", title, fields)
        }
        "grep_search" | "find_by_name" | "list_dir" => {
            let mapped = if name == "grep_search" {
                "Grep"
            } else {
                "Glob"
            };
            let target = first_text(
                params,
                &[
                    "Query",
                    "Pattern",
                    "DirectoryPath",
                    "SearchPath",
                    "SearchDirectory",
                ],
            );
            let mut fields = json!({ "toolName": mapped, "input": params });
            if let Some(out) = output.filter(|s| !s.is_empty()) {
                fields["output"] = json!(out);
            }
            let title = target
                .map(|t| json!(format!("{mapped} {t}")))
                .unwrap_or(Value::Null);
            ("dynamic_tool", title, fields)
        }
        "invoke_subagent" => {
            let label = first_text(params, &["Role", "TypeName"]).unwrap_or("Subagent");
            let mut fields = json!({ "input": params });
            if let Some(out) = output.filter(|s| !s.is_empty()) {
                fields["output"] = json!(out);
            }
            ("subagent", json!(label), fields)
        }
        other => match kind_hint {
            "execute" => {
                let command = first_text(
                    params,
                    &[
                        "CommandLine",
                        "command_line",
                        "commandLine",
                        "command",
                        "cmd",
                    ],
                )
                .or_else(|| (!title_hint.is_empty()).then_some(title_hint))
                .unwrap_or_default();
                let mut fields = json!({ "input": command });
                if let Some(out) = output.filter(|s| !s.is_empty()) {
                    fields["output"] = json!(out);
                }
                ("command_execution", Value::Null, fields)
            }
            "edit" => {
                let path = first_text(params, &["Path", "TargetFile", "file_path", "path"])
                    .or_else(|| (!title_hint.is_empty()).then_some(title_hint))
                    .unwrap_or("file");
                let mut fields = json!({ "fileName": path, "operation": "edit" });
                if let Some(out) = output.filter(|s| !s.is_empty()) {
                    fields["diffStr"] = json!(out);
                }
                ("file_change", Value::Null, fields)
            }
            _ => {
                let label = match (other, kind_hint) {
                    ("", "read") => "Read",
                    ("", "search") => "Grep",
                    ("", "fetch") => "Fetch",
                    ("", _) => "tool",
                    (named, _) => named,
                };
                let mut fields = json!({ "toolName": label, "input": params });
                if let Some(out) = output.filter(|s| !s.is_empty()) {
                    fields["output"] = json!(out);
                }
                let title = if title_hint.is_empty() {
                    Value::Null
                } else {
                    json!(title_hint)
                };
                ("dynamic_tool", title, fields)
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_that_only_says_the_quota_is_reached_is_a_limit() {
        let said = "⚠️ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 2h8m55s.";
        let limit = quota_notice(said, 1_000).unwrap();
        assert_eq!(limit["class"], "usage_limit");
        assert_eq!(
            limit["resetAt"],
            json!(time::iso(1_000 + (2 * 3600 + 8 * 60 + 55) * 1000))
        );
        assert!(
            limit["message"]
                .as_str()
                .unwrap()
                .starts_with("Individual quota reached.")
        );
        assert!(quota_notice("I checked the quota code and fixed it.", 0).is_none());
        assert!(quota_notice("Quota reached.", 0).unwrap()["resetAt"].is_null());
    }

    fn sample_turn() -> Turn {
        Turn {
            thread: "thread-1".to_owned(),
            run: "run-1".to_owned(),
            run_ordinal: 1,
            attempt: "attempt-1".to_owned(),
            node: "node-1".to_owned(),
            driver: GOOGLE,
            instance: GOOGLE.to_owned(),
            provider_thread: "pt-1".to_owned(),
            session: "sess-1".to_owned(),
            cwd: "/tmp".to_owned(),
            started_at: "2026-12-28T00:00:00.000Z".to_owned(),
            ordinal: 1,
            native: "turn:1".to_owned(),
        }
    }

    #[test]
    fn counts_acp_turn_usage_and_context_window() {
        let usage = json!({
            "inputTokens": 14414,
            "outputTokens": 275,
            "cachedReadTokens": 9460,
            "cachedWriteTokens": 0,
            "thoughtTokens": 177,
            "totalTokens": 24149
        });
        let counted = counted_usage(&usage, 1_048_576, Some(12_181)).unwrap();
        assert_eq!(counted.input_total, 23_874);
        assert_eq!(counted.cached, 9_460);
        assert_eq!(counted.output, 275);
        assert_eq!(counted.thinking, 177);
        assert_eq!(counted.token_usage["usedTokens"], 12_181);
        assert_eq!(counted.token_usage["maxTokens"], 1_048_576);
    }

    #[test]
    fn final_turn_usage_keeps_context_window_from_usage_update() {
        let mut active = Active::new(sample_turn(), Mode::Paragraphs, "gemini-4-neon".to_owned());
        active.record_usage(
            Some(42_000),
            Some(1_048_576),
            &json!({
                "inputTokens": 30_000,
                "cachedReadTokens": 10_000,
                "outputTokens": 2_000,
                "thoughtTokens": 500
            }),
        );
        // Prompt result carries cumulative turn totals across multiple tool calls without `used`.
        active.record_usage(
            None,
            None,
            &json!({
                "inputTokens": 180_000,
                "cachedReadTokens": 420_000,
                "outputTokens": 12_000,
                "thoughtTokens": 4_000
            }),
        );
        let (_, turn_fields, conversation) = active.finish("completed");
        assert_eq!(turn_fields["tokenUsage"]["usedTokens"], 42_000);
        assert_eq!(turn_fields["tokenUsage"]["maxTokens"], 1_048_576);
        assert_eq!(conversation["contextUsage"]["usedTokens"], 42_000);
        assert_eq!(turn_fields["turnTokenUsage"]["inputTokens"], 600_000);
        assert_eq!(turn_fields["turnTokenUsage"]["cachedInputTokens"], 420_000);
        assert_eq!(turn_fields["turnTokenUsage"]["outputTokens"], 12_000);
    }

    #[test]
    fn streams_concurrent_background_tools_without_blocking() {
        let mut active = Active::new(sample_turn(), Mode::Paragraphs, "gemini-4-neon".to_owned());
        // Tool A starts and remains in_progress in the background.
        let ev1 = active.handle_update(&json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_bg",
            "name": "run_command",
            "kind": "execute",
            "status": "in_progress",
            "title": "sleep 20",
            "rawInput": { "CommandLine": "sleep 20" }
        }));
        assert!(!ev1.is_empty());
        assert!(active.tools.contains_key("call_bg"));

        // Tool B starts and finishes while Tool A is still running.
        let ev2 = active.handle_update(&json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_fast",
            "name": "run_command",
            "kind": "execute",
            "status": "in_progress",
            "title": "echo hi",
            "rawInput": { "CommandLine": "echo hi" }
        }));
        assert!(!ev2.is_empty());
        let ev3 = active.handle_update(&json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call_fast",
            "status": "completed",
            "rawOutput": { "output": "hi\n" }
        }));
        assert!(ev3.iter().any(|ev| {
            ev.kind == "turn-item.updated"
                && ev.payload["status"] == "completed"
                && ev.payload["output"] == "hi\n"
        }));
        assert!(!active.tools.contains_key("call_fast"));
        assert!(active.tools.contains_key("call_bg"));

        // Assistant text also streams while Tool A is still open.
        let ev4 = active.handle_update(&json!({
            "sessionUpdate": "agent_message_chunk",
            "messageId": "step-4",
            "content": { "type": "text", "text": "Done!\n\n" }
        }));
        assert!(ev4.iter().any(|ev| ev.kind == "message.updated"));
    }

    #[test]
    fn maps_permission_and_question_responses() {
        let waiting = Waiting {
            rpc_id: json!(9),
            kind: WaitingKind::Permission {
                question_id: None,
                options: vec![
                    PermissionOption {
                        id: "allow-1".to_owned(),
                        kind: "allow_once".to_owned(),
                        name: "Allow once".to_owned(),
                    },
                    PermissionOption {
                        id: "always-1".to_owned(),
                        kind: "allow_always".to_owned(),
                        name: "Allow always".to_owned(),
                    },
                    PermissionOption {
                        id: "deny-1".to_owned(),
                        kind: "reject_once".to_owned(),
                        name: "Deny".to_owned(),
                    },
                ],
            },
        };
        assert_eq!(
            waiting.respond(&json!({ "decision": "accept" }))["result"]["outcome"]["optionId"],
            "allow-1"
        );
        assert_eq!(
            waiting.respond(&json!({ "decision": "acceptForSession" }))["result"]["outcome"]["optionId"],
            "always-1"
        );
        assert_eq!(
            waiting.respond(&json!({ "decision": "decline" }))["result"]["outcome"]["optionId"],
            "deny-1"
        );
        assert_eq!(
            waiting.respond(&json!({ "decision": "cancel" }))["result"]["outcome"]["outcome"],
            "cancelled"
        );
    }

    #[test]
    fn maps_agy_tools_to_timeline_items() {
        let (kind, _, fields) = tool_fields(
            "run_command",
            "execute",
            "echo hi",
            &json!({ "CommandLine": "echo hi", "toolSummary": "Print hi" }),
            Some("hi\n"),
        );
        assert_eq!(kind, "command_execution");
        assert_eq!(fields["input"], "echo hi");
        assert_eq!(fields["description"], "Print hi");
        assert_eq!(fields["output"], "hi\n");

        let (kind, _, fields) = tool_fields(
            "replace_file_content",
            "edit",
            "src/main.rs",
            &json!({ "TargetFile": "src/main.rs" }),
            None,
        );
        assert_eq!(kind, "file_change");
        assert_eq!(fields["fileName"], "src/main.rs");
        assert_eq!(fields["operation"], "edit");

        let (kind, title, fields) = tool_fields(
            "read_file",
            "read",
            "a.rs",
            &json!({ "Path": "a.rs" }),
            Some("ok"),
        );
        assert_eq!(kind, "dynamic_tool");
        assert_eq!(fields["toolName"], "Read");
        assert_eq!(title, "Read a.rs");
    }

    #[test]
    fn detects_agy_acp_prompt_steering_support_from_version() {
        assert!(!supports_prompt_steering(&json!({
            "agentInfo": { "version": "agy_acp_server_1.1.1" }
        })));
        assert!(!supports_prompt_steering(&json!({
            "agentInfo": { "version": "agy_acp_server_1.4.9" }
        })));
        assert!(supports_prompt_steering(&json!({
            "agentInfo": { "version": "agy_acp_server_1.5.0" }
        })));
        assert!(supports_prompt_steering(&json!({
            "agentInfo": { "version": "1.6.5" }
        })));
        assert!(supports_prompt_steering(&json!({
            "agentInfo": { "version": "agy_v2_1.5.26-rc1" }
        })));
        assert!(!supports_prompt_steering(&json!({})));
        assert_eq!(
            super::super::providers::capabilities(GOOGLE)["turns"]["supportsActiveSteering"],
            true
        );
    }

    #[test]
    fn tracks_overlapping_steer_prompts_until_all_complete() {
        let mut state = SessionState::new(6, 5);
        state.in_flight.push(6);
        state.steers.push(PendingSteer {
            prompt_id: 6,
            message_id: "msg-steer-1".to_owned(),
            ready: false,
        });
        assert!(state.take_ready_steers(false).is_empty());
        state.mark_steers_ready();
        assert_eq!(state.take_ready_steers(false), vec!["msg-steer-1"]);

        // First prompt settles while steer prompt 6 is still running.
        let first = state.finish_prompt(5, true, false).unwrap();
        assert!(!first.all_done);
        assert!(!state.ended);

        // Second steer arrives and finishes without an earlier boundary release.
        state.in_flight.push(7);
        state.steers.push(PendingSteer {
            prompt_id: 7,
            message_id: "msg-steer-2".to_owned(),
            ready: false,
        });
        let second = state.finish_prompt(6, true, false).unwrap();
        assert!(!second.all_done);
        assert!(state.steers[0].ready);

        // Cancelled prompt does not mark its unread steer as delivered.
        let cancelled = state.finish_prompt(7, false, false).unwrap();
        assert!(cancelled.all_done);
        assert!(cancelled.steered.is_empty());
        assert!(state.ended);
    }

    #[test]
    fn accumulates_usage_across_steered_prompts() {
        let mut active = Active::new(sample_turn(), Mode::Paragraphs, "gemini-4-neon".to_owned());
        active.record_usage(
            Some(10_000),
            Some(1_000_000),
            &json!({
                "inputTokens": 8_000,
                "cachedReadTokens": 2_000,
                "outputTokens": 500,
                "thoughtTokens": 100
            }),
        );
        active.commit_prompt_usage();
        active.record_usage(
            Some(14_000),
            Some(1_000_000),
            &json!({
                "inputTokens": 4_000,
                "cachedReadTokens": 9_000,
                "outputTokens": 700,
                "thoughtTokens": 200
            }),
        );
        let (_, turn_fields, conversation) = active.finish("completed");
        assert_eq!(turn_fields["turnTokenUsage"]["inputTokens"], 23_000);
        assert_eq!(turn_fields["turnTokenUsage"]["cachedInputTokens"], 11_000);
        assert_eq!(turn_fields["turnTokenUsage"]["outputTokens"], 1_200);
        assert_eq!(turn_fields["turnTokenUsage"]["reasoningOutputTokens"], 300);
        assert_eq!(conversation["contextUsage"]["usedTokens"], 14_000);
    }

    #[test]
    fn parses_and_answers_elicitation_ask_question_forms() {
        let params = json!({
            "mode": "form",
            "message": "2 questions",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "q2": {
                        "type": "array",
                        "title": "Pick tags",
                        "items": {
                            "anyOf": [
                                { "const": "1", "title": "Fast" },
                                { "const": "2", "title": "Safe" }
                            ]
                        }
                    },
                    "q2_other": { "type": "string", "title": "Other" },
                    "q1": {
                        "type": "string",
                        "title": "Pick color",
                        "oneOf": [
                            { "const": "1", "title": "Red" },
                            { "const": "2", "title": "Blue" }
                        ]
                    },
                    "q1_other": { "type": "string", "title": "Other" }
                }
            }
        });
        let (questions, fields) = parse_elicitation_form(&params).unwrap();
        assert_eq!(questions.len(), 2);
        assert_eq!(questions[0]["id"], "q1");
        assert_eq!(questions[0]["question"], "Pick color");
        assert_eq!(questions[0]["allowCustomAnswer"], true);
        assert_eq!(questions[1]["id"], "q2");
        assert_eq!(questions[1]["multiSelect"], true);

        let waiting = Waiting {
            rpc_id: json!(12),
            kind: WaitingKind::Elicitation { fields },
        };
        let reply = waiting.respond(&json!({
            "answers": {
                "q1": "Blue",
                "q2": ["Fast", "Custom tag"]
            }
        }));
        assert_eq!(reply["result"]["action"], "accept");
        assert_eq!(reply["result"]["content"]["q1"], "2");
        assert_eq!(reply["result"]["content"]["q2"], json!(["1"]));
        assert_eq!(reply["result"]["content"]["q2_other"], "Custom tag");
        assert_eq!(waiting.cancel()["result"]["action"], "cancel");
    }

    #[test]
    fn auto_approves_edits_only_in_auto_accept_edits_mode() {
        assert!(should_auto_approve(
            "full-access",
            &json!({ "kind": "execute" })
        ));
        assert!(should_auto_approve(
            "auto-accept-edits",
            &json!({ "kind": "edit" })
        ));
        assert!(should_auto_approve(
            "auto-accept-edits",
            &json!({ "kind": "read" })
        ));
        assert!(!should_auto_approve(
            "auto-accept-edits",
            &json!({ "kind": "execute" })
        ));
        assert!(!should_auto_approve(
            "approval-required",
            &json!({ "kind": "edit" })
        ));
    }

    #[test]
    fn holds_open_for_non_daemon_background_tools_and_schedules() {
        let mut active = Active::new(sample_turn(), Mode::Paragraphs, "gemini-4-neon".to_owned());
        assert!(!active.has_outliving_tools());

        // Daemon command does not hold the turn open.
        active.handle_update(&json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_daemon",
            "name": "run_command",
            "kind": "execute",
            "status": "in_progress",
            "rawInput": { "CommandLine": "npm run dev", "IsDaemon": true }
        }));
        assert!(!active.has_outliving_tools());

        // Non-daemon command holds the turn open.
        active.handle_update(&json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_build",
            "name": "run_command",
            "kind": "execute",
            "status": "in_progress",
            "rawInput": { "CommandLine": "cargo test" }
        }));
        assert!(active.has_outliving_tools());

        let mut state = SessionState::new(6, 5);
        let outcome = state.finish_prompt(5, true, true).unwrap();
        assert!(outcome.all_done);
        assert!(!state.ended);

        assert!(is_forwarded_child_update(
            "sess-root",
            &json!({ "sessionId": "sess-child", "update": {} })
        ));
        assert!(is_forwarded_child_update(
            "sess-root",
            &json!({
                "sessionId": "sess-root",
                "update": { "_meta": { "antigravity": { "subagentSessionId": "sub-1" } } }
            })
        ));
        assert!(!is_forwarded_child_update(
            "sess-root",
            &json!({ "sessionId": "sess-root", "update": {} })
        ));
    }

    #[test]
    fn post_steer_reply_starts_a_new_message_segment() {
        let mut active = Active::new(sample_turn(), Mode::Paragraphs, "gemini-4-neon".to_owned());
        let pre = active.handle_update(&json!({
            "sessionUpdate": "agent_message_chunk",
            "content": { "type": "text", "text": "First reply.\n\n" }
        }));
        let pre_id = pre
            .iter()
            .find(|ev| ev.kind == "message.updated")
            .unwrap()
            .payload["id"]
            .clone();
        let closed = active.begin_new_segment();
        assert!(!closed.is_empty());
        assert!(active.said.is_empty());

        let post = active.handle_update(&json!({
            "sessionUpdate": "agent_message_chunk",
            "content": { "type": "text", "text": "After steer.\n\n" }
        }));
        let post_id = post
            .iter()
            .find(|ev| ev.kind == "message.updated")
            .unwrap()
            .payload["id"]
            .clone();
        assert_ne!(pre_id, post_id);
    }

    #[test]
    fn shows_a_change_with_some_lines_around_it() {
        let before = "a\nb\nc\nd\ne\nf\ng\nh\ni";
        let diff = changed_lines(before, &before.replace("e", "E\nE2"));
        assert_eq!(diff, "@@ -2,7 +2,8 @@\n b\n c\n d\n-e\n+E\n+E2\n f\n g\n h");
        assert_eq!(changed_lines("", "x\ny"), "@@ -0,0 +1,2 @@\n+x\n+y");
        let update = json!({ "content": [{ "type": "diff", "path": "/p/a.txt", "newText": "x" }] });
        let change = Change::read(&update).unwrap();
        assert!(change.is_new && change.path == "/p/a.txt");
        assert!(Change::read(&json!({ "content": [{ "type": "content" }] })).is_none());
    }

    #[test]
    fn goes_on_with_a_conversation_as_the_agent_can() {
        let can = |can: Value| way_back(false, &can);
        assert_eq!(
            can(json!({ "sessionCapabilities": { "resume": {} } })),
            Some("session/resume")
        );
        assert_eq!(can(json!({ "loadSession": true })), Some("session/load"));
        assert_eq!(can(json!({})), None);
        assert_eq!(way_back(true, &json!({})), Some("session/resume"));
        let error = json!({ "code": SIGNED_OUT, "message": "Authentication required" });
        assert!(rpc_error_message("Kimi", &error).starts_with("Sign in to Kimi first"));
    }
}
