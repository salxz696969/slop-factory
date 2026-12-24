//! What the app asks for. A command reads the thread, decides, and stores events and its receipt
//! in one transaction. The rules and texts are those of `Orchestrator.ts`.

use super::accounts::Account;
use super::events::{self, Event, Receipt, Table, get, leave_work, list};
use super::runs::{self, text};
use super::turn::merge;
use super::{Core, fork, ids, prompt, titles};
use crate::App;
use crate::db::Failure;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::{defect, failed};
use crate::time;
use rusqlite::Transaction;
use serde_json::{Value, json};

/// What must happen outside the database once a command is stored.
pub enum Then {
    Start(String),
    Steer {
        run: String,
        message: Value,
    },
    Stop {
        run: String,
    },
    Answer {
        request: String,
        answer: Value,
    },
    /// Ends the agent of the thread. Its records say so afterwards.
    Close,
    Next,
    /// Makes the title that the command with this id asked for.
    Title(String),
    /// Tells the agent that the thread has another name.
    Renamed(String),
    CloseTerminals,
    Purge,
}

/// `Err` is a refusal with the text for the person.
type Decision = Result<Vec<Then>, String>;

struct Deciding<'a> {
    tx: &'a Transaction<'a>,
    id: &'a str,
    command: &'a Value,
    accounts: &'a [Account],
    thread: Value,
    now: String,
    events: Vec<Event>,
}

pub fn register(registry: &mut Registry) {
    registry.method(
        "orchestration.dispatchCommand",
        "orchestration:operate",
        |call| async move { dispatch(call).await },
    );
    registry.method(
        "orchestration.forceStopThread",
        "orchestration:operate",
        |call| async move {
            let thread = call.text("threadId");
            close_agent(&call.app, &thread).await;
            Ok(Ok("null".to_owned()))
        },
    );
}

fn refused(command: &Value, message: &str) -> Value {
    failed(json!({
        "_tag": "OrchestrationV2DispatchCommandError",
        "commandId": command["commandId"],
        "commandType": command["type"],
        "message": message,
        "detail": message,
    }))
}

async fn dispatch(call: Call) -> Outcome {
    let (app, mut command) = (call.app, call.payload);
    let (thread, id, kind) = (
        // A fork belongs to the thread that it makes.
        command["threadId"]
            .as_str()
            .or(command["targetThreadId"].as_str())
            .unwrap_or_default()
            .to_owned(),
        text(&command, "commandId").to_owned(),
        text(&command, "type").to_owned(),
    );
    if thread.is_empty() || id.is_empty() || !KNOWN.contains(&kind.as_str()) {
        return Ok(Err(defect(&format!(
            "The Rust server does not do this yet: {kind}."
        ))));
    }
    // Attachments are copied before the transaction, and given back when the command is refused.
    let mut files = Vec::new();
    if let Some(attachments) = command["attachments"]
        .as_array()
        .filter(|all| !all.is_empty())
    {
        let (folder, owner, attachments) = (
            app.identity.data_dir.clone(),
            thread.clone(),
            attachments.clone(),
        );
        let claimed = tokio::task::spawn_blocking(move || {
            crate::attachments::claim(&folder, &owner, &attachments)
        })
        .await?;
        match claimed {
            Ok(claimed) => {
                let before = command["attachments"].take();
                let before = before.as_array().cloned().unwrap_or_default();
                crate::attachments::follow_ids(&mut command, &before, &claimed.attachments);
                command["attachments"] = claimed.attachments.into();
                files = claimed.files;
            }
            Err(message) => return Ok(Err(refused(&command, &message))),
        }
    }
    let asked = command.clone();
    let accounts = super::accounts::all(&app.settings.get());
    let result = app
        .db
        .write(move |tx| {
            let stored = run_command(tx, &asked, &accounts)?;
            let beside = match &stored {
                Ok(_) => side_chats(tx, &asked, &accounts)?,
                Err(_) => Vec::new(),
            };
            Ok(stored.map(|(sequence, then)| (sequence, then, beside)))
        })
        .await?;
    match result {
        Ok((sequence, then, beside)) => {
            carry_out(&app, &thread, then).await;
            for (thread, then) in beside {
                carry_out(&app, &thread, then).await;
            }
            Ok(Ok(json!({ "sequence": sequence }).to_string()))
        }
        Err(message) => {
            crate::attachments::release(&files);
            Ok(Err(refused(&command, &message)))
        }
    }
}

/// Side chats are deleted, archived and brought back with the thread they stand beside.
fn side_chats(
    tx: &Transaction,
    command: &Value,
    accounts: &[Account],
) -> Result<Vec<(String, Vec<Then>)>, Failure> {
    let kind = text(command, "type");
    let state = match kind {
        "thread.delete" => "deleted_at IS NULL",
        "thread.archive" => "deleted_at IS NULL AND archived_at IS NULL",
        "thread.unarchive" => "deleted_at IS NULL AND archived_at IS NOT NULL",
        _ => return Ok(Vec::new()),
    };
    let mut statement = tx.prepare(&format!(
        "SELECT thread_id FROM orchestration_v2_projection_threads WHERE {state}
           AND json_extract(payload_json, '$.lineage.sideChat') = 1
           AND json_extract(payload_json, '$.lineage.parentThreadId') = ?1"
    ))?;
    let beside = statement
        .query_map([text(command, "threadId")], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    let mut out = Vec::new();
    for thread in beside {
        let id = format!("{}:side-chat:{thread}", text(command, "commandId"));
        let command = json!({ "type": kind, "commandId": id, "threadId": thread });
        if let Ok((_, then)) = run_command(tx, &command, accounts)? {
            out.push((thread, then));
        }
    }
    Ok(out)
}

type Stored = Result<(i64, Vec<Then>), String>;

/// Decides one command and stores what follows. A command that was stored before gives the same
/// answer again and does nothing.
pub fn run_command(
    tx: &Transaction,
    command: &Value,
    accounts: &[Account],
) -> Result<Stored, Failure> {
    let (id, kind) = (text(command, "commandId"), text(command, "type"));
    let thread_id = text(command, "threadId");
    match events::receipt(tx, id)? {
        Some(Receipt::Accepted(sequence)) => return Ok(Ok((sequence, Vec::new()))),
        Some(Receipt::Rejected(message)) => return Ok(Err(message)),
        None => {}
    }
    if matches!(kind, "thread.fork" | "thread.merge_back") {
        return fork::run(tx, command);
    }
    let Some(thread) = get(tx, Table::Threads, thread_id)? else {
        return Ok(Err(format!(
            "No orchestration projection exists for thread {thread_id}."
        )));
    };
    let mut deciding = Deciding {
        tx,
        id,
        command,
        accounts,
        thread,
        now: time::now(),
        events: Vec::new(),
    };
    let decision = deciding.decide(kind)?;
    let of = ("thread", thread_id);
    Ok(match decision {
        Ok(then) => {
            let sequence = events::append(tx, thread_id, Some(id), deciding.events)?;
            events::write_receipt(tx, (id, kind), of, Ok(sequence))?;
            let sequence = match sequence {
                0 => crate::thread::snapshot_sequence(tx)?,
                sequence => sequence,
            };
            Ok((sequence, then))
        }
        Err(message) => {
            events::write_receipt(tx, (id, kind), of, Err(&message))?;
            Err(message)
        }
    })
}

/// Does what a stored command leads to.
pub async fn carry_out(app: &App, thread: &str, then: Vec<Then>) {
    for then in then {
        match then {
            Then::Start(run) => runs::start(app, thread, &run),
            Then::Next => {
                if let Err(error) = runs::next(app, thread).await {
                    eprintln!("the next message could not start: {error}");
                }
            }
            Then::Title(command) => titles::make(app, thread, &command),
            Then::Renamed(title) => {
                let (app, thread) = (app.clone(), thread.to_owned());
                tokio::spawn(async move { tell_title(&app, &thread, &title).await });
            }
            Then::Close => {
                let (app, thread) = (app.clone(), thread.to_owned());
                tokio::spawn(async move { close_agent(&app, &thread).await });
            }
            Then::Purge => {
                let (app, thread) = (app.clone(), thread.to_owned());
                tokio::spawn(async move {
                    close_agent(&app, &thread).await;
                    app.shared::<Core>().forget(&thread);
                    let id = thread.clone();
                    if let Err(error) = app.db.write(move |tx| purge_unless_shown(tx, &id)).await {
                        eprintln!("a deleted thread could not be emptied: {error}");
                    }
                });
            }
            Then::CloseTerminals => {
                let terminals = app.shared::<crate::terminal::Terminals>();
                let thread = thread.to_owned();
                tokio::task::spawn_blocking(move || terminals.close_on_settle(&thread));
            }
            Then::Steer { run, message } => {
                let (app, thread) = (app.clone(), thread.to_owned());
                tokio::spawn(async move {
                    if let Err(error) = steer(&app, &thread, &run, &message).await {
                        eprintln!("a message could not reach a running agent: {error}");
                    }
                });
            }
            Then::Stop { run } => {
                let (app, thread) = (app.clone(), thread.to_owned());
                tokio::spawn(async move { stop(&app, &thread, &run).await });
            }
            Then::Answer { request, answer } => {
                let (app, thread) = (app.clone(), thread.to_owned());
                tokio::spawn(async move {
                    let slot = app.shared::<Core>().slot(&thread);
                    let agent = slot.lock().await.clone();
                    if let Some(agent) = agent {
                        agent.answer(&request, &answer).await;
                    }
                });
            }
        }
    }
}

/// The agent's own list of conversations shows the same name.
pub async fn tell_title(app: &App, thread: &str, title: &str) {
    let slot = app.shared::<Core>().slot(thread);
    let agent = slot.lock().await.clone();
    if let Some(agent) = agent {
        agent.rename(title).await;
    }
}

async fn steer(app: &App, thread: &str, run: &str, message: &Value) -> Result<(), Failure> {
    let slot = app.shared::<Core>().slot(thread);
    let agent = slot.lock().await.clone();
    if let Some(agent) = agent
        && agent.steer(app, message).await?
    {
        return Ok(());
    }
    // The turn ended just before, so the message gets a run of its own.
    let (thread_id, run, message) = (thread.to_owned(), run.to_owned(), message.clone());
    app.db
        .write(move |tx| {
            let Some(run) = get(tx, Table::Runs, &run)? else {
                return Ok(());
            };
            let runs = list(tx, Table::Runs, &thread_id, "")?;
            let queued = runs.iter().filter(|run| run["status"] == "queued").count() as i64;
            let last = runs
                .iter()
                .filter_map(|run| run["ordinal"].as_i64())
                .max()
                .unwrap_or(0);
            let now = time::now();
            let new = NewRun {
                thread: &thread_id,
                ordinal: last + 1,
                selection: &run["modelSelection"],
                instance: text(&run, "providerInstanceId"),
                conversation: text(&run, "providerThreadId"),
                message: text(&message, "id"),
                status: "queued",
                queue_position: Some(-queued - 1),
                now: &now,
            };
            let (mut events, id, name) = new.events(tx, "")?;
            let mut message = message;
            merge(
                &mut message,
                &json!({ "runId": id, "nodeId": format!("node:run:{name}"), "updatedAt": now }),
            );
            let meta = events[0].meta.clone();
            events.push(Event::new("message.updated", message, meta));
            events::append(tx, &thread_id, None, events).map(|_| ())
        })
        .await?;
    runs::next(app, thread).await
}

async fn stop(app: &App, thread: &str, run: &str) {
    let slot = app.shared::<Core>().slot(thread);
    let agent = slot.lock().await.clone();
    if let Some(agent) = agent {
        agent.stop(app).await;
    }
    // An agent that is not there, or that does not answer, must not leave the run open for ever.
    if let Err(error) = super::recovery::end_run(app, thread, run, "interrupted").await {
        eprintln!("a stopped run could not be closed: {error}");
    }
}

/// Ends the agent of a thread and says so in the thread.
async fn close_agent(app: &App, thread: &str) {
    let slot = app.shared::<Core>().slot(thread);
    // Held until it is written down, so a new agent cannot start in between.
    let mut agent = slot.lock().await;
    if let Some(agent) = agent.take() {
        agent.close().await;
    }
    closed(app, thread).await;
}

/// Writes down that a thread has no agent any more.
pub async fn closed(app: &App, thread: &str) {
    let id = thread.to_owned();
    let stored = app
        .db
        .write(move |tx| {
            let mut events = Vec::new();
            let mut statement = tx.prepare(
                "SELECT s.payload_json FROM orchestration_v2_projection_provider_sessions s
                 WHERE s.thread_id = ?1 AND s.status <> 'stopped'",
            )?;
            let sessions: Vec<String> = statement
                .query_map([&id], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            for session in sessions {
                let mut session: Value = serde_json::from_str(&session)?;
                // The one program of all Codex threads goes on for the others.
                let shared = text(&session, "id").ends_with(":shared");
                let now = time::now();
                let meta = json!({ "driver": session["driver"], "providerInstanceId": session["providerInstanceId"] });
                let detached = json!({ "providerSessionId": session["id"], "detachedAt": now });
                if !shared {
                    merge(&mut session, &json!({ "status": "stopped", "updatedAt": now }));
                    if let Some(session) = session.as_object_mut() {
                        session.remove("startupPhase");
                    }
                    events.push(Event::new("provider-session.updated", session, meta.clone()));
                }
                events.push(Event::new("provider-session.detached", detached, meta));
            }
            events::append(tx, &id, None, events).map(|_| ())
        })
        .await;
    if let Err(error) = stored {
        eprintln!("the end of an agent could not be stored: {error}");
    }
}

/// A fork shows what was said in its source, so that stays as long as one is there.
fn purge_unless_shown(tx: &Transaction, thread: &str) -> Result<(), Failure> {
    let mut next = Some(thread.to_owned());
    while let Some(thread) = next {
        if fork::has_live_forks(tx, &thread)? {
            return Ok(());
        }
        next = fork::left_behind(tx, &thread)?;
        purge(tx, &thread)?;
    }
    Ok(())
}

/// Removes what was said in a deleted thread. Its entry stays, without its title.
fn purge(tx: &Transaction, thread: &str) -> Result<(), Failure> {
    for table in [
        "messages",
        "turn_items",
        "nodes",
        "runs",
        "run_attempts",
        "provider_turns",
        "runtime_requests",
        "plans",
        "checkpoints",
        "checkpoint_scopes",
        "subagents",
        "context_handoffs",
    ] {
        tx.execute(
            &format!("DELETE FROM orchestration_v2_projection_{table} WHERE thread_id = ?1"),
            [thread],
        )?;
    }
    tx.execute(
        "DELETE FROM orchestration_v2_turn_item_positions WHERE thread_id = ?1",
        [thread],
    )?;
    tx.execute(
        "DELETE FROM orchestration_events WHERE stream_id = ?1 AND aggregate_kind = 'thread'
           AND event_type NOT IN ('thread.created', 'thread.deleted')",
        [thread],
    )?;
    tx.execute(
        "UPDATE orchestration_events SET payload_json = json_set(payload_json, '$.title', 'Deleted thread')
         WHERE stream_id = ?1 AND aggregate_kind = 'thread'",
        [thread],
    )?;
    if let Some(mut payload) = get(tx, Table::Threads, thread)? {
        merge(
            &mut payload,
            &json!({ "title": "Deleted thread", "updatedAt": time::now() }),
        );
        let meta = json!({ "providerInstanceId": payload["providerInstanceId"] });
        events::append(
            tx,
            thread,
            None,
            vec![Event::new("thread.deleted", payload, meta)],
        )?;
    }
    Ok(())
}

/// A run that does not exist yet.
pub struct NewRun<'a> {
    pub thread: &'a str,
    pub ordinal: i64,
    pub selection: &'a Value,
    pub instance: &'a str,
    pub conversation: &'a str,
    pub message: &'a str,
    pub status: &'a str,
    pub queue_position: Option<i64>,
    pub now: &'a str,
}

impl NewRun<'_> {
    /// Its records, its id and the short name that its other ids share. The run comes first.
    pub fn events(
        &self,
        tx: &Transaction,
        cwd: &str,
    ) -> Result<(Vec<Event>, String, String), Failure> {
        let (id, name) = (ids::run(self.thread, self.ordinal), ids::short());
        let (node, attempt) = (format!("node:run:{name}"), format!("run-attempt:{name}:1"));
        let scope = crate::extra::checkpoints::service::scope_id(self.thread);
        let cwd = if cwd.is_empty() {
            use rusqlite::OptionalExtension;
            tx.query_row(
                "SELECT json_extract(payload_json, '$.cwd')
                 FROM orchestration_v2_projection_checkpoint_scopes WHERE scope_id = ?1",
                [&scope],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten()
        } else {
            Some(cwd.to_owned())
        };
        let meta = json!({ "providerInstanceId": self.instance, "runId": id, "nodeId": node });
        let mut out = vec![
            Event::new(
                "run.created",
                json!({
                    "id": id, "threadId": self.thread, "ordinal": self.ordinal,
                    "providerInstanceId": self.instance, "modelSelection": self.selection,
                    "providerThreadId": self.conversation, "userMessageId": self.message,
                    "rootNodeId": node, "activeAttemptId": attempt, "status": self.status,
                    "queuePosition": self.queue_position, "requestedAt": self.now, "startedAt": null,
                    "completedAt": null, "checkpointId": null, "contextHandoffId": null,
                }),
                meta.clone(),
            ),
            Event::new(
                "run-attempt.created",
                json!({
                    "id": attempt, "runId": id, "attemptOrdinal": 1, "rootNodeId": node,
                    "providerInstanceId": self.instance, "providerThreadId": self.conversation,
                    "providerTurnId": null, "reason": "initial", "status": "pending",
                    "startedAt": null, "completedAt": null,
                }),
                meta.clone(),
            ),
            Event::new(
                "node.updated",
                json!({
                    "id": node, "threadId": self.thread, "runId": id, "parentNodeId": null,
                    "rootNodeId": node, "kind": "root_turn", "status": "pending", "countsForRun": true,
                    "providerThreadId": self.conversation, "providerTurnId": null, "nativeItemRef": null,
                    "runtimeRequestId": null, "checkpointScopeId": scope, "startedAt": null,
                    "completedAt": null,
                }),
                meta.clone(),
            ),
        ];
        if let Some(cwd) = cwd {
            out.push(Event::new(
                "checkpoint-scope.created",
                json!({
                    "id": scope, "threadId": self.thread, "runId": id, "nodeId": node,
                    "parentScopeId": null, "providerThreadId": self.conversation, "kind": "root_run",
                    "cwd": cwd, "ordinalWithinParent": 0, "advancesAppRunCount": true,
                    "createdAt": self.now,
                }),
                meta,
            ));
        }
        Ok((out, id, name))
    }
}

/// The row of a person's message in the timeline.
pub fn message_row(
    message: &Value,
    run: &Value,
    intent: &str,
    status: &str,
    turn: Option<&str>,
) -> Value {
    let now = time::now();
    let mut row = json!({
        "id": ids::message_item(text(message, "id")),
        "threadId": message["threadId"],
        "runId": run["id"],
        "nodeId": run["rootNodeId"],
        "providerThreadId": run["providerThreadId"],
        "providerTurnId": turn,
        "nativeItemRef": null,
        "parentItemId": null,
        "ordinal": 0,
        "status": status,
        "title": null,
        "startedAt": now,
        "completedAt": (status == "completed").then_some(&now),
        "updatedAt": now,
        "type": "user_message",
        "messageId": message["id"],
        "inputIntent": intent,
        "text": message["text"],
        "attachments": message["attachments"],
        "createdBy": message["createdBy"],
        "creationSource": message["creationSource"],
    });
    if let Some(context) = message.get("context") {
        row["context"] = context.clone();
    }
    row
}

/// A new conversation with an agent, before the agent knows about it.
pub fn new_conversation(
    thread: &str,
    instance: &str,
    driver: &str,
    ordinal: i64,
    now: &str,
) -> Value {
    let session = if driver == "codex" {
        format!(
            "provider-session:provider-instance:{}:shared",
            ids::part(instance)
        )
    } else {
        format!(
            "provider-session:provider-instance:{}:thread:{}:{}",
            ids::part(instance),
            ids::part(thread),
            time::uuid()
        )
    };
    json!({
        "id": format!("provider-thread:{}", ids::short()),
        "driver": driver, "providerInstanceId": instance, "providerSessionId": session,
        "appThreadId": thread, "ownerNodeId": null, "nativeThreadRef": null,
        "nativeConversationHeadRef": null, "status": "not_loaded", "firstRunOrdinal": ordinal,
        "lastRunOrdinal": ordinal, "handoffIds": [], "forkedFrom": null,
        "createdAt": now, "updatedAt": now,
    })
}

const KNOWN: [&str; 33] = [
    "thread.fork",
    "thread.merge_back",
    "thread.user-input.dismiss",
    "thread.stop",
    "thread.archive",
    "thread.unarchive",
    "thread.delete",
    "thread.settle",
    "thread.auto-settle",
    "thread.unsettle",
    "thread.snooze",
    "thread.unsnooze",
    "thread.auto-settle.set",
    "thread.pin",
    "thread.unpin",
    "thread.pin.reorder",
    "thread.active.reorder",
    "thread.visit",
    "thread.mark-unread",
    "thread.metadata.update",
    "thread.runtime-mode.set",
    "thread.interaction-mode.set",
    "thread.model-selection.set",
    "provider-session.detach",
    "message.dispatch",
    "run.interrupt",
    "queued-message.promote-to-steer",
    "queue.resume",
    "queued-run.start",
    "queued-run.reorder",
    "queued-run.cancel",
    "queued-run.edit",
    "runtime-request.respond",
];

impl Deciding<'_> {
    fn asked(&self, name: &str) -> &Value {
        &self.command[name]
    }

    fn name(&self) -> String {
        text(&self.thread, "id").to_owned()
    }

    fn is(&self, name: &str) -> bool {
        !self.thread[name].is_null()
    }

    /// An event of the thread itself, with these fields changed. `touch` moves it up in the list.
    fn change(&mut self, kind: &'static str, fields: &Value, touch: bool) {
        merge(&mut self.thread, fields);
        if touch {
            self.thread["updatedAt"] = json!(self.now);
        }
        let meta = json!({ "providerInstanceId": self.thread["providerInstanceId"] });
        self.events
            .push(Event::new(kind, self.thread.clone(), meta));
    }

    fn runs(&self, rest: &str) -> Result<Vec<Value>, Failure> {
        list(self.tx, Table::Runs, text(&self.thread, "id"), rest)
    }

    fn active_run(&self) -> Result<Option<Value>, Failure> {
        Ok(self
            .runs("AND status IN ('preparing', 'starting', 'running', 'waiting') ORDER BY ordinal DESC LIMIT 1")?
            .pop())
    }

    fn queued(&self) -> Result<Vec<Value>, Failure> {
        let mut runs = self.runs("AND status = 'queued'")?;
        runs.sort_by_key(|run| run["queuePosition"].as_i64());
        Ok(runs)
    }

    fn run_event(&mut self, run: Value) {
        let meta = json!({ "providerInstanceId": run["providerInstanceId"], "runId": run["id"], "nodeId": run["rootNodeId"] });
        self.events.push(Event::new("run.updated", run, meta));
    }

    fn close_agent(&mut self, reason: &str, then: &mut Vec<Then>) -> Result<(), Failure> {
        let mut statement = self.tx.prepare_cached(
            "SELECT s.payload_json FROM orchestration_v2_projection_provider_session_bindings b
             JOIN orchestration_v2_projection_provider_sessions s USING (provider_session_id)
             WHERE b.thread_id = ?1",
        )?;
        let sessions: Vec<String> = statement
            .query_map([text(&self.thread, "id")], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for session in &sessions {
            let session: Value = serde_json::from_str(session)?;
            self.events.push(Event::new(
                "provider-session.detached",
                json!({ "providerSessionId": session["id"], "detachedAt": self.now, "reason": reason }),
                json!({ "driver": session["driver"], "providerInstanceId": session["providerInstanceId"] }),
            ));
        }
        if !sessions.is_empty() {
            then.push(Then::Close);
        }
        Ok(())
    }

    fn decide(&mut self, kind: &str) -> Result<Decision, Failure> {
        let id = self.name();
        let mut then = Vec::new();
        if self.is("archivedAt")
            && matches!(
                kind,
                "message.dispatch"
                    | "thread.settle"
                    | "thread.snooze"
                    | "thread.pin"
                    | "queue.resume"
                    | "queued-run.start"
            )
        {
            return Ok(Err(format!("Thread {id} is archived.")));
        }
        if self.is("deletedAt") && kind != "thread.delete" {
            return Ok(Err(format!("Thread {id} is deleted.")));
        }
        let now = json!(self.now);
        match kind {
            "message.dispatch" => return self.message(),
            "thread.stop" => return self.stop(None, "Stopped by user", true),
            "run.interrupt" => {
                let run = self.asked("runId").as_str().unwrap_or_default().to_owned();
                let reason = self
                    .asked("reason")
                    .as_str()
                    .unwrap_or("Stopped by user")
                    .to_owned();
                let hold = *self.asked("holdQueue") == true;
                return self.stop(Some(&run), &reason, hold);
            }
            "runtime-request.respond" | "thread.user-input.dismiss" => return self.respond(),
            kind if kind.starts_with("queue") => return self.queue(kind),
            "thread.archive" => {
                if self.is("archivedAt") {
                    return Ok(Err(format!("Thread {id} is already archived.")));
                }
                self.change(
                    "thread.archived",
                    &json!({ "archivedAt": now, "guestShare": null, "titleRegeneration": null }),
                    true,
                );
                then.extend([Then::CloseTerminals, Then::Close]);
            }
            "thread.unarchive" => {
                if !self.is("archivedAt") {
                    return Ok(Err(format!("Thread {id} is not archived.")));
                }
                self.change("thread.unarchived", &json!({ "archivedAt": null }), true);
                then.push(Then::Next);
            }
            "thread.delete" => {
                if self.is("deletedAt")
                    || (*self.asked("onlyIfUnused") == true && !self.runs("LIMIT 1")?.is_empty())
                {
                    return Ok(Ok(then));
                }
                self.change(
                    "thread.deleted",
                    &json!({ "deletedAt": now, "titleRegeneration": null }),
                    true,
                );
                then.extend([Then::CloseTerminals, Then::Purge]);
            }
            "thread.settle" | "thread.auto-settle" => {
                if let Some(run) = self.active_run()? {
                    let _ = run;
                    return Ok(Err(format!(
                        "Thread {id} is still working and cannot be settled."
                    )));
                }
                if self.thread["settledOverride"] != "settled" {
                    let before = self.thread["unsettledAt"].clone();
                    let at = self.asked("settledAt").as_str().map_or(now, |at| json!(at));
                    self.change(
                        "thread.settled",
                        &json!({
                            "settledOverride": "settled", "settledAt": at, "unsettledAt": before,
                            "activeOrderKey": null, "activeOrderAt": null,
                        }),
                        true,
                    );
                    self.close_agent("Thread settled.", &mut then)?;
                    then.push(Then::CloseTerminals);
                }
            }
            "thread.unsettle" => {
                let at = match self.asked("restoreUnsettledAt") {
                    Value::Null if self.command.get("restoreUnsettledAt").is_none() => now,
                    at => at.clone(),
                };
                self.change(
                    "thread.unsettled",
                    &json!({ "settledOverride": "active", "settledAt": null, "unsettledAt": at }),
                    true,
                );
            }
            "thread.snooze" => {
                let until = self.asked("snoozedUntil").clone();
                self.change(
                    "thread.snoozed",
                    &json!({ "snoozedUntil": until, "snoozedAt": now, "limitRecovery": null }),
                    true,
                );
            }
            "thread.unsnooze" => {
                if self.is("snoozedUntil") {
                    self.change(
                        "thread.unsnoozed",
                        &json!({ "snoozedUntil": null, "snoozedAt": null, "lastSnoozeWakeAt": now }),
                        true,
                    );
                }
            }
            "thread.auto-settle.set" => {
                let at = if *self.asked("enabled") == true {
                    Value::Null
                } else {
                    now
                };
                self.change(
                    "thread.auto-settle-set",
                    &json!({ "autoSettleDisabledAt": at }),
                    true,
                );
            }
            "thread.pin" => {
                let mut fields = json!({ "pinnedAt": now });
                if let Some(key) = self.command.get("orderKey") {
                    fields["pinOrderKey"] = key.clone();
                }
                self.change("thread.pinned", &fields, true);
            }
            "thread.unpin" => {
                self.change(
                    "thread.unpinned",
                    &json!({ "pinnedAt": null, "pinOrderKey": null }),
                    true,
                );
            }
            "thread.pin.reorder" => {
                if !self.is("pinnedAt") {
                    return Ok(Err(format!(
                        "Thread {id} is not pinned and cannot be reordered."
                    )));
                }
                let key = self.asked("orderKey").clone();
                self.change("thread.pin-reordered", &json!({ "pinOrderKey": key }), true);
            }
            "thread.active.reorder" => {
                if self.thread["settledOverride"] == "settled"
                    || self.is("archivedAt")
                    || self.is("snoozedUntil")
                {
                    return Ok(Err(format!(
                        "Thread {id} is not active and cannot be reordered."
                    )));
                }
                let key = self.asked("orderKey").clone();
                self.change(
                    "thread.active-reordered",
                    &json!({ "activeOrderKey": key, "activeOrderAt": now }),
                    true,
                );
            }
            "thread.visit" => self.visit(),
            "thread.mark-unread" => {
                // Just before the last answer, so that the thread shows as unread again.
                let last =
                    self.runs("AND completed_at IS NOT NULL ORDER BY completed_at DESC LIMIT 1")?;
                let at = last
                    .first()
                    .and_then(|run| run["completedAt"].as_str())
                    .and_then(time::millis)
                    .map_or(Value::Null, |ms| json!(time::iso(ms - 1)));
                self.change(
                    "thread.marked-unread",
                    &json!({ "lastVisitedAt": at }),
                    false,
                );
            }
            "thread.metadata.update" => return self.metadata(),
            "thread.runtime-mode.set" => {
                let mode = self.asked("runtimeMode").clone();
                if self.thread["runtimeMode"] != mode {
                    self.change(
                        "thread.runtime-mode-updated",
                        &json!({ "runtimeMode": mode }),
                        true,
                    );
                }
            }
            "thread.interaction-mode.set" => {
                let mode = self.asked("interactionMode").clone();
                if self.thread["interactionMode"] != mode {
                    self.change(
                        "thread.interaction-mode-updated",
                        &json!({ "interactionMode": mode }),
                        true,
                    );
                }
            }
            "thread.model-selection.set" => {
                let selection = self.asked("modelSelection").clone();
                self.select(&selection);
            }
            "provider-session.detach" => {
                self.close_agent("client-requested", &mut then)?;
            }
            _ => return Ok(Err("The Rust server does not do this yet.".to_owned())),
        }
        Ok(Ok(then))
    }

    /// Chooses a model for what comes next. Another account is another agent.
    fn select(&mut self, selection: &Value) {
        if !selection.is_object() || self.thread["modelSelection"] == *selection {
            return;
        }
        let fields =
            json!({ "modelSelection": selection, "providerInstanceId": selection["instanceId"] });
        let kind = if self.thread["providerInstanceId"] == selection["instanceId"] {
            "thread.model-selection-updated"
        } else {
            "thread.provider-switched"
        };
        self.change(kind, &fields, true);
    }

    fn visit(&mut self) {
        let at = self
            .asked("visitedAt")
            .as_str()
            .unwrap_or(&self.now)
            .to_owned();
        let known = self.thread["lastVisitedAt"].as_str().unwrap_or_default();
        let mut payload = json!({ "lastVisitedAt": known.max(at.as_str()) });
        if *self.asked("opened") == true {
            let query = self.asked("searchQuery").as_str();
            let ms = time::millis(&at).unwrap_or_else(time::now_ms);
            payload["opens"] = opened(&self.thread["opens"], ms, query);
        } else if self.thread["lastVisitedAt"] == payload["lastVisitedAt"] {
            return;
        }
        let meta = json!({ "providerInstanceId": self.thread["providerInstanceId"] });
        self.events
            .push(Event::new("thread.visit-recorded", payload, meta));
    }

    fn metadata(&mut self) -> Result<Decision, Failure> {
        let mut fields = json!({});
        let mut then = Vec::new();
        if let Some(title) = self.command.get("title") {
            let title = title.as_str().unwrap_or_default().trim();
            if title.is_empty() {
                return Ok(Err("Expected a non-blank string.".to_owned()));
            }
            merge(
                &mut fields,
                &json!({ "title": title, "titleRenamed": true }),
            );
            if self.is("titleRegeneration") {
                fields["titleRegeneration"] = Value::Null;
            }
            then.push(Then::Renamed(title.to_owned()));
        }
        for name in ["branch", "worktreePath", "limitRecovery"] {
            if let Some(value) = self.command.get(name) {
                fields[name] = value.clone();
            }
        }
        if *self.asked("regenerateTitle") == true {
            fields["titleRegeneration"] = titles::wanted(self.id, &self.now);
            let kind = json!({ "type": "regenerate" });
            titles::ask(
                self.tx,
                self.command["threadId"].as_str().unwrap_or_default(),
                self.id,
                &kind,
            )?;
            then.push(Then::Title(self.id.to_owned()));
        }
        if self.command.get("linkedPullRequest").is_some() {
            return Ok(Err(
                "The Rust server cannot link pull requests yet.".to_owned()
            ));
        }
        if fields.as_object().is_some_and(|fields| !fields.is_empty()) {
            self.change("thread.metadata-updated", &fields, true);
        }
        Ok(Ok(then))
    }

    fn message(&mut self) -> Result<Decision, Failure> {
        let id = self.name();
        let command = self.command;
        if text(command, "text").trim().is_empty()
            && command["attachments"].as_array().is_none_or(Vec::is_empty)
            && command["manualContinuationOfRunId"].is_null()
        {
            return Ok(Err("The message is empty.".to_owned()));
        }
        for unsupported in ["guestMessageId", "outputSchema"] {
            if !command[unsupported].is_null() {
                return Ok(Err("The Rust server does not do this yet.".to_owned()));
            }
        }
        let active = self.active_run()?;
        let mut queued = self.queued()?;
        let selection = match &command["modelSelection"] {
            Value::Null => self.thread["modelSelection"].clone(),
            selection => selection.clone(),
        };
        let mode = text(&command["dispatchMode"], "type");
        let intent = command["deliveryIntent"].as_str().unwrap_or_default();
        let same_agent = active
            .as_ref()
            .is_some_and(|run| run["providerInstanceId"] == selection["instanceId"]);
        let runs_now = active
            .as_ref()
            .is_some_and(|run| run["status"] == "running");
        let restart = active.is_some() && (mode == "restart_active" || intent == "restart");
        let steers = mode == "steer_active" || matches!(intent, "auto" | "steer");
        let mut then = Vec::new();
        let mut message = json!({
            "id": command["messageId"], "threadId": id, "role": "user",
            "text": command["text"], "attachments": command["attachments"], "streaming": false,
            "createdBy": command["createdBy"].as_str().unwrap_or("user"),
            "creationSource": command["creationSource"].as_str().unwrap_or("web"),
            "createdAt": self.now, "updatedAt": self.now,
        });
        if !command["manualContinuationOfRunId"].is_null() {
            message["text"] = json!("Continue where you left off.");
        }
        if let Some(context) = command.get("context") {
            message["context"] = context.clone();
        }
        if let (Some(run), true, true, false, true) = (
            &active,
            runs_now,
            same_agent,
            restart,
            steers && mode != "queue_after_active",
        ) {
            merge(
                &mut message,
                &json!({ "runId": run["id"], "nodeId": run["rootNodeId"] }),
            );
            let turn = self.provider_turn(run)?;
            let row = message_row(&message, run, "steer", "pending", turn.as_deref());
            let meta = json!({ "providerInstanceId": run["providerInstanceId"], "runId": run["id"], "nodeId": run["rootNodeId"] });
            self.events
                .push(Event::new("message.updated", message.clone(), meta.clone()));
            self.events.push(Event::new("turn-item.updated", row, meta));
            then.push(Then::Steer {
                run: text(run, "id").to_owned(),
                message,
            });
            return Ok(Ok(then));
        }
        let waits = active.is_some() || (mode == "queue_after_active" && !queued.is_empty());
        if self.thread["settledOverride"] == "settled" {
            self.change(
                "thread.unsettled",
                &json!({ "settledOverride": null, "settledAt": null, "unsettledAt": self.now.clone() }),
                true,
            );
        }
        if self.is("snoozedUntil") {
            self.change(
                "thread.unsnoozed",
                &json!({ "snoozedUntil": null, "snoozedAt": null, "lastSnoozeWakeAt": self.now.clone() }),
                true,
            );
        }
        if !waits {
            self.select(&selection);
            // A person who writes again wants the rest to go on as well.
            for mut run in queued.drain(..) {
                if run["queueHeld"] == true {
                    run["queueHeld"] = json!(false);
                    self.run_event(run);
                }
            }
        }
        let last = self
            .runs("ORDER BY ordinal DESC LIMIT 1")?
            .first()
            .and_then(|run| run["ordinal"].as_i64())
            .unwrap_or(0);
        let ordinal = last + 1;
        let conversation = match self.conversation(&selection, ordinal, waits)? {
            Ok(conversation) => conversation,
            Err(message) => return Ok(Err(message)),
        };
        let position = if restart {
            let first = queued.first().and_then(|run| run["queuePosition"].as_i64());
            first.map_or(1, |first| first - 1)
        } else {
            queued
                .iter()
                .filter_map(|run| run["queuePosition"].as_i64())
                .max()
                .unwrap_or(0)
                + 1
        };
        let new = NewRun {
            thread: &id,
            ordinal,
            selection: &selection,
            instance: text(&selection, "instanceId"),
            conversation: &conversation,
            message: text(command, "messageId"),
            status: if waits { "queued" } else { "starting" },
            queue_position: waits.then_some(position),
            now: &self.now.clone(),
        };
        let cwd = self.folder()?;
        let (mut events, run_id, name) = new.events(self.tx, &cwd)?;
        if waits && mode == "queue_after_active" {
            events[0].payload["explicitQueue"] = json!(true);
        }
        let run = events[0].payload.clone();
        let meta = events[0].meta.clone();
        self.events.append(&mut events);
        merge(
            &mut message,
            &json!({ "runId": run_id, "nodeId": format!("node:run:{name}") }),
        );
        self.events
            .push(Event::new("message.updated", message.clone(), meta.clone()));
        if waits {
            if restart {
                match self.stop(None, "Stopped to send a new message", false)? {
                    Ok(mut more) => then.append(&mut more),
                    Err(message) => return Ok(Err(message)),
                }
            }
        } else {
            let row = message_row(&message, &run, "turn_start", "completed", None);
            self.events.push(Event::new("turn-item.updated", row, meta));
            leave_work(self.tx, &id, self.id, "provider-turn.start", &run_id, &[])?;
            then.push(Then::Start(run_id));
        }
        Ok(Ok(then))
    }

    fn folder(&self) -> Result<String, Failure> {
        if let Some(path) = self.thread["worktreePath"].as_str() {
            return Ok(path.to_owned());
        }
        Ok(self.tx.query_row(
            "SELECT workspace_root FROM projection_projects WHERE project_id = ?1",
            [text(&self.thread, "projectId")],
            |row| row.get(0),
        )?)
    }

    /// The turn an agent has open for a run.
    fn provider_turn(&self, run: &Value) -> Result<Option<String>, Failure> {
        use rusqlite::OptionalExtension;
        Ok(self
            .tx
            .prepare_cached(
                "SELECT provider_turn_id FROM orchestration_v2_projection_provider_turns
                 WHERE thread_id = ?1 AND run_attempt_id = ?2 ORDER BY ordinal DESC LIMIT 1",
            )?
            .query_row(
                [text(run, "threadId"), text(run, "activeAttemptId")],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The conversation a new run goes on with, or a new one when the thread has none with this
    /// account. A queued run does not touch it yet.
    fn conversation(
        &mut self,
        selection: &Value,
        ordinal: i64,
        waits: bool,
    ) -> Result<Result<String, String>, Failure> {
        let id = self.name();
        let instance = text(selection, "instanceId");
        let mut known = list(
            self.tx,
            Table::ProviderThreads,
            &id,
            "AND owner_node_id IS NULL ORDER BY coalesce(last_run_ordinal, 0) DESC",
        )?;
        known.retain(|conversation| conversation["providerInstanceId"] == instance);
        let meta = |conversation: &Value| json!({ "driver": conversation["driver"], "providerInstanceId": instance });
        if let Some(mut conversation) = known.into_iter().next() {
            let name = text(&conversation, "id").to_owned();
            if !waits {
                merge(
                    &mut conversation,
                    &json!({ "lastRunOrdinal": ordinal, "updatedAt": self.now }),
                );
                let meta = meta(&conversation);
                self.events
                    .push(Event::new("provider-thread.updated", conversation, meta));
            }
            return Ok(Ok(name));
        }
        let Some(driver) = super::accounts::driver_of(self.accounts, instance) else {
            return Ok(Err(format!(
                "The Rust server cannot run {instance} yet, only Claude and Codex."
            )));
        };
        let conversation = new_conversation(&id, instance, driver, ordinal, &self.now);
        let name = text(&conversation, "id").to_owned();
        let meta = meta(&conversation);
        self.events
            .push(Event::new("provider-thread.updated", conversation, meta));
        Ok(Ok(name))
    }

    fn stop(&mut self, run: Option<&str>, reason: &str, hold: bool) -> Result<Decision, Failure> {
        let active = self.active_run()?;
        if let Some(run) = run
            && active.as_ref().is_none_or(|active| active["id"] != run)
        {
            return Ok(Err(format!("Run {run} is not interruptible.")));
        }
        let Some(active) = active else {
            return Ok(Ok(Vec::new()));
        };
        let id = text(&active, "id").to_owned();
        let turn = self.provider_turn(&active)?;
        let payload = json!({
            "id": ids::signal(&id, "interrupt-request"), "threadId": self.thread["id"], "runId": id,
            "nodeId": active["rootNodeId"], "providerThreadId": active["providerThreadId"],
            "providerTurnId": turn, "nativeItemRef": null, "parentItemId": null, "ordinal": 0,
            "status": "completed", "title": "Interrupt requested", "startedAt": self.now,
            "completedAt": self.now, "updatedAt": self.now, "type": "run_interrupt_request",
            "message": reason,
        });
        let meta = json!({ "providerInstanceId": active["providerInstanceId"], "runId": id, "nodeId": active["rootNodeId"] });
        self.events
            .push(Event::new("turn-item.updated", payload, meta));
        if hold {
            for mut run in self.queued()? {
                run["queueHeld"] = json!(true);
                self.run_event(run);
            }
        }
        Ok(Ok(vec![Then::Stop { run: id }]))
    }

    fn queue(&mut self, kind: &str) -> Result<Decision, Failure> {
        let mut queued = self.queued()?;
        if kind == "queue.resume" {
            for mut run in queued {
                if run["queueHeld"] == true {
                    run["queueHeld"] = json!(false);
                    self.run_event(run);
                }
            }
            return Ok(Ok(vec![Then::Next]));
        }
        let name = if kind == "queued-message.promote-to-steer" {
            "queuedRunId"
        } else {
            "runId"
        };
        let id = self.asked(name).as_str().unwrap_or_default().to_owned();
        let Some(place) = queued.iter().position(|run| run["id"] == id.as_str()) else {
            return Ok(Err(format!("Run {id} is not queued.")));
        };
        match kind {
            "queued-run.start" => {
                let run = queued.remove(place);
                queued.insert(0, run);
                self.renumber(queued, true);
                Ok(Ok(vec![Then::Next]))
            }
            "queued-run.reorder" => {
                let run = queued.remove(place);
                let before = self.asked("beforeRunId").as_str();
                let to = match before {
                    None => queued.len(),
                    Some(before) => match queued.iter().position(|run| run["id"] == before) {
                        Some(to) => to,
                        None => return Ok(Err(format!("Run {before} is not queued."))),
                    },
                };
                queued.insert(to, run);
                self.renumber(queued, false);
                Ok(Ok(Vec::new()))
            }
            "queued-run.cancel" => {
                let run = queued.remove(place);
                self.cancel(run)?;
                Ok(Ok(Vec::new()))
            }
            "queued-run.edit" => {
                let mut run = queued.remove(place);
                let Some(mut message) = get(self.tx, Table::Messages, text(&run, "userMessageId"))?
                else {
                    return Ok(Err(format!("Run {id} has no message.")));
                };
                merge(
                    &mut message,
                    &json!({ "text": self.asked("text"), "updatedAt": self.now }),
                );
                for name in ["attachments", "context"] {
                    if let Some(value) = self.command.get(name) {
                        message[name] = value.clone();
                    }
                }
                let meta = json!({ "providerInstanceId": run["providerInstanceId"], "runId": id, "nodeId": run["rootNodeId"] });
                self.events
                    .push(Event::new("message.updated", message, meta));
                if let Some(selection) = self
                    .command
                    .get("modelSelection")
                    .filter(|new| **new != run["modelSelection"])
                {
                    if selection["instanceId"] != run["providerInstanceId"] {
                        return Ok(Err(
                            "Choose a model of the same account for a waiting message.".to_owned(),
                        ));
                    }
                    run["modelSelection"] = selection.clone();
                    self.run_event(run);
                }
                Ok(Ok(Vec::new()))
            }
            "queued-message.promote-to-steer" => {
                let run = queued.remove(place);
                let target = self
                    .asked("targetRunId")
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let active = self
                    .active_run()?
                    .filter(|active| active["id"] == target.as_str());
                let Some(active) = active.filter(|active| active["status"] == "running") else {
                    return Ok(Err(format!("Run {target} is not running.")));
                };
                let Some(mut message) = get(self.tx, Table::Messages, text(&run, "userMessageId"))?
                else {
                    return Ok(Err(format!("Run {id} has no message.")));
                };
                self.cancel(run)?;
                merge(
                    &mut message,
                    &json!({ "runId": target, "nodeId": active["rootNodeId"], "createdAt": self.now, "updatedAt": self.now }),
                );
                let turn = self.provider_turn(&active)?;
                let row = message_row(&message, &active, "steer", "pending", turn.as_deref());
                let meta = json!({ "providerInstanceId": active["providerInstanceId"], "runId": target, "nodeId": active["rootNodeId"] });
                self.events
                    .push(Event::new("message.updated", message.clone(), meta.clone()));
                self.events.push(Event::new("turn-item.updated", row, meta));
                Ok(Ok(vec![Then::Steer {
                    run: target,
                    message,
                }]))
            }
            _ => Ok(Err("The Rust server does not do this yet.".to_owned())),
        }
    }

    fn renumber(&mut self, queued: Vec<Value>, release_first: bool) {
        for (index, mut run) in queued.into_iter().enumerate() {
            let position = json!(index as i64 + 1);
            let release = release_first && index == 0 && run["queueHeld"] == true;
            if run["queuePosition"] != position || release {
                run["queuePosition"] = position;
                if release {
                    run["queueHeld"] = json!(false);
                }
                self.run_event(run);
            }
        }
    }

    fn cancel(&mut self, mut run: Value) -> Result<(), Failure> {
        let fields = json!({ "status": "cancelled", "completedAt": self.now });
        let meta = json!({ "providerInstanceId": run["providerInstanceId"], "runId": run["id"], "nodeId": run["rootNodeId"] });
        for (table, name, kind) in [
            (Table::Attempts, "activeAttemptId", "run-attempt.updated"),
            (Table::Nodes, "rootNodeId", "node.updated"),
        ] {
            if let Some(mut row) = get(self.tx, table, text(&run, name))? {
                merge(&mut row, &fields);
                self.events.push(Event::new(kind, row, meta.clone()));
            }
        }
        merge(&mut run, &fields);
        run["queuePosition"] = Value::Null;
        self.run_event(run);
        Ok(())
    }

    /// The answer to a question whose agent is gone: it reaches the next one as a message.
    fn answer_by_message(&mut self, request: &str, reply: &str) -> Result<Decision, Failure> {
        let running = self
            .active_run()?
            .is_some_and(|run| run["status"] == "running");
        let mode = if running {
            "steer_active"
        } else {
            "queue_after_active"
        };
        let mut command = json!({
            "type": "message.dispatch", "commandId": self.id, "threadId": self.thread["id"],
            "messageId": format!("async-answer:{request}"), "text": reply, "attachments": [],
            "createdBy": "user", "creationSource": self.asked("creationSource").as_str().unwrap_or("server"),
            "dispatchMode": { "type": mode },
        });
        if self.asked("modelSelection").is_object() && self.active_run()?.is_none() {
            command["modelSelection"] = self.asked("modelSelection").clone();
        }
        let mut deciding = Deciding {
            tx: self.tx,
            id: self.id,
            command: &command,
            accounts: self.accounts,
            thread: std::mem::take(&mut self.thread),
            now: self.now.clone(),
            events: std::mem::take(&mut self.events),
        };
        let decision = deciding.message();
        self.events = deciding.events;
        self.thread = deciding.thread;
        decision
    }

    fn respond(&mut self) -> Result<Decision, Failure> {
        let id = self
            .asked("requestId")
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let Some(mut request) = get(self.tx, Table::Requests, &id)? else {
            return Ok(Err(format!("Runtime request {id} was not found.")));
        };
        if request["status"] != "pending" {
            return Ok(Err(format!(
                "Runtime request {id} is already {}.",
                text(&request, "status")
            )));
        }
        let question = request["kind"] == "user_input";
        // The agent that asked is gone, so the answer goes to it as a message.
        let by_message = request["responseCapability"]["type"] == "message";
        if request["responseCapability"]["type"] == "not_resumable" {
            return Ok(Err(
                text(&request["responseCapability"], "reason").to_owned()
            ));
        }
        let dismissed = self.command["type"] == "thread.user-input.dismiss";
        if dismissed && !(question && by_message) {
            return Ok(Err(
                "This question needs an answer. Answer it or stop the turn.".to_owned(),
            ));
        }
        let answers = self.asked("answers").clone();
        let decision = if dismissed {
            json!("cancel")
        } else {
            self.asked("decision").clone()
        };
        if !dismissed && (question != answers.is_object() || (!question && !decision.is_string())) {
            return Ok(Err(format!(
                "Runtime request {id} needs another kind of answer."
            )));
        }
        let node_id = text(&request, "nodeId").to_owned();
        let node = get(self.tx, Table::Nodes, &node_id)?;
        let run_id = node
            .as_ref()
            .map(|node| node["runId"].clone())
            .unwrap_or_default();
        let driver = request["nativeRequestRef"]["driver"].clone();
        let meta = json!({
            "driver": driver, "providerInstanceId": self.thread["providerInstanceId"],
            "runId": run_id, "nodeId": node_id,
        });
        let item = list(
            self.tx,
            Table::Items,
            text(&self.thread, "id"),
            "AND status = 'waiting'",
        )?
        .into_iter()
        .find(|item| item["requestId"] == id.as_str());
        let accepted = (question && !dismissed)
            || matches!(
                decision.as_str(),
                Some("accept" | "acceptForSession" | "acceptAlways")
            );
        let end = if accepted { "completed" } else { "cancelled" };
        let mut fields = json!({});
        let feedback = self.asked("feedback").as_str().unwrap_or_default();
        let mut reply = String::new();
        if question && !dismissed {
            let questions = item
                .as_ref()
                .map(|item| item["questions"].clone())
                .unwrap_or_default();
            let texts: serde_json::Map<String, Value> = questions
                .as_array()
                .into_iter()
                .flatten()
                .map(|question| {
                    (
                        text(question, "id").to_owned(),
                        question["question"].clone(),
                    )
                })
                .collect();
            reply = prompt::answers_as_text(&questions, &answers);
            if by_message && reply.is_empty() {
                return Ok(Err("Answer each question before sending.".to_owned()));
            }
            fields["questionAnswer"] = json!({
                "requestId": id, "answers": answers,
                "attachmentsByQuestionId": self.command.get("attachmentsByQuestionId").cloned().unwrap_or_else(|| json!({})),
                "questionTextById": texts,
            });
            request["answers"] = answers.clone();
        } else {
            request["decision"] = decision.clone();
            if !feedback.is_empty() {
                request["feedback"] = json!(feedback);
                reply = feedback.to_owned();
            }
        }
        if !reply.is_empty() && !by_message {
            let (kind, source) = if question {
                ("async-answer", "web")
            } else {
                ("approval-feedback", "server")
            };
            let message = json!({
                "id": format!("{kind}:{id}"), "threadId": self.thread["id"], "runId": run_id,
                "nodeId": node_id, "role": "user", "text": reply, "attachments": [], "streaming": false,
                "createdBy": "user", "creationSource": source, "createdAt": self.now, "updatedAt": self.now,
            });
            let run = json!({
                "id": run_id, "rootNodeId": node_id,
                "providerThreadId": node.as_ref().map(|node| node["providerThreadId"].clone()),
            });
            let turn = request["providerTurnId"].as_str();
            let row = message_row(&message, &run, "steer", "completed", turn);
            let own = json!({ "providerInstanceId": meta["providerInstanceId"], "runId": run_id, "nodeId": node_id });
            self.events
                .push(Event::new("message.updated", message, own.clone()));
            self.events.push(Event::new("turn-item.updated", row, own));
        }
        merge(
            &mut request,
            &json!({ "status": "resolved", "resolvedAt": self.now }),
        );
        self.events
            .push(Event::new("runtime-request.updated", request, meta.clone()));
        merge(
            &mut fields,
            &json!({ "status": end, "completedAt": self.now }),
        );
        if let Some(mut node) = node {
            merge(
                &mut node,
                &json!({ "status": end, "completedAt": self.now }),
            );
            self.events
                .push(Event::new("node.updated", node, meta.clone()));
        }
        if let Some(mut item) = item {
            merge(&mut item, &fields);
            item["updatedAt"] = json!(self.now);
            self.events
                .push(Event::new("turn-item.updated", item, meta));
        }
        if dismissed {
            return Ok(Ok(Vec::new()));
        }
        if by_message {
            return self.answer_by_message(&id, &reply);
        }
        let answer =
            json!({ "decision": decision, "answers": answers, "feedback": self.asked("feedback") });
        Ok(Ok(vec![Then::Answer {
            request: id,
            answer,
        }]))
    }
}

/// Counts how often a thread is opened, as `recordThreadOpen` does: the search puts threads that
/// are used a lot first.
fn opened(before: &Value, at: i64, query: Option<&str>) -> Value {
    const DAY: i64 = 86_400_000;
    let mut picks: Vec<Value> = before["picks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|pick| at - pick["at"].as_i64().unwrap_or(0) <= 21 * DAY)
        .cloned()
        .collect();
    let query = query.unwrap_or_default().trim().to_lowercase();
    if !query.is_empty() && query.chars().count() <= 32 {
        picks.retain(|pick| pick["query"] != query.as_str());
        picks.insert(0, json!({ "query": query, "at": at }));
        picks.truncate(3);
    }
    let Some(last) = before["openedAt"].as_i64() else {
        return json!({ "openedAt": at, "score": 1, "picks": picks });
    };
    let opened_at = last.max(at);
    let scored = before["scoredAt"].as_i64().unwrap_or(last);
    let score = before["score"].as_f64().unwrap_or(0.0);
    let mut out = json!({ "openedAt": opened_at, "picks": picks });
    if at - scored < 600_000 {
        out["score"] = json!(score);
        if scored != opened_at {
            out["scoredAt"] = json!(scored);
        }
    } else {
        let age = (at - scored).max(0) as f64;
        out["score"] = json!(score * 2_f64.powf(-age / (14 * DAY) as f64) + 1.0);
        if at != opened_at {
            out["scoredAt"] = json!(at);
        }
    }
    out
}
