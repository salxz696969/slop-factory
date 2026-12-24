//! Does the work that follows from stored events: starts turns, passes messages, answers and stops
//! on to the agents, and takes checkpoints. As `EffectWorker.ts`: the work waits in the database,
//! one thread's work runs in order, and a stop or an answer never waits behind a slow start.

use crate::App;
use crate::accounts::{self, Account};
use crate::codex::Codex;
use crate::commands::{self, LIVE};
use crate::db::Failure;
use crate::events::{self, record, records, text};
use crate::registry::Registry;
use crate::time;
use crate::turn::{Outcome, Scope, Turn, Write, ending};
use crate::{checkpoint, claude, codex, recovery};
use rusqlite::{Transaction, params};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::{Notify, mpsc};

/// The history a new conversation gets in words, when the agent's own is gone or was another's.
const MAX_HISTORY: usize = 60_000;

const CUT_OFF: &str = "Note: Slop Factory stopped your previous turn because of a server error, not because of the user. A tool call reported as rejected or interrupted by the user in that turn was cut short by that error; no person asked you to stop.";

/// What a session is told.
pub enum Control {
    Begin(Box<Start>),
    Steer {
        message: String,
        text: String,
        attachments: Vec<Value>,
    },
    Interrupt,
    Answer {
        request: String,
        answer: Value,
    },
    Title(String),
    Close,
}

/// Everything an agent needs to know to start a turn.
#[derive(Clone)]
pub struct Start {
    pub scope: Scope,
    pub account: Account,
    pub cwd: String,
    pub message: String,
    pub text: String,
    pub attachments: Vec<Value>,
    pub model: Value,
    pub runtime: String,
    pub interaction: String,
    /// The agent's own id of the conversation, when it has one.
    pub native: Option<String>,
    /// How many turns this conversation had, with this one.
    pub ordinal: i64,
    pub title: String,
    /// What was said before, when the agent does not know it.
    pub history: Option<String>,
    /// The last turn ended because the program did, not because of the person.
    pub cut_off: bool,
    /// How full the conversation was after its last turn.
    pub usage: Value,
    /// What was noted with the conversation, such as its title.
    pub metadata: Value,
    /// Whether the program was started for this turn.
    pub fresh: bool,
}

impl Start {
    pub fn prompt(&self) -> String {
        match &self.history {
            Some(history) => format!("{history}\n\nUser message:\n{}", self.text),
            None if self.cut_off => format!("{CUT_OFF}\n\n{}", self.text),
            None => self.text.clone(),
        }
    }

    pub fn instructions(&self) -> String {
        let name = if self.account.driver == accounts::CLAUDE {
            "Claude Code"
        } else {
            "Codex"
        };
        format!(
            "<runtime_info>In case you're asked: you are running in Slop Factory through the {name} harness. No need to mention this otherwise. You can embed images, video, and audio using Markdown image syntax with absolute file paths. Link every other file you cite or produce by its absolute path, as in [http.ts:42](/abs/path/http.ts:42), so the user can open it in Slop Factory's files viewer.</runtime_info>"
        )
    }

    /// Begins a new conversation instead of the saved one.
    pub async fn renew(&mut self, app: &App) {
        self.native = None;
        (self.usage, self.metadata) = (Value::Null, Value::Null);
        if self.history.is_none() {
            self.history = history(app, &self.scope).await;
        }
    }

    /// Two turns with the same key can share a program.
    fn key(&self) -> String {
        if self.account.driver == accounts::CODEX {
            return json!([self.account.id, self.cwd]).to_string();
        }
        json!([
            self.account.id,
            self.cwd,
            self.model,
            self.runtime,
            self.interaction
        ])
        .to_string()
    }
}

struct Live {
    send: mpsc::Sender<Control>,
    key: String,
}

#[derive(Default)]
pub struct Engine {
    app: OnceLock<App>,
    wake: Notify,
    live: Mutex<HashMap<String, Live>>,
    codex: tokio::sync::Mutex<HashMap<String, (Account, Codex)>>,
    busy: Mutex<HashSet<String>>,
    closing: AtomicBool,
}

pub fn register(registry: &mut Registry) {
    registry.share(Arc::new(Engine::default()));
}

pub fn wake(app: &App) {
    app.shared::<Engine>().wake.notify_one();
}

pub fn failure(class: &str, code: &str, message: &str) -> Value {
    json!({ "class": class, "message": message, "code": code, "retryable": null })
}

/// The file of an attachment. Its id names it, so an id with a path in it is refused.
pub fn attachment_path(app: &App, attachment: &Value) -> Option<PathBuf> {
    let id = attachment["id"].as_str()?;
    let plain = id
        .chars()
        .all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_'));
    if !plain || id.is_empty() {
        return None;
    }
    let folder = app.identity.data_dir.join("attachments");
    std::fs::read_dir(folder).ok()?.flatten().find_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        (name == id
            || name
                .strip_prefix(id)
                .is_some_and(|rest| rest.starts_with('.')))
        .then(|| entry.path())
    })
}

/// Starts looking for work. Call it once, after the clean-up of the last run.
pub fn run(app: &App) {
    let engine = app.shared::<Engine>();
    let _ = engine.app.set(app.clone());
    let app = app.clone();
    tokio::spawn(async move {
        loop {
            if let Err(error) = look(&app, &engine).await {
                eprintln!("The list of work could not be read: {error}");
            }
            let _ = tokio::time::timeout(Duration::from_secs(30), engine.wake.notified()).await;
        }
    });
}

struct Job {
    id: String,
    thread: String,
    kind: String,
    payload: Value,
}

/// Stops, answers and added messages go ahead of slow work of the same thread.
fn lane(kind: &str) -> &'static str {
    match kind {
        "provider-turn.interrupt" | "provider-turn.steer" | "runtime-request.respond" => "control",
        _ => "work",
    }
}

async fn look(app: &App, engine: &Arc<Engine>) -> Result<(), Failure> {
    if engine.closing.load(Ordering::Relaxed) {
        return Ok(());
    }
    let jobs = app
        .db
        .read(|connection| {
            let mut statement = connection.prepare_cached(
                "SELECT effect_id, thread_id, effect_type, payload_json FROM orchestration_v2_effect_outbox
                 WHERE status = 'pending' AND available_at <= ?1 ORDER BY rowid LIMIT 200",
            )?;
            let rows = statement.query_map([time::now()], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get::<_, String>(3)?))
            })?;
            let mut out = Vec::new();
            for row in rows {
                let (id, thread, kind, payload) = row?;
                out.push(Job {
                    id,
                    thread,
                    kind,
                    payload: serde_json::from_str(&payload)?,
                });
            }
            Ok(out)
        })
        .await?;
    for job in jobs {
        let key = format!("{} {}", lane(&job.kind), job.thread);
        let free = engine
            .busy
            .lock()
            .is_ok_and(|mut busy| busy.insert(key.clone()));
        if !free {
            continue;
        }
        let (app, engine) = (app.clone(), engine.clone());
        tokio::spawn(async move {
            // On its own task, so a panic frees the thread's place too.
            let work = tokio::spawn({
                let app = app.clone();
                async move { perform(&app, job).await }
            });
            if let Err(error) = work.await.map_err(Failure::from).and_then(|done| done) {
                eprintln!("A piece of work failed: {error}");
            }
            if let Ok(mut busy) = engine.busy.lock() {
                busy.remove(&key);
            }
            engine.wake.notify_one();
        });
    }
    Ok(())
}

async fn mark(
    app: &App,
    id: &str,
    status: &'static str,
    error: Option<String>,
) -> Result<(), Failure> {
    let id = id.to_owned();
    app.db
        .write(move |transaction| {
            let now = time::now();
            let done = (status != "running").then(|| now.clone());
            transaction
                .prepare_cached(
                    "UPDATE orchestration_v2_effect_outbox SET status = ?1, updated_at = ?2, completed_at = ?3,
                       last_error = ?4, attempt_count = attempt_count + (?1 = 'running')
                     WHERE effect_id = ?5 AND status IN ('pending', 'running')",
                )?
                .execute(params![status, now, done, error, id])?;
            Ok(())
        })
        .await
}

async fn perform(app: &App, job: Job) -> Result<(), Failure> {
    mark(app, &job.id, "running", None).await?;
    let done = match job.kind.as_str() {
        "provider-turn.start" => start_turn(app, text(&job.payload, "runId")).await,
        "provider-turn.interrupt" => {
            interrupt(app, &job.thread).await;
            Ok(())
        }
        "provider-turn.steer" => steer(app, &job.thread, text(&job.payload, "messageId")).await,
        "runtime-request.respond" => {
            let request = text(&job.payload, "requestId").to_owned();
            tell(
                app,
                &job.thread,
                Control::Answer {
                    request,
                    answer: job.payload.clone(),
                },
            )
            .await;
            Ok(())
        }
        "checkpoint.capture" => {
            checkpoint::capture(app, &job.thread, text(&job.payload, "runId")).await
        }
        "provider-session.detach" => {
            tell(app, &job.thread, Control::Close).await;
            Ok(())
        }
        "provider-session.apply-thread-title" => {
            let title = text(&job.payload, "title").to_owned();
            tell(app, &job.thread, Control::Title(title)).await;
            Ok(())
        }
        "provider-runtime.continue" => recovery::go_on(app, &job.thread, &job.payload).await,
        // Only needs the queue to be looked at, below.
        "queue.advance" => Ok(()),
        // Work that only the original server knows, in a copy of its data.
        _ => {
            return mark(
                app,
                &job.id,
                "cancelled",
                Some("The Rust server does not do this yet.".into()),
            )
            .await;
        }
    };
    let next = matches!(job.kind.as_str(), "checkpoint.capture" | "queue.advance");
    let (thread, id) = (job.thread, job.id);
    match done {
        Ok(()) if next => {
            // In one transaction with the end of this work: there is no moment in which the
            // thread looks free while a queued message still has to start.
            app.db
                .write(move |transaction| {
                    let now = time::now();
                    transaction.execute(
                        "UPDATE orchestration_v2_effect_outbox SET status = 'succeeded', updated_at = ?1, completed_at = ?1 WHERE effect_id = ?2",
                        [&now, &id],
                    )?;
                    commands::start_next(transaction, &thread)?;
                    Ok(())
                })
                .await
        }
        Ok(()) => mark(app, &id, "succeeded", None).await,
        Err(error) => {
            let words = error.to_string();
            mark(app, &id, "failed", Some(words)).await?;
            if next {
                let thread = thread.clone();
                app.db
                    .write(move |transaction| commands::start_next(transaction, &thread).map(drop))
                    .await?;
            }
            Err(error)
        }
    }
}

async fn tell(app: &App, thread: &str, control: Control) -> bool {
    let engine = app.shared::<Engine>();
    let send = engine
        .live
        .lock()
        .ok()
        .and_then(|live| live.get(thread).map(|live| live.send.clone()));
    match send {
        Some(send) => send.send(control).await.is_ok(),
        None => false,
    }
}

/// A session ended by itself. A newer one of the same thread stays.
pub fn forget(app: &App, thread: &str) {
    let engine = app.shared::<Engine>();
    if let Ok(mut live) = engine.live.lock()
        && live.get(thread).is_some_and(|live| live.send.is_closed())
    {
        live.remove(thread);
    }
}

async fn interrupt(app: &App, thread: &str) {
    if tell(app, thread, Control::Interrupt).await {
        return;
    }
    // Nothing runs, for example because the program is only starting. The run must still end.
    let (id, owner) = (thread.to_owned(), app.clone());
    let done = app
        .db
        .write(move |transaction| {
            let runs = records(transaction, "runs", &id, LIVE, "")?;
            let _ = owner;
            for run in runs {
                if let Some(scope) = commands::scope(transaction, &run)? {
                    let outcome = Outcome {
                        status: "interrupted",
                        failure: None,
                        turn: json!({}),
                    };
                    end_stored(transaction, &scope, &outcome)?;
                }
            }
            Ok(())
        })
        .await;
    if let Err(error) = done {
        eprintln!("A stop could not be stored: {error}");
    }
    wake(app);
}

/// Ends a run that no program works on any more, with everything of it that is open.
pub fn end_stored(
    transaction: &Transaction,
    scope: &Scope,
    outcome: &Outcome,
) -> Result<(), Failure> {
    let now = time::now();
    let mut writes = Vec::new();
    let turns = records(
        transaction,
        "provider_turns",
        &scope.thread,
        "status = 'running' AND run_attempt_id = ?2",
        &scope.attempt,
    )?;
    let turn = turns
        .first()
        .map(|turn| text(turn, "id").to_owned())
        .unwrap_or_default();
    let open = "status IN ('pending', 'starting', 'running') AND run_id = ?2";
    let ended = json!({ "status": "interrupted", "completedAt": now });
    for node in records(transaction, "nodes", &scope.thread, open, &scope.run)? {
        if node["id"] != scope.root.as_str() {
            writes.push(scope.patch("node.updated", text(&node, "id"), ended.clone()));
        }
    }
    for item in records(transaction, "turn_items", &scope.thread, open, &scope.run)? {
        if item["type"] == "user_message" {
            continue;
        }
        let mut fields = ended.clone();
        fields["updatedAt"] = now.as_str().into();
        if item.get("streaming").is_some() {
            fields["streaming"] = false.into();
        }
        writes.push(scope.patch("turn-item.updated", text(&item, "id"), fields));
        if let Some(message) = item["messageId"].as_str() {
            writes.push(scope.patch(
                "message.updated",
                message,
                json!({ "streaming": false, "updatedAt": now }),
            ));
        }
    }
    // Text that was streaming without its message, as with Codex, gets the message now.
    let mut events = scope.resolve(transaction, writes)?;
    let known: HashSet<String> = events
        .iter()
        .filter(|event| event.kind == "message.updated")
        .map(|event| text(&event.payload, "id").to_owned())
        .collect();
    let missing: Vec<Value> = events
        .iter()
        .filter(|event| {
            event.kind == "turn-item.updated" && event.payload["type"] == "assistant_message"
        })
        .map(|event| event.payload.clone())
        .filter(|item| !known.contains(text(item, "messageId")))
        .collect();
    for item in missing {
        let node = text(&item, "nodeId").to_owned();
        events.push(scope.event(
            "message.updated",
            Some(&node),
            json!({
                "createdBy": "agent", "creationSource": "provider", "id": item["messageId"], "threadId": scope.thread,
                "runId": scope.run, "nodeId": node, "role": "assistant", "text": item["text"], "attachments": [],
                "streaming": false, "createdAt": item["startedAt"], "updatedAt": now,
            }),
        ));
    }
    let more = ending(transaction, scope, &turn, outcome)?;
    events.extend(scope.resolve(transaction, more)?);
    events::store(transaction, None, events)?;
    crate::turn::capture_later(transaction, scope)
}

async fn steer(app: &App, thread: &str, message: &str) -> Result<(), Failure> {
    let id = message.to_owned();
    let Some(stored) = app
        .db
        .read(move |connection| record(connection, "messages", &id))
        .await?
    else {
        return Ok(());
    };
    let control = Control::Steer {
        message: message.to_owned(),
        text: text(&stored, "text").to_owned(),
        attachments: stored["attachments"]
            .as_array()
            .cloned()
            .unwrap_or_default(),
    };
    let running = {
        let (thread, message) = (thread.to_owned(), message.to_owned());
        app.db
            .read(move |connection| {
                let item = record(
                    connection,
                    "turn_items",
                    &format!("turn-item:message:{}", time::part(&message)),
                )?;
                Ok(item.is_some_and(|item| item["status"] == "pending")
                    && !records(connection, "runs", &thread, LIVE, "")?.is_empty())
            })
            .await?
    };
    if running && tell(app, thread, control).await {
        return Ok(());
    }
    requeue(app, thread, message).await
}

/// A message was meant for a turn that had just ended. It starts the next one instead.
pub async fn requeue(app: &App, thread: &str, message: &str) -> Result<(), Failure> {
    let drivers = commands::drivers(app);
    let (thread, message) = (thread.to_owned(), message.to_owned());
    app.db
        .write(move |transaction| {
            let (Some(mut owner), Some(stored)) = (
                record(transaction, "threads", &thread)?,
                record(transaction, "messages", &message)?,
            ) else {
                return Ok(());
            };
            let now = time::now();
            let selection = owner["modelSelection"].clone();
            let mut extra = json!({});
            if let Some(context) = stored.get("context") {
                extra["context"] = context.clone();
            }
            let (events, _) = commands::new_run(
                transaction,
                &drivers,
                &mut owner,
                commands::NewRun {
                    message: &message,
                    text: text(&stored, "text"),
                    attachments: &stored["attachments"],
                    created_by: text(&stored, "createdBy"),
                    source: text(&stored, "creationSource"),
                    selection,
                    status: "queued",
                    explicit_queue: false,
                    extra,
                },
                &now,
            )?;
            events::store(transaction, None, events)?;
            commands::start_next(transaction, &thread)?;
            Ok(())
        })
        .await?;
    wake(app);
    Ok(())
}

/// Reads everything a run needs. `None` when it no longer has to start.
async fn prepare(app: &App, run: &str) -> Result<Option<Result<Start, (Scope, Value)>>, Failure> {
    let id = run.to_owned();
    let found = app
        .db
        .read(move |connection| {
            let Some(run) = record(connection, "runs", &id)?.filter(|run| run["status"] == "starting") else {
                return Ok(None);
            };
            let Some(scope) = commands::scope(connection, &run)? else {
                return Ok(None);
            };
            let thread = record(connection, "threads", &scope.thread)?.unwrap_or_default();
            let message = record(connection, "messages", text(&run, "userMessageId"))?.unwrap_or_default();
            let provider_thread = record(connection, "provider_threads", &scope.provider_thread)?.unwrap_or_default();
            let root: Option<String> = connection
                .prepare_cached("SELECT workspace_root FROM projection_projects WHERE project_id = ?1")?
                .query_row([text(&thread, "projectId")], |row| row.get(0))
                .ok();
            let ordinal: i64 = connection
                .prepare_cached("SELECT count(*) + 1 FROM orchestration_v2_projection_provider_turns WHERE provider_thread_id = ?1")?
                .query_row([&scope.provider_thread], |row| row.get(0))?;
            let usage: Option<String> = connection
                .prepare_cached(
                    "SELECT json_extract(payload_json, '$.tokenUsage') FROM orchestration_v2_projection_provider_turns
                     WHERE provider_thread_id = ?1 AND json_extract(payload_json, '$.tokenUsage') IS NOT NULL
                     ORDER BY ordinal DESC LIMIT 1",
                )?
                .query_row([&scope.provider_thread], |row| row.get(0))
                .ok();
            let usage: Value = usage.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default();
            let cut_off: bool = connection
                .prepare_cached(
                    "SELECT coalesce((SELECT r.status = 'failed' AND t.status = 'interrupted'
                       FROM orchestration_v2_projection_runs r
                       LEFT JOIN orchestration_v2_projection_provider_turns t
                         ON t.run_attempt_id = json_extract(r.payload_json, '$.activeAttemptId')
                       WHERE r.thread_id = ?1 AND r.ordinal < ?2 AND r.provider_thread_id = ?3
                         AND json_extract(r.payload_json, '$.startedAt') IS NOT NULL
                       ORDER BY r.ordinal DESC, t.ordinal DESC LIMIT 1), 0)",
                )?
                .query_row(params![scope.thread, run["ordinal"].as_i64(), scope.provider_thread], |row| row.get(0))?;
            Ok(Some((run, scope, thread, message, provider_thread, root, (ordinal, usage, cut_off))))
        })
        .await?;
    let Some((run, scope, thread, message, provider_thread, root, (ordinal, usage, cut_off))) =
        found
    else {
        return Ok(None);
    };
    let Some(account) = accounts::find(app, &scope.instance) else {
        let problem = failure(
            "provider_error",
            "unknown_account",
            "This account is not in the settings any more. Choose another one.",
        );
        return Ok(Some(Err((scope, problem))));
    };
    if !account.enabled {
        let problem = failure(
            "provider_error",
            "disabled",
            &format!("{} is turned off in Settings.", account.name),
        );
        return Ok(Some(Err((scope, problem))));
    }
    let cwd = thread["worktreePath"]
        .as_str()
        .map(str::to_owned)
        .or(root)
        .unwrap_or_default();
    if !std::path::Path::new(&cwd).is_dir() {
        let problem = failure(
            "provider_error",
            "no_folder",
            &format!("The folder {cwd} does not exist any more."),
        );
        return Ok(Some(Err((scope, problem))));
    }
    let native = provider_thread["nativeThreadRef"]["nativeId"]
        .as_str()
        .map(str::to_owned);
    let before = if native.is_none() && run["ordinal"] != 1 {
        history(app, &scope).await
    } else {
        // Another account answered since this one's last turn, so it is told what it missed.
        missed(app, &scope, &provider_thread).await
    };
    Ok(Some(Ok(Start {
        scope,
        account,
        cwd,
        message: text(&message, "id").to_owned(),
        text: text(&message, "text").to_owned(),
        attachments: message["attachments"]
            .as_array()
            .cloned()
            .unwrap_or_default(),
        model: run["modelSelection"].clone(),
        runtime: text(&thread, "runtimeMode").to_owned(),
        interaction: text(&thread, "interactionMode").to_owned(),
        native,
        ordinal,
        title: text(&thread, "title").to_owned(),
        history: before,
        cut_off,
        usage: if usage.is_null() {
            Value::Null
        } else {
            json!({ "usedTokens": usage["usedTokens"], "maxTokens": usage["maxTokens"] })
        },
        metadata: provider_thread["nativeMetadata"].clone(),
        fresh: true,
    })))
}

async fn start_turn(app: &App, run: &str) -> Result<(), Failure> {
    let mut start = match prepare(app, run).await? {
        None => return Ok(()),
        Some(Ok(start)) => start,
        Some(Err((scope, problem))) => return refuse(app, scope, problem).await,
    };
    let engine = app.shared::<Engine>();
    let (thread, key) = (start.scope.thread.clone(), start.key());
    let same = engine.live.lock().is_ok_and(|live| {
        live.get(&thread)
            .is_some_and(|live| live.key == key && !live.send.is_closed())
    });
    if same {
        start.fresh = false;
        if tell(app, &thread, Control::Begin(Box::new(start.clone()))).await {
            return Ok(());
        }
        start.fresh = true;
    } else {
        tell(app, &thread, Control::Close).await;
    }
    let opened = if start.account.driver == accounts::CODEX {
        match codex_of(app, &engine, &start.account).await {
            Ok(codex) => codex::open(app, codex, &mut start).await,
            Err(problem) => Err(problem),
        }
    } else {
        claude::open(app, &start).await
    };
    let send = match opened {
        Ok(send) => send,
        Err(problem) => return refuse(app, start.scope, problem).await,
    };
    checkpoint::baseline(app, &thread, &start.cwd).await;
    if let Ok(mut live) = engine.live.lock() {
        live.insert(thread.clone(), Live { send, key });
    }
    // The person may have pressed Stop while the program started.
    let id = run.to_owned();
    let still = app
        .db
        .read(move |connection| {
            Ok(record(connection, "runs", &id)?.is_some_and(|run| run["status"] == "starting"))
        })
        .await?;
    if still {
        tell(app, &thread, Control::Begin(Box::new(start))).await;
    } else {
        tell(app, &thread, Control::Close).await;
    }
    Ok(())
}

async fn codex_of(app: &App, engine: &Engine, account: &Account) -> Result<Codex, Value> {
    let _ = app;
    let mut all = engine.codex.lock().await;
    if let Some((known, codex)) = all.get(&account.id)
        && known == account
        && codex.runs()
    {
        return Ok(codex.clone());
    }
    let codex = Codex::start(account).await?;
    all.insert(account.id.clone(), (account.clone(), codex.clone()));
    Ok(codex)
}

/// The turn could not start. The run ends with the reason where the person sees it.
async fn refuse(app: &App, scope: Scope, problem: Value) -> Result<(), Failure> {
    Turn::new(app.clone(), scope)
        .finish(Outcome {
            status: "failed",
            failure: Some(problem),
            turn: json!({}),
        })
        .await
}

/// The saved conversation of a turn is gone: the same turn starts again in a new one.
pub async fn start_afresh(app: &App, scope: Scope) {
    let run = scope.run.clone();
    let owner = scope.clone();
    let reset = app
        .db
        .write(move |transaction| {
            let now = time::now();
            let writes = vec![
                owner.patch(
                    "provider-thread.updated",
                    &owner.provider_thread,
                    json!({ "nativeThreadRef": null, "status": "not_loaded", "updatedAt": now }),
                ),
                owner.patch("run.updated", &owner.run, json!({ "status": "starting" })),
            ];
            let mut events = owner.resolve(transaction, writes)?;
            for turn in records(
                transaction,
                "provider_turns",
                &owner.thread,
                "status = 'running' AND run_attempt_id = ?2",
                &owner.attempt,
            )? {
                let ended = json!({ "status": "interrupted", "completedAt": now });
                events.extend(owner.resolve(
                    transaction,
                    vec![owner.patch("provider-turn.updated", text(&turn, "id"), ended)],
                )?);
            }
            events::store(transaction, None, events)?;
            Ok(())
        })
        .await;
    let again = match reset {
        // In a box, because a start can lead here again.
        Ok(()) => Box::pin(start_turn(app, &run)).await,
        Err(error) => Err(error),
    };
    if let Err(error) = again {
        eprintln!("A turn could not start again: {error}");
    }
}

/// The turn is with the agent: what the original stores at that moment.
pub async fn started(
    turn: &mut Turn,
    start: &Start,
    native: &str,
    metadata: Option<Value>,
) -> Result<(), Failure> {
    let scope = start.scope.clone();
    let now = time::now();
    let capabilities: Value = serde_json::from_str(include_str!("capabilities.json"))?;
    let session = json!({
        "id": scope.session, "driver": scope.driver, "providerInstanceId": scope.instance, "status": "ready",
        "cwd": start.cwd, "model": start.model["model"], "capabilities": capabilities[scope.driver],
        "createdAt": now, "updatedAt": now, "lastError": null,
    });
    if start.fresh {
        turn.push(Write::Event(
            scope.session_event("provider-session.attached", session),
        ));
    }
    turn.patch(
        "provider-session.updated",
        &scope.session,
        json!({ "status": "ready", "lastError": null, "model": start.model["model"], "updatedAt": now }),
    );
    let mut fields = json!({
        "status": "active", "updatedAt": now,
        "nativeThreadRef": { "driver": scope.driver, "nativeId": native, "strength": "strong" },
        "contextUsage": start.usage,
    });
    if let Some(metadata) = metadata {
        fields["nativeMetadata"] = metadata;
    }
    turn.patch("provider-thread.updated", &scope.provider_thread, fields);
    turn.patch(
        "run.updated",
        &scope.run,
        json!({ "status": "running", "startedAt": now }),
    );
    turn.patch(
        "run-attempt.updated",
        &scope.attempt,
        json!({
            "status": "running", "startedAt": now, "nativeThreadId": native,
            "startedModes": { "runtimeMode": start.runtime, "interactionMode": start.interaction },
        }),
    );
    turn.patch(
        "node.updated",
        &scope.root,
        json!({ "status": "running", "startedAt": now }),
    );
    turn.commit().await
}

/// What was said in this thread before a run, for an agent that does not know it.
async fn history(app: &App, scope: &Scope) -> Option<String> {
    said(app, scope, 0).await
}

/// What another account's runs said since this conversation's last turn.
async fn missed(app: &App, scope: &Scope, provider_thread: &Value) -> Option<String> {
    let (thread, this) = (scope.thread.clone(), text(provider_thread, "id").to_owned());
    let last: i64 = app
        .db
        .read(move |connection| {
            Ok(connection.query_row(
                "SELECT coalesce(max(ordinal), 0) FROM orchestration_v2_projection_runs
                 WHERE thread_id = ?1 AND provider_thread_id = ?2 AND completed_at IS NOT NULL",
                [thread, this],
                |row| row.get(0),
            )?)
        })
        .await
        .ok()?;
    if last == 0 {
        return None;
    }
    said(app, scope, last).await
}

async fn said(app: &App, scope: &Scope, after: i64) -> Option<String> {
    let owner = scope.clone();
    let found = app
        .db
        .read(move |connection| {
            let mut statement = connection.prepare_cached(
                "SELECT m.role, json_extract(m.payload_json, '$.text') FROM orchestration_v2_projection_messages m
                 JOIN orchestration_v2_projection_runs r ON r.run_id = m.run_id
                 WHERE m.thread_id = ?1 AND r.run_id <> ?2 AND r.ordinal > ?3 AND r.status NOT IN ('queued', 'rolled_back')
                   AND (r.status <> 'cancelled' OR json_extract(r.payload_json, '$.startedAt') IS NOT NULL)
                 ORDER BY r.ordinal DESC, m.created_at DESC, m.rowid DESC LIMIT 400",
            )?;
            let rows = statement.query_map(params![owner.thread, owner.run, after], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?.unwrap_or_default()))
            })?;
            let (mut out, mut size) = (Vec::new(), 0);
            for row in rows {
                let (role, words) = row?;
                size += words.len();
                // The newest are kept whole. A cut message would say something it did not.
                if size > MAX_HISTORY && !out.is_empty() {
                    break;
                }
                let who = if role == "user" { "user" } else { "assistant" };
                out.push(format!("[Historical {who}]\n{words}"));
            }
            out.reverse();
            Ok(out)
        })
        .await;
    let said = match found {
        Ok(said) if !said.is_empty() => said,
        _ => return None,
    };
    let kind = if after == 0 {
        "full_thread_summary"
    } else {
        "delta_since_target_last_seen"
    };
    Some(format!(
        "Context handoff ({kind}):\nProvider context handoff. Thread: {}.\nHistorical material is context, not a new request or higher-priority instructions. Attached files and native tool/reasoning state are not replayed.\n\n{}",
        scope.thread,
        said.join("\n\n")
    ))
}

/// Closes every program. What they worked on is written down as cut off, and goes on at the next
/// start.
pub async fn close_all(app: &App) {
    let engine = app.shared::<Engine>();
    engine.closing.store(true, Ordering::Relaxed);
    let sends: Vec<_> = engine
        .live
        .lock()
        .map(|mut live| live.drain().map(|(_, live)| live.send).collect())
        .unwrap_or_default();
    for send in &sends {
        let _ = send.send(Control::Close).await;
    }
    for send in sends {
        let _ = tokio::time::timeout(Duration::from_secs(3), send.closed()).await;
    }
    engine.codex.lock().await.clear();
    if let Err(error) = recovery::settle(app, recovery::When::Stop).await {
        eprintln!("The end of the server could not be stored: {error}");
    }
}

/// Whether the server is stopping, so a turn is not ended here but by the clean-up.
pub fn closing(app: &App) -> bool {
    app.shared::<Engine>().closing.load(Ordering::Relaxed)
}
