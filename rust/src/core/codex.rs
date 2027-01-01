//! Codex, as `codex app-server`: one program for each account, which holds the conversations of
//! many threads and speaks JSON-RPC. The original is `CodexAdapter.ts`.

use super::accounts::{self, Account};
use super::background;
use super::events::{Event, Table, get};
use super::limits;
use super::program::{self, Program};
use super::questions;
use super::runs::{self, End, Plan, text};
use super::streaming::{self, Mode, Writing};
use super::turn::{Asked, Item, Turn, failure, merge};
use super::{context_size, ids, prompt, store};
use crate::App;
use crate::db::Failure;
use crate::extra::agent_tools::credentials::Credentials;
use crate::mcp_servers::Servers;
use crate::time;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex as Lock, MutexGuard};
use std::time::Duration;
use std::time::Instant;
use tokio::sync::{Mutex, Notify, mpsc, oneshot, watch};

fn held<T>(lock: &Lock<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|held| held.into_inner())
}

/// The answer to a question that this Codex is too old for.
const UNKNOWN_METHOD: &str = "Codex does not know this method.";

/// The programs that run, by account.
#[derive(Default)]
pub struct Programs {
    open: Mutex<HashMap<String, Arc<Shared>>>,
}

struct Shared {
    program: Program,
    launch: Launch,
    next: AtomicI64,
    answers: Lock<HashMap<i64, oneshot::Sender<Result<Value, String>>>>,
    /// Where the messages of each conversation go.
    conversations: Lock<HashMap<String, mpsc::UnboundedSender<Heard>>>,
    /// Who waits until Codex has put a conversation away.
    closings: Lock<HashMap<String, oneshot::Sender<()>>>,
    gone: AtomicBool,
    /// Since when no thread uses it.
    unused: Lock<Option<Instant>>,
    /// What it said last about the limits of its account.
    limits: Lock<limits::Heard>,
}

#[derive(Clone, PartialEq)]
struct Launch {
    program: PathBuf,
    account: Account,
}

/// The size of the context that the person chose for the thread.
fn chosen_size(shared: &Shared, plan: &Plan) -> Option<i64> {
    context_size::for_codex(&shared.launch.account, &plan.run["modelSelection"])
}

enum Heard {
    Message(Value),
    /// The program ended with this code.
    End(Option<i32>),
}

impl Programs {
    async fn get(&self, app: &App, instance: &str) -> Result<Arc<Shared>, Failure> {
        let mut open = self.open.lock().await;
        let account = accounts::find(app, instance).ok_or(accounts::GONE)?;
        let launch = Launch {
            program: account.program()?,
            account,
        };
        if let Some(shared) = open.get(instance)
            && !shared.gone.load(Ordering::Acquire)
            && (shared.launch == launch || !held(&shared.conversations).is_empty())
        {
            held(&shared.unused).take();
            return Ok(shared.clone());
        }
        let shared = Shared::start(app, launch).await?;
        // Its listener holds the old program, so it would wait for ever if nobody ended it.
        if let Some(old) = open.insert(instance.to_owned(), shared.clone()) {
            old.program.kill().await;
        }
        Ok(shared)
    }

    /// Ends the programs that no thread has used for a while.
    pub async fn close_idle(&self) {
        // `get` waits for this lock, so nobody is handed a program that is about to end.
        let mut open = self.open.lock().await;
        let mut ended = Vec::new();
        open.retain(|_, shared| {
            let mut unused = held(&shared.unused);
            if !held(&shared.conversations).is_empty() {
                *unused = None;
                return true;
            }
            let since = *unused.get_or_insert_with(Instant::now);
            let keep = since.elapsed() < super::idle::UNUSED;
            if !keep {
                ended.push(shared.clone());
            }
            keep
        });
        for shared in ended {
            shared.program.kill().await;
        }
    }

    /// Ends the programs of some accounts, because they know an old sign-in.
    pub async fn forget(&self, accounts: &[String]) {
        let mut open = self.open.lock().await;
        for id in accounts {
            if let Some(shared) = open.remove(id) {
                shared.program.kill().await;
            }
        }
    }

    pub async fn close(&self) {
        for (_, shared) in self.open.lock().await.drain() {
            shared.program.kill().await;
        }
    }
}

impl Shared {
    async fn start(app: &App, launch: Launch) -> Result<Arc<Self>, Failure> {
        let mut command = program::command(&launch.program);
        command
            .current_dir(&*app.identity.data_dir)
            .args(["app-server", "-c", "thread_unload_delay_secs=0"])
            .args(&launch.account.arguments);
        launch.account.prepare(&mut command);
        let (program, mut output) = Program::start(command)?;
        let shared = Arc::new(Shared {
            program,
            launch,
            next: AtomicI64::new(1),
            answers: Lock::default(),
            conversations: Lock::default(),
            closings: Lock::default(),
            gone: AtomicBool::new(false),
            unused: Lock::default(),
            limits: Lock::default(),
        });
        let (listening, app) = (shared.clone(), app.clone());
        tokio::spawn(async move {
            while let Ok(Some(line)) = output.next_line().await {
                if let Ok(message) = serde_json::from_str::<Value>(&line) {
                    if message["method"] == "account/rateLimits/updated" {
                        let changed =
                            held(&listening.limits).take(&message["params"]["rateLimits"]);
                        let account = &listening.launch.account.id;
                        super::providers::limits_changed(&app, account, changed);
                    }
                    listening.route(message);
                }
            }
            listening.gone.store(true, Ordering::Release);
            let code = listening.program.exit_code().await;
            held(&listening.answers).clear();
            for (_, conversation) in held(&listening.conversations).drain() {
                let _ = conversation.send(Heard::End(code));
            }
        });
        let hello = json!({
            "capabilities": { "experimentalApi": true, "optOutNotificationMethods": ["turn/diff/updated"] },
            "clientInfo": { "name": "Slop Factory", "title": "Slop Factory", "version": env!("CARGO_PKG_VERSION") },
        });
        if let Err(error) = shared.ask("initialize", &hello).await {
            let complaint = shared.program.complaint();
            let last = complaint.lines().rev().find(|line| !line.trim().is_empty());
            shared.program.kill().await;
            return Err(match last {
                Some(last) => format!("Codex did not start: {last}").into(),
                None => format!("Codex did not start: {error}").into(),
            });
        }
        shared.program.send(&json!({ "method": "initialized" }));
        Ok(shared)
    }

    fn route(&self, message: Value) {
        if message["method"].is_null() {
            let Some(id) = message["id"].as_i64() else {
                return;
            };
            if let Some(waiting) = held(&self.answers).remove(&id) {
                let _ = waiting.send(if message["error"].is_null() {
                    Ok(message["result"].clone())
                } else if message["error"]["code"] == -32601 {
                    Err(UNKNOWN_METHOD.to_owned())
                } else {
                    Err(message["error"]["message"]
                        .as_str()
                        .unwrap_or("Codex refused the request.")
                        .to_owned())
                });
            }
            return;
        }
        let params = &message["params"];
        let thread = params["threadId"]
            .as_str()
            .or_else(|| params["thread"]["id"].as_str());
        if message["method"] == "thread/closed"
            && let Some(waiting) = thread.and_then(|thread| held(&self.closings).remove(thread))
        {
            let _ = waiting.send(());
        }
        let conversation = thread.and_then(|thread| held(&self.conversations).get(thread).cloned());
        let (is_request, id) = (!message["id"].is_null(), message["id"].clone());
        let sent = conversation
            .is_some_and(|conversation| conversation.send(Heard::Message(message)).is_ok());
        if is_request && !sent {
            self.refuse(&id);
        }
    }

    /// When the limit ends that stopped a turn: what the account says, else what the message says, else
    /// what the account answers when it is asked.
    async fn reset(&self, message: &str) -> Option<String> {
        let now = time::now_ms();
        let known = held(&self.limits).reset(now);
        if known.is_some() {
            return known;
        }
        let zone = limits::zone(self.launch.account.variable("TZ").as_deref());
        if let Some(at) = limits::reset_in_words(message, now, &zone) {
            return Some(at);
        }
        let limit = Duration::from_secs(10);
        let asked = self.ask_within("account/rateLimits/read", &Value::Null, limit);
        let answer = asked.await.ok()?;
        let mut held = held(&self.limits);
        held.take(limits::of_plan(&answer));
        held.reset(now)
    }

    fn refuse(&self, id: &Value) {
        self.program.send(&json!({
            "id": id, "error": { "code": -32601, "message": "This server does not support it." },
        }));
    }

    async fn ask(&self, method: &str, params: &Value) -> Result<Value, Failure> {
        let limit = Duration::from_secs(60);
        self.ask_within(method, params, limit).await
    }

    async fn ask_within(
        &self,
        method: &str,
        params: &Value,
        limit: Duration,
    ) -> Result<Value, Failure> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (send, answer) = oneshot::channel();
        held(&self.answers).insert(id, send);
        let _forget = Forget(&self.answers, id);
        if !self
            .program
            .send(&json!({ "id": id, "method": method, "params": params }))
        {
            return Err("Codex is not running.".into());
        }
        match tokio::time::timeout(limit, answer).await {
            Ok(Ok(Ok(result))) => Ok(result),
            Ok(Ok(Err(message))) => Err(message.into()),
            Ok(Err(_)) => Err("Codex closed before it was ready. Check that it opens in a terminal, then try again.".into()),
            Err(_) => Err(format!("Codex did not answer {method} in time.").into()),
        }
    }
}

/// Takes a question out of the list, also when nobody waits for its answer any more.
struct Forget<'a>(
    &'a Lock<HashMap<i64, oneshot::Sender<Result<Value, String>>>>,
    i64,
);

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        held(self.0).remove(&self.1);
    }
}

pub struct Conversation {
    default_effort: Value,
    shared: Arc<Shared>,
    native: String,
    /// Codex takes this only when it opens the conversation.
    context: Option<i64>,
    /// The tools of the person, which it takes only then too.
    servers: Servers,
    credential: String,
    state: Mutex<State>,
    ends: watch::Sender<u64>,
    /// Told when Codex gives a turn its name, which a message into the turn needs.
    named: Notify,
}

#[derive(Default)]
struct State {
    turn: Option<Active>,
    /// Commands that run, with the name of their process. Some go on after their turn.
    commands: HashMap<String, String>,
    /// The same commands as the conversation lists them once their turn is over.
    jobs: Vec<Value>,
    /// The turn before, which that list belongs to.
    last: Option<Turn>,
    waiting: HashMap<String, Waiting>,
    /// What a person allowed until the agent ends or the access mode changes.
    allowed: HashSet<String>,
    allowed_in: String,
    session: Value,
}

struct Active {
    turn: Turn,
    mode: Mode,
    /// Whether Codex gave the turn its name yet.
    named: bool,
    full_access: bool,
    writing: HashMap<String, (Writing, Value)>,
    started: HashMap<String, String>,
    /// Commands that print while they run.
    printing: HashSet<String>,
    usage: Value,
    before: Option<Value>,
    error: Option<Value>,
    plan: Option<Value>,
    /// Plans that are being written, by item, with the id of their record.
    proposals: HashMap<String, (Writing, String)>,
    /// What a call that changes files is about to do, for the question about it.
    changes: HashMap<String, Vec<Value>>,
    stopping: bool,
}

struct Waiting {
    /// The id of the request that has to be answered.
    request: Value,
    kind: String,
}

fn effort(plan: &Plan) -> Option<&str> {
    let options = plan.run["modelSelection"]["options"].as_array();
    options
        .into_iter()
        .flatten()
        .find(|option| option["id"] == "reasoningEffort")
        .and_then(|option| option["value"].as_str())
}

/// What an agent may do without asking, for each access mode.
fn permissions(mode: &str) -> Result<Value, Failure> {
    Ok(match mode {
        "approval-required" => json!({
            "approvalPolicy": "untrusted", "approvalsReviewer": "user", "sandboxPolicy": { "type": "readOnly" },
        }),
        "auto-accept-edits" => json!({
            "approvalPolicy": "on-request", "approvalsReviewer": "user", "sandboxPolicy": { "type": "workspaceWrite" },
        }),
        "auto" => json!({
            "approvalPolicy": "on-request", "approvalsReviewer": "auto_review", "sandboxPolicy": { "type": "workspaceWrite" },
        }),
        "full-access" => json!({
            // `never` also turns down questions of apps before a person sees them.
            "approvalPolicy": { "granular": {
                "mcp_elicitations": true, "request_permissions": false, "rules": false,
                "sandbox_approval": false, "skill_approval": false,
            }},
            "approvalsReviewer": "user", "sandboxPolicy": { "type": "dangerFullAccess" },
        }),
        _ => return Err(super::UNKNOWN_MODE.into()),
    })
}

/// The same for opening an earlier conversation. Codex can go on with a goal in it at once, with
/// what was allowed before, so it opens with nothing more than the turn gets. Here Codex takes
/// only the name of a sandbox and reads the rest of it from the settings of the person.
fn permissions_to_open(mode: &str) -> Result<Value, Failure> {
    let turn = permissions(mode)?;
    let full = turn["sandboxPolicy"]["type"] == "dangerFullAccess";
    Ok(json!({
        "approvalPolicy": turn["approvalPolicy"],
        "approvalsReviewer": turn["approvalsReviewer"],
        "sandbox": if full { "danger-full-access" } else { "read-only" },
    }))
}

fn session_record(plan: &Plan) -> Value {
    let now = time::now();
    json!({
        "id": plan.turn.session, "driver": "codex", "providerInstanceId": plan.turn.instance,
        "status": "ready", "cwd": plan.turn.cwd, "model": plan.run["modelSelection"]["model"],
        "lastError": null, "capabilities": super::providers::capabilities("codex"),
        "createdAt": now, "updatedAt": now,
    })
}

/// Starts a turn in the conversation of the thread, which may have to be opened again first.
pub async fn begin(
    app: &App,
    programs: &Programs,
    plan: &Plan,
    known: Option<Arc<Conversation>>,
) -> Result<Arc<Conversation>, Failure> {
    let shared = programs.get(app, &plan.turn.instance).await?;
    let context = chosen_size(&shared, plan);
    let servers = crate::mcp_servers::on(app);
    if let Some(known) = known {
        if Arc::ptr_eq(&known.shared, &shared) && plan.native_thread() == Some(&known.native) {
            if known.context == context && known.servers == servers {
                known.turn(app, plan, None).await?;
                return Ok(known);
            }
            known.put_away().await;
        } else {
            known.close().await;
        }
    }
    let project = plan.thread["projectId"].as_str().unwrap_or_default();
    let browser = !crate::previews::outside(app, &plan.turn.thread)
        && crate::previews::is_allowed(app, project);
    let issued =
        app.shared::<Credentials>()
            .issue(&plan.turn.thread, &plan.turn.instance, false, browser);
    let model = &plan.run["modelSelection"]["model"];
    let mut params = json!({
        "cwd": plan.turn.cwd,
        "model": model,
        "config": {
            "tools.update_plan.enabled": true,
            "mcp_optional_startup_grace_ms": 10000,
            "features.concurrent_reasoning_summaries": true,
            "shell_environment_policy.set.T3CODE_THREAD_ID": plan.turn.thread,
            "mcp_servers.slop-factory": {
                "url": format!("http://127.0.0.1:{}/mcp", app.identity.port),
                "tool_timeout_sec": 3900,
                "http_headers": { "Authorization": issued.authorization },
            },
        },
    });
    merge(
        &mut params["config"],
        &crate::mcp_servers::for_codex(&servers).into(),
    );
    if let Some(context) = context {
        // It summarizes at nine tenths of this by itself.
        params["config"]["model_context_window"] = json!(context);
    }
    let mut opened = None;
    if let Some(native) = plan.native_thread().filter(|_| plan.earlier_turns) {
        let mut params = params.clone();
        params["threadId"] = json!(native);
        merge(
            &mut params,
            &permissions_to_open(text(&plan.thread, "runtimeMode"))?,
        );
        // Codex can have lost it. Then a new conversation starts with what was said.
        opened = shared.ask("thread/resume", &params).await.ok();
    }
    let mut changed = None;
    if let (None, Some(copy)) = (&opened, &plan.copy) {
        let mut params = params.clone();
        merge(
            &mut params,
            &permissions_to_open(text(&plan.thread, "runtimeMode"))?,
        );
        merge(
            &mut params,
            &json!({ "threadId": copy.native, "excludeTurns": true }),
        );
        if let Some(until) = &copy.until {
            params["lastTurnId"] = json!(until);
        }
        match shared.ask("thread/fork", &params).await {
            Ok(copied) => opened = Some(copied),
            Err(error) => {
                eprintln!("Codex could not copy a conversation: {error}");
                let mut without = plan.clone();
                without.without_copy();
                changed = Some(without);
            }
        }
    }
    let plan = changed.as_ref().unwrap_or(plan);
    let opened = match opened {
        Some(opened) => opened,
        None => {
            params["threadSource"] = json!("user");
            shared.ask("thread/start", &params).await?
        }
    };
    let native = opened["thread"]["id"]
        .as_str()
        .ok_or("Codex did not name the conversation.")?
        .to_owned();
    let (send, heard) = mpsc::unbounded_channel();
    held(&shared.conversations).insert(native.clone(), send);
    let title = json!({ "threadId": native, "name": plan.thread["title"] });
    let naming = shared.clone();
    tokio::spawn(async move { naming.ask("thread/name/set", &title).await.map(|_| ()) });
    let record = session_record(plan);
    let conversation = Arc::new(Conversation {
        default_effort: opened["reasoningEffort"].clone(),
        shared,
        native,
        context,
        servers,
        credential: issued.session_id,
        state: Mutex::new(State {
            session: record.clone(),
            ..State::default()
        }),
        ends: watch::Sender::new(0),
        named: Notify::new(),
    });
    tokio::spawn(conversation.clone().listen(app.clone(), heard));
    if let Err(error) = conversation.turn(app, plan, Some(record)).await {
        conversation.close().await;
        return Err(error);
    }
    Ok(conversation)
}

impl Conversation {
    async fn turn(&self, app: &App, plan: &Plan, record: Option<Value>) -> Result<(), Failure> {
        app.shared::<Credentials>().touch(&plan.turn.thread);
        let mut message = prompt::read(&app.identity.data_dir, &plan.message);
        let (whole, native) = (plan.clone(), self.native.clone());
        let (scratch, project, cwd) = (
            app.identity.scratch.to_string(),
            text(&plan.thread, "projectId").to_owned(),
            plan.turn.cwd.clone(),
        );
        let (before, computer) = app
            .db
            .read(move |tx| {
                let before = prompt::earlier(tx, &whole, &native)?;
                Ok((
                    before,
                    prompt::whole_computer(tx, &scratch, &project, &cwd)?,
                ))
            })
            .await?;
        // Codex takes it into its own record, so that the message stays as it was written.
        let mut delivery = "injected";
        if !before.earlier.is_empty() {
            let history = json!({ "threadId": self.native, "items": before.earlier.items() });
            if let Err(error) = self.shared.ask("thread/inject_items", &history).await {
                // An older Codex does not know this. After another mistake it may have it already.
                if error.to_string() != UNKNOWN_METHOD {
                    return Err(error);
                }
                delivery = "inline";
                message.text = before.earlier.before(&message.text);
            }
        }
        message.text = before.note + &message.text;
        let mode = text(&plan.thread, "runtimeMode");
        let model = &plan.run["modelSelection"]["model"];
        let effort = effort(plan).or_else(|| self.default_effort.as_str());
        let mut params = permissions(mode)?;
        merge(
            &mut params,
            &json!({
                "threadId": self.native,
                "cwd": plan.turn.cwd,
                "input": message.for_codex(),
                "model": model,
                "effort": effort,
                "collaborationMode": {
                    "mode": plan.thread["interactionMode"],
                    "settings": { "model": model, "reasoning_effort": effort },
                },
            }),
        );
        let mut context = json!({
            "slop_factory_runtime": { "kind": "application", "value": prompt::about_this_app("Codex") },
        });
        if !computer.is_empty() {
            context["slop_factory_workspace"] = json!({ "kind": "application", "value": computer });
        }
        params["additionalContext"] = context;
        if let Some(tier) = plan.run["modelSelection"]["options"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|option| option["id"] == "serviceTier")
            .and_then(|option| option["value"].as_str())
            .filter(|tier| *tier != "auto")
        {
            // Omitting Standard would inherit the last fast tier on a reused thread.
            params["serviceTierForTurn"] = json!(tier);
        }
        {
            let mut state = self.state.lock().await;
            if state.allowed_in != mode {
                state.allowed.clear();
                mode.clone_into(&mut state.allowed_in);
            }
            let mut events = runs::running(plan, &self.native, record, &json!({}));
            let meta = plan.turn.run_meta();
            events.extend(before.earlier.delivered(&self.native, delivery, &meta));
            runs::store_running(app, plan, &self.native, events).await?;
            state.turn = Some(Active {
                turn: plan.turn.clone(),
                mode: Mode::of(app),
                named: false,
                full_access: mode == "full-access",
                writing: HashMap::new(),
                started: HashMap::new(),
                printing: HashSet::new(),
                usage: Value::Null,
                before: None,
                error: None,
                plan: None,
                proposals: HashMap::new(),
                changes: HashMap::new(),
                stopping: false,
            });
        }
        let begun = self.shared.ask("turn/start", &params).await;
        let mut state = self.state.lock().await;
        match begun {
            Ok(answer) => {
                if let (Some(active), Some(id)) =
                    (state.turn.as_mut(), answer["turn"]["id"].as_str())
                {
                    let events = active.name(id);
                    let thread = active.turn.thread.clone();
                    self.named.notify_waiters();
                    store(app, &thread, events).await?;
                }
                Ok(())
            }
            Err(error) => {
                // The end of the program closes the turn by itself.
                if self.shared.gone.load(Ordering::Acquire) || state.turn.take().is_none() {
                    return Ok(());
                }
                Err(error)
            }
        }
    }

    async fn listen(self: Arc<Self>, app: App, mut heard: mpsc::UnboundedReceiver<Heard>) {
        loop {
            let due = self.state.lock().await.turn.as_ref().and_then(Active::due);
            let heard = tokio::select! {
                heard = heard.recv() => heard,
                () = streaming::until(due) => {
                    self.pause(&app).await;
                    continue;
                }
            };
            let Some(heard) = heard else { break };
            let stored = match heard {
                Heard::Message(message) => self.hear(&app, &message).await,
                Heard::End(code) => self.ended(&app, code).await,
            };
            if let Err(error) = stored {
                eprintln!("a message of Codex could not be stored: {error}");
            }
        }
        app.shared::<Credentials>().revoke_session(&self.credential);
        self.ends.send_modify(|count| *count += 1);
    }

    /// The agent said nothing for a moment, so what was held back is shown.
    async fn pause(&self, app: &App) {
        let mut state = self.state.lock().await;
        let Some(active) = state.turn.as_mut() else {
            return;
        };
        let (thread, events) = (active.turn.thread.clone(), active.flush());
        if let Err(error) = store(app, &thread, events).await {
            eprintln!("a piece of a reply could not be stored: {error}");
        }
    }

    async fn ended(&self, app: &App, code: Option<i32>) -> Result<(), Failure> {
        let mut state = self.state.lock().await;
        let Some(active) = state.turn.take() else {
            state.jobs.clear();
            return match &state.last {
                Some(last) => background::keep(app, last, &[]).await,
                None => Ok(()),
            };
        };
        if active.stopping {
            return self
                .finish(app, &mut state, active, "interrupted", None)
                .await;
        }
        let how = code.map_or("the provider process ended".to_owned(), |code| {
            format!("the provider process exited with code {code}")
        });
        let why = format!(
            "The provider event stream closed unexpectedly: {how}. Check the server logs for the provider's output, then retry the turn."
        );
        let now = time::now();
        merge(
            &mut state.session,
            &json!({ "status": "error", "lastError": why, "updatedAt": now }),
        );
        let meta = json!({ "driver": "codex", "providerInstanceId": active.turn.instance });
        let event = Event::new("provider-session.updated", state.session.clone(), meta);
        store(app, &active.turn.thread, vec![event]).await?;
        self.finish(
            app,
            &mut state,
            active,
            "failed",
            Some(failure("unknown", Some("process_exited"), &why)),
        )
        .await
    }

    async fn finish(
        &self,
        app: &App,
        state: &mut State,
        active: Active,
        status: &'static str,
        why: Option<Value>,
    ) -> Result<(), Failure> {
        for item in &active.printing {
            questions::printed(app, item);
        }
        let cut_off = why
            .as_ref()
            .is_some_and(|why| why["code"] == "process_exited");
        let mut events = Vec::new();
        let part = if status == "completed" {
            "completed"
        } else {
            "interrupted"
        };
        for (writing, plan) in active.proposals.values() {
            if !writing.text().trim().is_empty() {
                let (native, words) = (&writing.native, writing.text());
                let started = &writing.started;
                let shown = active
                    .turn
                    .proposal(native, words, started, Some(plan), part);
                events.extend(shown);
            }
        }
        for (writing, more) in active.writing.values() {
            if !writing.text().is_empty() {
                events.extend(active.turn.reply(
                    &writing.native,
                    writing.text(),
                    part,
                    &writing.started,
                    more,
                ));
            }
        }
        let mut turn = json!({});
        if cut_off {
            // The run failed, but not the agent. `prompt::earlier` tells it so.
            turn["status"] = json!("interrupted");
        }
        let mut conversation = json!({});
        if !active.usage.is_null() {
            let count = |of: &Value, name: &str| of[name].as_i64().unwrap_or(0);
            let before = active.before.clone().unwrap_or_default();
            let spent = |name: &str| count(&active.usage["total"], name) - count(&before, name);
            turn["turnTokenUsage"] = json!({
                "inputTokens": spent("inputTokens"),
                "cachedInputTokens": spent("cachedInputTokens"),
                "cacheCreationTokens": spent("cacheWriteInputTokens"),
                "outputTokens": spent("outputTokens"),
                "reasoningTokens": spent("reasoningOutputTokens"),
                "usageScope": "main_agent",
                "usageStatus": if status == "completed" { "complete" } else { "partial" },
                "hasSubagents": false,
            });
            conversation["contextUsage"] = json!({
                "usedTokens": active.usage["last"]["totalTokens"],
                "maxTokens": active.usage["modelContextWindow"],
            });
        }
        if cut_off {
            state.jobs.clear();
        }
        conversation[background::FIELD] = json!(state.jobs);
        state.last = Some(active.turn.clone());
        state.waiting.clear();
        let end = End {
            status,
            failure: why,
            turn,
            conversation,
        };
        runs::finish(app, &active.turn, end, events).await?;
        self.ends.send_modify(|count| *count += 1);
        Ok(())
    }

    async fn hear(&self, app: &App, message: &Value) -> Result<(), Failure> {
        let mut state = self.state.lock().await;
        let (method, params) = (text(message, "method"), &message["params"]);
        if !message["id"].is_null() {
            return self.asked(app, &mut state, method, message).await;
        }
        let item = &params["item"];
        if item["type"] == "commandExecution" {
            let id = text(item, "id");
            match (method, item["processId"].as_str()) {
                ("item/started", Some(process)) => {
                    state.commands.insert(id.to_owned(), process.to_owned());
                    let run = state.turn.as_ref().map(|active| active.turn.run.as_str());
                    let job = json!({
                        "taskId": id, "nativeItemId": id, "kind": "command", "runId": run,
                        "command": item["command"], "startedAt": time::now(),
                    });
                    state.jobs.push(job);
                }
                ("item/completed", _) => {
                    state.commands.remove(id);
                    state.jobs.retain(|job| job["taskId"] != id);
                    // In its turn the command is a step there, and not in the list.
                    if state.turn.is_none()
                        && let Some(last) = &state.last
                    {
                        background::keep(app, last, &state.jobs).await?;
                    }
                }
                _ => {}
            }
        }
        let Some(active) = state.turn.as_mut() else {
            return Ok(());
        };
        if let Some(turn) = params["turnId"].as_str()
            && active.named
            && turn != active.turn.native
        {
            // Of a turn before, or of a helper agent.
            return Ok(());
        }
        let events = match method {
            "turn/started" => {
                self.named.notify_waiters();
                active.name(text(&params["turn"], "id"))
            }
            "item/started" => active.item(&params["item"], false),
            "item/completed" => {
                if params["item"]["type"] == "userMessage"
                    && let Some(id) = params["item"]["clientId"].as_str()
                {
                    let id = ids::message_item(id);
                    let row = app.db.read(move |tx| get(tx, Table::Items, &id)).await?;
                    match row.filter(|row| row["status"] == "pending") {
                        Some(mut row) => {
                            let now = time::now();
                            merge(
                                &mut row,
                                &json!({ "status": "completed", "completedAt": now, "updatedAt": now }),
                            );
                            vec![Event::new(
                                "turn-item.updated",
                                row,
                                active.turn.meta(&active.turn.node),
                            )]
                        }
                        None => Vec::new(),
                    }
                } else {
                    let item = active.output_of(text(&params["item"], "id"));
                    if active.printing.remove(&item) {
                        questions::printed(app, &item);
                    }
                    active.item(&params["item"], true)
                }
            }
            "item/agentMessage/delta" => {
                active.words(text(params, "itemId"), text(params, "delta"))
            }
            "item/plan/delta" => active.proposes(text(params, "itemId"), text(params, "delta")),
            "item/commandExecution/outputDelta" => {
                let item = active.output_of(text(params, "itemId"));
                questions::print(app, &item, text(params, "delta"));
                active.printing.insert(item);
                Vec::new()
            }
            "turn/plan/updated" => active.steps(&params["plan"]),
            "thread/tokenUsage/updated" => active.counted(&params["tokenUsage"]),
            "error" => {
                if params["willRetry"] != true {
                    active.error = Some(params["error"].clone());
                }
                Vec::new()
            }
            "turn/completed" => {
                let turn = &params["turn"];
                if active.named && turn["id"] != active.turn.native.as_str() {
                    return Ok(());
                }
                let error = if turn["error"].is_null() {
                    active.error.clone()
                } else {
                    Some(turn["error"].clone())
                };
                let (status, mut why) = match text(turn, "status") {
                    "interrupted" => ("interrupted", None),
                    "failed" => ("failed", Some(why_failed(error.as_ref()))),
                    _ => ("completed", None),
                };
                if let Some(why) = &mut why
                    && why["class"] == "usage_limit"
                {
                    why["resetAt"] = json!(self.shared.reset(text(why, "message")).await);
                }
                if let Some(active) = state.turn.take() {
                    self.finish(app, &mut state, active, status, why).await?;
                }
                return Ok(());
            }
            _ => Vec::new(),
        };
        let thread = active.turn.thread.clone();
        store(app, &thread, events).await
    }

    fn reply(&self, id: &Value, result: &Value) {
        self.shared
            .program
            .send(&json!({ "id": id, "result": result }));
    }

    async fn asked(
        &self,
        app: &App,
        state: &mut State,
        method: &str,
        message: &Value,
    ) -> Result<(), Failure> {
        let (id, params) = (&message["id"], &message["params"]);
        let Some(active) = state.turn.as_mut() else {
            self.shared.refuse(id);
            return Ok(());
        };
        let turn = active.turn.clone();
        let item = text(params, "itemId");
        let (kind, words) = match method {
            "item/commandExecution/requestApproval" => {
                let network = &params["networkApprovalContext"];
                let more_network = params["proposedNetworkPolicyAmendments"]
                    .as_array()
                    .is_some_and(|all| !all.is_empty());
                if active.full_access && network.is_null() && !more_network {
                    self.reply(id, &json!({ "decision": "accept" }));
                    return Ok(());
                }
                let filled = |name: &str| {
                    let text = params[name].as_str();
                    text.filter(|text| !text.trim().is_empty())
                };
                let mut lines = Vec::from_iter(filled("command").map(str::to_owned));
                lines.extend(filled("cwd").map(|cwd| format!("cwd {cwd}")));
                if network.is_object() {
                    let (protocol, host) = (text(network, "protocol"), text(network, "host"));
                    lines.push(format!("network {protocol} {host}"));
                }
                ("command", lines.join("\n"))
            }
            "item/fileChange/requestApproval" => {
                let known = active.changes.get(item).map_or(&[][..], Vec::as_slice);
                (
                    "file-change",
                    changes_in_words(known, text(params, "grantRoot")),
                )
            }
            "item/tool/requestUserInput" => {
                let questions: Vec<Value> = params["questions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|question| {
                        json!({
                            "id": question["id"], "header": question["header"], "question": question["question"],
                            "options": question["options"].as_array().cloned().unwrap_or_default(),
                        })
                    })
                    .collect();
                let mut asked =
                    Asked::new(&turn, item, "user_input", json!({ "questions": questions }));
                asked.own_item = true;
                asked.parent = None;
                state.waiting.insert(
                    asked.id.clone(),
                    Waiting {
                        request: id.clone(),
                        kind: "user_input".into(),
                    },
                );
                return store(app, &turn.thread, turn.request(&asked, &json!({}))).await;
            }
            _ => {
                self.shared.refuse(id);
                return Ok(());
            }
        };
        if state.allowed.contains(kind) {
            self.reply(id, &json!({ "decision": "acceptForSession" }));
            return Ok(());
        }
        let mut fields = json!({});
        if !words.is_empty() {
            fields["prompt"] = json!(words);
        }
        if let Some(reason) = params["reason"].as_str() {
            fields["reason"] = json!(reason);
        }
        let asked = Asked::new(&turn, item, kind, fields);
        state.waiting.insert(
            asked.id.clone(),
            Waiting {
                request: id.clone(),
                kind: kind.to_owned(),
            },
        );
        store(app, &turn.thread, turn.request(&asked, &json!({}))).await
    }

    pub async fn answer(&self, request: &str, answer: &Value) -> bool {
        let mut state = self.state.lock().await;
        let Some(waiting) = state.waiting.remove(request) else {
            return false;
        };
        if waiting.kind == "user_input" {
            let answers: serde_json::Map<String, Value> = answer["answers"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(question, answer)| {
                    let all = if answer.is_array() {
                        answer.clone()
                    } else {
                        json!([answer])
                    };
                    (question.clone(), json!({ "answers": all }))
                })
                .collect();
            self.reply(&waiting.request, &json!({ "answers": answers }));
            return true;
        }
        let decision = match text(answer, "decision") {
            "acceptAlways" => "acceptForSession",
            decision => decision,
        };
        if decision == "acceptForSession" {
            state.allowed.insert(waiting.kind);
        }
        self.reply(&waiting.request, &json!({ "decision": decision }));
        true
    }

    pub async fn steer(&self, app: &App, message: &Value) -> Result<bool, Failure> {
        let input = prompt::read(&app.identity.data_dir, message).for_codex();
        let until = Instant::now() + Duration::from_secs(30);
        let turn = loop {
            let named = self.named.notified();
            tokio::pin!(named);
            named.as_mut().enable();
            {
                let state = self.state.lock().await;
                match &state.turn {
                    Some(active) if active.stopping => return Ok(false),
                    Some(active) if active.named => break active.turn.native.clone(),
                    None => return Ok(false),
                    // Just begun: Codex names it in a moment.
                    Some(_) => {}
                }
            }
            if tokio::time::timeout_at(until.into(), named).await.is_err() {
                return Ok(false);
            }
        };
        let params = json!({
            "threadId": self.native, "expectedTurnId": turn, "input": input,
            "clientUserMessageId": message["id"],
        });
        Ok(self.shared.ask("turn/steer", &params).await.is_ok())
    }

    /// `false` when Codex did not confirm in time that the turn and its commands ended.
    pub async fn stop(&self) -> bool {
        let mut ends = self.ends.subscribe();
        ends.borrow_and_update();
        let turn = {
            let mut state = self.state.lock().await;
            // What it waits for is answered with a no, or it would never come to its end.
            let waiting: Vec<_> = state.waiting.drain().collect();
            for (_, waiting) in waiting {
                if waiting.kind == "user_input" {
                    self.reply(&waiting.request, &json!({ "answers": {} }));
                } else {
                    self.reply(&waiting.request, &json!({ "decision": "cancel" }));
                }
            }
            state.turn.as_mut().map(|active| {
                active.stopping = true;
                active.turn.native.clone()
            })
        };
        let mut stopped = true;
        if let Some(turn) = turn {
            let params = json!({ "threadId": self.native, "turnId": turn });
            let asked = self.shared.ask("turn/interrupt", &params);
            let ended = tokio::time::timeout(Duration::from_secs(10), async {
                let _ = asked.await;
                ends.changed().await.is_ok()
            });
            stopped = ended.await.is_ok();
        }
        // Codex ends the turn, but not the commands that it started.
        let commands = self.state.lock().await.commands.clone();
        let ending = commands.values().map(|process| self.end_command(process));
        let ended = futures_util::future::join_all(ending).await;
        let mut state = self.state.lock().await;
        for (item, ended) in commands.keys().zip(ended) {
            stopped &= ended;
            if ended {
                state.commands.remove(item);
                state.jobs.retain(|job| job["taskId"] != item.as_str());
            }
        }
        stopped
    }

    /// Ends a command that Codex still runs. `false` when it may go on.
    async fn end_command(&self, process: &str) -> bool {
        let params = json!({ "threadId": self.native, "processId": process });
        let ending = async {
            let answer = self
                .shared
                .ask("thread/backgroundTerminals/terminate", &params)
                .await;
            match answer {
                Ok(answer) if answer["terminated"] == true => return true,
                Ok(_) => {}
                // With the program or the conversation gone, its commands are gone too.
                Err(error) => {
                    return self.shared.gone.load(Ordering::Acquire)
                        || error.to_string().contains("thread not found");
                }
            }
            // It had ended by itself, unless Codex still lists it.
            let mut cursor = Value::Null;
            loop {
                let mut params = json!({ "threadId": self.native });
                if !cursor.is_null() {
                    params["cursor"] = cursor;
                }
                let list = "thread/backgroundTerminals/list";
                let Ok(page) = self.shared.ask(list, &params).await else {
                    return false;
                };
                let running = page["data"].as_array().into_iter().flatten();
                if running.into_iter().any(|it| it["processId"] == process) {
                    return false;
                }
                cursor = page["nextCursor"].clone();
                if cursor.is_null() {
                    return true;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(10), ending)
            .await
            .unwrap_or(false)
    }

    pub fn account(&self) -> &str {
        &self.shared.launch.account.id
    }

    /// Sends the conversation and the logs of Codex to OpenAI, and gives the id of the report.
    pub async fn send_feedback(&self, reason: Option<&str>) -> Result<Value, Failure> {
        let mut params = json!({
            "classification": "bug", "includeLogs": true, "threadId": self.native,
        });
        if let Some(reason) = reason {
            params["reason"] = json!(reason);
        }
        let limit = Duration::from_mins(10);
        let sent = self.shared.ask_within("feedback/upload", &params, limit);
        let id = sent.await?["threadId"].clone();
        if id.is_string() {
            Ok(id)
        } else {
            Err("Codex did not name the report.".into())
        }
    }

    /// `codex resume` lists the conversation by this name. An older Codex cannot do it.
    pub async fn rename(&self, title: &str) {
        let params = json!({ "threadId": self.native, "name": title });
        let asked = self.shared.ask("thread/name/set", &params);
        let _ = tokio::time::timeout(Duration::from_secs(10), asked).await;
    }

    /// Leaves the conversation. The program goes on for other threads.
    /// Ends it so that it can be opened again with other settings. Before Codex has put it away it
    /// refuses that, or opens it as it was.
    async fn put_away(&self) {
        let (tell, closed) = oneshot::channel();
        held(&self.shared.closings).insert(self.native.clone(), tell);
        if self.leave().await == Some("unsubscribed".into()) {
            let _ = tokio::time::timeout(Duration::from_secs(10), closed).await;
        }
        held(&self.shared.closings).remove(&self.native);
    }

    pub async fn close(&self) {
        self.leave().await;
    }

    /// Codex may put it away. Gives what it says to that.
    async fn leave(&self) -> Option<Value> {
        if self.state.lock().await.turn.is_some() {
            self.stop().await;
        }
        held(&self.shared.conversations).remove(&self.native);
        if self.shared.gone.load(Ordering::Acquire) {
            return None;
        }
        let limit = Duration::from_secs(5);
        let params = json!({ "threadId": self.native });
        let left = self.shared.ask_within("thread/unsubscribe", &params, limit);
        Some(left.await.ok()?["status"].clone())
    }
}

fn why_failed(error: Option<&Value>) -> Value {
    let Some(error) = error else {
        return failure("provider_error", None, "Codex stopped with an error.");
    };
    let info = &error["codexErrorInfo"];
    let code = info.as_str().map(str::to_owned).or_else(|| {
        info.as_object()
            .and_then(|info| info.keys().next().cloned())
    });
    let class = match code.as_deref() {
        Some("usageLimitExceeded" | "rateLimitExceeded") => "usage_limit",
        Some("responseTooManyFailedAttempts")
            if info["responseTooManyFailedAttempts"]["httpStatusCode"] == 429 =>
        {
            "usage_limit"
        }
        Some(
            "httpConnectionFailed"
            | "responseStreamConnectionFailed"
            | "responseStreamDisconnected",
        ) => "transport_error",
        _ => "provider_error",
    };
    failure(
        class,
        code.as_deref(),
        error["message"]
            .as_str()
            .unwrap_or("Codex stopped with an error."),
    )
}

/// Every file that a call would change, one on a line, and the folder it wants to write in.
fn changes_in_words(changes: &[Value], folder: &str) -> String {
    let mut lines: Vec<_> = changes
        .iter()
        .map(|change| {
            let kind = change["kind"]["type"].as_str();
            let kind = kind.or(change["kind"].as_str()).unwrap_or("update");
            let line = format!("{kind} {}", text(change, "path"));
            match change["kind"]["move_path"].as_str() {
                Some(to) => format!("{line} -> {to}"),
                None => line,
            }
        })
        .collect();
    lines.sort();
    if !folder.trim().is_empty() {
        lines.push(format!("write {}", folder.trim()));
    }
    lines.join("\n")
}

/// A path as Git writes it in a patch, in quotes when it holds something special.
fn quoted(prefix: &str, path: &str) -> String {
    let path = format!("{prefix}{path}");
    if path.contains([' ', '"', '\\', '\n', '\t']) || prefix.len() > 1 {
        format!("\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        path
    }
}

/// The changes of a call as one patch.
fn patch(changes: &[Value]) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for change in changes {
        let (path, diff) = (text(change, "path"), text(change, "diff"));
        let (a, b) = (quoted("a/", path), quoted("b/", path));
        let _ = writeln!(out, "diff --git {a} {b}");
        let kind = change["kind"]["type"]
            .as_str()
            .or_else(|| change["kind"].as_str())
            .unwrap_or("update");
        if kind == "update" {
            let to = change["kind"]["move_path"]
                .as_str()
                .map_or(b, |to| quoted("b/", to));
            let _ = writeln!(out, "--- {a}\n+++ {to}");
            out.push_str(diff);
            if !diff.ends_with('\n') {
                out.push('\n');
            }
            continue;
        }
        let lines: Vec<_> = diff.split_terminator('\n').collect();
        let count = lines.len();
        let (sign, range) = if kind == "delete" {
            let _ = writeln!(out, "deleted file mode 100644\n--- {a}\n+++ /dev/null");
            ('-', format!("@@ -1,{count} +0,0 @@"))
        } else {
            let _ = writeln!(out, "new file mode 100644\n--- /dev/null\n+++ {b}");
            ('+', format!("@@ -0,0 +1,{count} @@"))
        };
        let _ = writeln!(out, "{range}");
        for line in lines {
            let _ = writeln!(out, "{sign}{line}");
        }
    }
    out
}

impl Active {
    fn due(&self) -> Option<Instant> {
        let texts = self.writing.values().map(|(writing, _)| writing);
        let plans = self.proposals.values().map(|(writing, _)| writing);
        texts.chain(plans).filter_map(Writing::due).min()
    }

    /// A piece of a plan that is being written.
    fn proposes(&mut self, item: &str, piece: &str) -> Vec<Event> {
        if piece.is_empty() {
            return Vec::new();
        }
        let (writing, plan) = self.proposals.entry(item.to_owned()).or_insert_with(|| {
            (
                Writing::new(item.to_owned(), Mode::Paragraphs),
                self.turn.plan_id(),
            )
        });
        let (plan, started) = (plan.clone(), writing.started.clone());
        match writing.add(piece) {
            Some(shown) => self
                .turn
                .proposal(item, shown, &started, Some(&plan), "running"),
            None => Vec::new(),
        }
    }

    fn flush(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        for (writing, plan) in self.proposals.values_mut() {
            let (native, started) = (writing.native.clone(), writing.started.clone());
            if let Some(shown) = writing.flush() {
                let shown = self
                    .turn
                    .proposal(&native, shown, &started, Some(plan), "running");
                events.extend(shown);
            }
        }
        for (writing, more) in self.writing.values_mut() {
            let (native, started) = (writing.native.clone(), writing.started.clone());
            if let Some(shown) = writing.flush() {
                events.extend(self.turn.reply(&native, shown, "running", &started, more));
            }
        }
        events
    }

    fn output_of(&self, native: &str) -> String {
        ids::item("turn-item", self.turn.driver, native)
    }

    /// Codex names a turn in its answer and in a message, whichever comes first.
    fn name(&mut self, id: &str) -> Vec<Event> {
        if self.named || id.is_empty() {
            return Vec::new();
        }
        self.named = true;
        self.turn.native = id.to_owned();
        vec![self.turn.record(&json!({}))]
    }

    fn words(&mut self, item: &str, piece: &str) -> Vec<Event> {
        let mode = self.mode;
        let (writing, more) = self
            .writing
            .entry(item.to_owned())
            .or_insert_with(|| (Writing::new(item.to_owned(), mode), json!({})));
        let started = writing.started.clone();
        let more = more.clone();
        match writing.add(piece) {
            Some(shown) => self.turn.reply(item, shown, "running", &started, &more),
            None => Vec::new(),
        }
    }

    fn steps(&mut self, plan: &Value) -> Vec<Event> {
        let steps: Vec<_> = plan
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(index, step)| {
                let status = match step["status"].as_str() {
                    Some("completed") => "completed",
                    Some("inProgress") => "running",
                    _ => "pending",
                };
                (
                    format!("step-{}", index + 1),
                    text(step, "step").to_owned(),
                    status.to_owned(),
                )
            })
            .collect();
        if steps.is_empty() {
            return Vec::new();
        }
        let id = self
            .plan
            .as_ref()
            .map_or_else(|| self.turn.plan_id(), |plan| text(plan, "id").to_owned());
        let started = self
            .started
            .entry("turn-plan".to_owned())
            .or_insert_with(time::now)
            .clone();
        let native = format!("turn-plan:{}", self.turn.native);
        let names = (native.as_str(), Some(self.turn.native.as_str()));
        let events = self
            .turn
            .todo(names, &id, &started, &steps, self.plan.as_ref());
        self.plan = events
            .iter()
            .find(|event| event.kind == "plan.updated")
            .map(|event| event.payload.clone());
        events
    }

    fn counted(&mut self, usage: &Value) -> Vec<Event> {
        let count = |of: &Value, name: &str| of[name].as_i64().unwrap_or(0);
        let (total, last) = (&usage["total"], &usage["last"]);
        self.before.get_or_insert_with(|| {
            let names = [
                "inputTokens",
                "cachedInputTokens",
                "cacheWriteInputTokens",
                "outputTokens",
                "reasoningOutputTokens",
            ];
            Value::Object(
                names
                    .iter()
                    .map(|name| {
                        (
                            (*name).to_owned(),
                            json!(count(total, name) - count(last, name)),
                        )
                    })
                    .collect(),
            )
        });
        self.usage = usage.clone();
        vec![self.turn.record(&json!({ "tokenUsage": {
            "usedTokens": last["totalTokens"],
            "maxTokens": usage["modelContextWindow"],
            "inputTokens": last["inputTokens"],
            "cachedInputTokens": last["cachedInputTokens"],
            "cacheWriteInputTokens": last["cacheWriteInputTokens"],
            "outputTokens": last["outputTokens"],
            "reasoningOutputTokens": last["reasoningOutputTokens"],
            "updatedAt": time::now(),
        }}))]
    }

    fn item(&mut self, item: &Value, done: bool) -> Vec<Event> {
        let (id, kind) = (text(item, "id"), text(item, "type"));
        if id.is_empty() {
            return Vec::new();
        }
        let started = self
            .started
            .entry(id.to_owned())
            .or_insert_with(time::now)
            .clone();
        let status = match (done, item["status"].as_str()) {
            (_, Some("declined")) => "cancelled",
            (_, Some("failed")) => "failed",
            (true, _) => "completed",
            (false, _) => "running",
        };
        let shown: (&str, Value) = match kind {
            "agentMessage" => {
                let more = item["phase"]
                    .as_str()
                    .map_or(json!({}), |phase| json!({ "phase": phase }));
                if !done {
                    let mut writing = Writing::new(id.to_owned(), self.mode);
                    writing.started = started;
                    self.writing.insert(id.to_owned(), (writing, more));
                    return vec![self.turn.place(id)];
                }
                self.writing.remove(id);
                let said = text(item, "text");
                if said.is_empty() {
                    return Vec::new();
                }
                return self.turn.reply(id, said, "completed", &started, &more);
            }
            "reasoning" => {
                if !done {
                    return Vec::new();
                }
                let parts = item["summary"].as_array().cloned().unwrap_or_default();
                return parts
                    .iter()
                    .filter_map(Value::as_str)
                    .enumerate()
                    .filter(|(_, part)| !part.trim().is_empty())
                    .flat_map(|(index, part)| self.thought(id, index, part, &started))
                    .collect();
            }
            "commandExecution" => {
                let mut fields = json!({ "input": item["command"], "completionWake": "always" });
                if let Some(output) = item["aggregatedOutput"].as_str() {
                    fields["output"] = json!(output);
                }
                if status == "cancelled" {
                    fields["toolNonExecutionKind"] = json!("declined");
                }
                if item["exitCode"].is_number() {
                    fields["exitCode"] = item["exitCode"].clone();
                }
                ("command_execution", fields)
            }
            "fileChange" => {
                let changes = item["changes"].as_array().cloned().unwrap_or_default();
                if done {
                    self.changes.remove(id);
                } else {
                    self.changes.insert(id.to_owned(), changes.clone());
                }
                let names: Vec<_> = changes.iter().map(|change| text(change, "path")).collect();
                let listed: Vec<_> = changes
                    .iter()
                    .map(|change| {
                        let kind = change["kind"]["type"]
                            .as_str()
                            .or_else(|| change["kind"].as_str());
                        json!({ "path": change["path"], "operation": kind.unwrap_or("update") })
                    })
                    .collect();
                let name = match names.as_slice() {
                    [] => "file".to_owned(),
                    [one] => (*one).to_owned(),
                    many => format!("{} files", many.len()),
                };
                (
                    "file_change",
                    json!({ "fileName": name, "changes": listed, "diffStr": patch(&changes) }),
                )
            }
            "webSearch" => {
                let asked = item["query"].as_str().filter(|query| !query.is_empty());
                (
                    "web_search",
                    asked.map_or(json!({}), |query| json!({ "patterns": [query] })),
                )
            }
            "plan" => {
                let plan = text(item, "text");
                if !done || plan.trim().is_empty() {
                    return Vec::new();
                }
                let known = self.proposals.remove(id);
                let known = known.as_ref().map(|(_, plan)| plan.as_str());
                return self.turn.proposal(id, plan, &started, known, "completed");
            }
            "contextCompaction" => {
                if !done {
                    return Vec::new();
                }
                let mut event = self.turn.item(
                    &ids::item("turn-item", self.turn.driver, id),
                    &Item {
                        native: id,
                        reference: None,
                        node: &self.turn.node,
                        kind: "compaction",
                        status,
                        started: &started,
                        title: json!("Context compacted"),
                        fields: json!({}),
                    },
                );
                event.payload["nativeItemRef"] = self.turn.reference(id);
                return vec![event];
            }
            "userMessage" | "" => return Vec::new(),
            "mcpToolCall" => {
                let mut fields = json!({
                    "toolName": format!("mcp__{}__{}", text(item, "server"), text(item, "tool")),
                    "input": item["arguments"],
                });
                for name in ["result", "error"] {
                    if !item[name].is_null() {
                        fields["output"] = item[name].clone();
                    }
                }
                ("dynamic_tool", fields)
            }
            other => {
                let mut input = item.clone();
                if let Some(input) = input.as_object_mut() {
                    for name in ["id", "type", "status"] {
                        input.remove(name);
                    }
                }
                ("dynamic_tool", json!({ "toolName": other, "input": input }))
            }
        };
        self.turn.tool(&Item {
            native: id,
            reference: None,
            node: &ids::item("node", self.turn.driver, id),
            kind: shown.0,
            status,
            started: &started,
            title: Value::Null,
            fields: shown.1,
        })
    }

    fn thought(&self, id: &str, index: usize, said: &str, started: &str) -> Vec<Event> {
        let native = json!([self.turn.native, id, "summary", index]).to_string();
        let node = ids::item("node", self.turn.driver, &native);
        let item = Item {
            native: &native,
            reference: Some(id),
            node: &node,
            kind: "reasoning",
            status: "completed",
            started,
            title: Value::Null,
            fields: json!({ "text": said, "streaming": false }),
        };
        vec![
            self.turn.step(&item, "reasoning", &self.turn.node, None),
            self.turn
                .item(&ids::item("turn-item", self.turn.driver, &native), &item),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_new_file_as_a_patch() {
        let change = json!({ "path": "x.txt", "kind": { "type": "add" }, "diff": "one\ntwo\n" });
        assert_eq!(
            patch(&[change]),
            "diff --git \"a/x.txt\" \"b/x.txt\"\nnew file mode 100644\n--- /dev/null\n+++ \"b/x.txt\"\n@@ -0,0 +1,2 @@\n+one\n+two\n"
        );
    }

    #[test]
    fn a_reached_limit_is_named() {
        let error = json!({ "message": "no more", "codexErrorInfo": "usageLimitExceeded" });
        assert_eq!(why_failed(Some(&error))["class"], "usage_limit");
        let error = json!({ "message": "gone", "codexErrorInfo": { "responseStreamDisconnected": { "httpStatusCode": 502 } } });
        assert_eq!(why_failed(Some(&error))["class"], "transport_error");
    }
}
