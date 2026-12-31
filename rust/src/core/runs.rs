//! The life of a run: starting the agent for it, its end, the snapshot after it, and the next
//! message that waits.

use super::accounts::Account;
use super::events::{self, Event, Table, get, leave_work, list, work_done};
use super::ids;
use super::turn::{Turn, ended, failure, merge};
use super::{Agent, Core, claude, codex, store};
use crate::App;
use crate::db::Failure;
use crate::extra::checkpoints::service::{Checkpoints, Turn as Snapshot};
use crate::time;
use rusqlite::Transaction;
use serde_json::{Value, json};
use std::path::Path;

const START: &str = "provider-turn.start";
const CAPTURE: &str = "checkpoint.capture";

/// Runs that an agent works on, or is about to.
pub const ACTIVE: [&str; 4] = ["preparing", "starting", "running", "waiting"];

pub fn is_active(run: &Value) -> bool {
    run["status"]
        .as_str()
        .is_some_and(|status| ACTIVE.contains(&status))
}

pub fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name].as_str().unwrap_or_default()
}

/// Everything a run needs to start.
#[derive(Clone)]
pub struct Plan {
    pub turn: Turn,
    pub thread: Value,
    pub run: Value,
    pub provider_thread: Value,
    pub message: Value,
    /// Whether this conversation had a turn before.
    pub earlier_turns: bool,
    /// The agent does not have it any more, as it said itself.
    pub lost: bool,
    /// For the first run of a fork: what its agent can copy by itself.
    pub copy: Option<super::fork::Copy>,
    /// The record of the conversation that it could not copy.
    pub not_copied: Option<String>,
}

impl Plan {
    /// The conversation the agent already knows, if it has one.
    pub fn native_thread(&self) -> Option<&str> {
        self.provider_thread["nativeThreadRef"]["nativeId"].as_str()
    }

    /// The message of Claude after which its conversation goes on, when a person went back there.
    pub fn goes_back_to(&self) -> Option<&str> {
        self.provider_thread["nativeConversationHeadRef"]["nativeId"].as_str()
    }

    /// The agent did not copy its conversation, so it will read what was said.
    pub fn without_copy(&mut self) {
        if let Some(copy) = self.copy.take() {
            self.not_copied = Some(text(&copy.from, "providerThreadId").to_owned());
        }
    }
}

/// Where a thread works: its own folder, or that of its project.
fn folder(tx: &rusqlite::Connection, thread: &Value) -> Result<String, Failure> {
    if let Some(path) = thread["worktreePath"].as_str() {
        return Ok(path.to_owned());
    }
    Ok(tx
        .prepare_cached("SELECT workspace_root FROM projection_projects WHERE project_id = ?1")?
        .query_row([text(thread, "projectId")], |row| row.get(0))?)
}

/// The conversation of another program that the first run of a thread goes on from.
fn outside(thread: &Value, run: &Value, driver: &str) -> Option<super::fork::Copy> {
    let source = &thread["continues"];
    let native = source["native"].as_str()?;
    (run["ordinal"] == 1 && source["driver"] == driver).then(|| super::fork::Copy {
        native: native.to_owned(),
        until: None,
        from: json!({ "providerThreadId": native }),
    })
}

fn plan(tx: &rusqlite::Connection, thread_id: &str, run_id: &str) -> Result<Option<Plan>, Failure> {
    let (Some(thread), Some(run)) = (
        get(tx, Table::Threads, thread_id)?,
        get(tx, Table::Runs, run_id)?,
    ) else {
        return Ok(None);
    };
    // Stopped or deleted before its turn came.
    if run["status"] != "starting" || !thread["deletedAt"].is_null() {
        return Ok(None);
    }
    let provider_thread = get(tx, Table::ProviderThreads, text(&run, "providerThreadId"))?
        .ok_or("the run has no conversation")?;
    let message =
        get(tx, Table::Messages, text(&run, "userMessageId"))?.ok_or("the run has no message")?;
    let turns: i64 = tx
        .prepare_cached(
            "SELECT count(*) FROM orchestration_v2_projection_provider_turns WHERE provider_thread_id = ?1",
        )?
        .query_row([text(&provider_thread, "id")], |row| row.get(0))?;
    let driver = match text(&provider_thread, "driver") {
        "claudeAgent" => "claudeAgent",
        "codex" => "codex",
        super::accounts::GOOGLE => super::accounts::GOOGLE,
        other => return Err(format!("no agent for {other}").into()),
    };
    let owned = |value: &Value, name: &str| text(value, name).to_owned();
    let attempt = owned(&run, "activeAttemptId");
    let copy = if provider_thread["nativeThreadRef"].is_null() {
        match super::fork::to_copy(tx, &run)? {
            Some(copy) => Some(copy),
            None => outside(&thread, &run, driver),
        }
    } else {
        None
    };
    Ok(Some(Plan {
        turn: Turn {
            thread: thread_id.to_owned(),
            run: run_id.to_owned(),
            run_ordinal: run["ordinal"].as_i64().unwrap_or(1),
            native: format!("turn:{attempt}"),
            attempt,
            node: owned(&run, "rootNodeId"),
            driver,
            instance: owned(&run, "providerInstanceId"),
            provider_thread: owned(&provider_thread, "id"),
            session: owned(&provider_thread, "providerSessionId"),
            cwd: folder(tx, &thread)?,
            started_at: time::now(),
            ordinal: turns + 1,
        },
        thread,
        run,
        provider_thread,
        message,
        earlier_turns: turns > 0,
        lost: false,
        copy,
        not_copied: None,
    }))
}

/// Starts the agent on a run that a command has set to `starting`. It returns at once.
pub fn start(app: &App, thread: &str, run: &str) {
    let (app, thread, run) = (app.clone(), thread.to_owned(), run.to_owned());
    tokio::spawn(async move {
        let begun = begin(&app, &thread, &run).await;
        if begun.is_ok()
            && let Err(error) = super::commands::hand_over_parked(&app, &thread, &run).await
        {
            eprintln!("a waiting message could not be handed over: {error}");
        }
        if let Err(error) = begun {
            // The message can repeat what the agent said, so it is not printed.
            eprintln!("a run could not start");
            let message = error.to_string();
            if let Err(error) = fail_start(&app, &thread, &run, &message).await {
                eprintln!("the failed start could not be stored: {error}");
            }
        }
    });
}

async fn begin(app: &App, thread: &str, run: &str) -> Result<(), Failure> {
    super::rewind::done_before(app, thread, run).await?;
    let core = app.shared::<Core>();
    let slot = core.slot(thread);
    let mut agent = slot.lock().await;
    // The snapshot after the run before comes first, or it would show the changes of this one too.
    let id = thread.to_owned();
    for turn in app
        .db
        .read(move |tx| super::recovery::open_captures(tx, Some(&id)))
        .await?
    {
        capture(app, &turn).await;
    }
    let (thread_id, run_id) = (thread.to_owned(), run.to_owned());
    let Some(plan) = app.db.read(move |tx| plan(tx, &thread_id, &run_id)).await? else {
        return Ok(());
    };
    // It can be turned off while a message waits.
    let (project, instance) = (text(&plan.thread, "projectId"), &*plan.turn.instance);
    if !super::accounts::is_on(&super::accounts::known(app), project, instance) {
        return Err(super::accounts::off(project, instance).into());
    }
    if !Path::new(&plan.turn.cwd).is_dir() {
        return Err(format!("The folder {} does not exist.", plan.turn.cwd).into());
    }
    // Another thread may be putting files back there.
    let _beside = crate::reservations::beside(Path::new(&plan.turn.cwd)).await;
    app.shared::<Checkpoints>()
        .before_turn(thread, Path::new(&plan.turn.cwd), plan.turn.run_ordinal - 1)
        .await;
    let started = match plan.turn.driver {
        super::accounts::GOOGLE => {
            if let Some(old) = agent.take_if(|old| !matches!(old, Agent::Google(_))) {
                old.close().await;
            }
            let known = match agent.take() {
                Some(Agent::Google(known)) => Some(known),
                _ => None,
            };
            Agent::Google(super::google::begin(app, &plan, known).await?)
        }
        "codex" => {
            if let Some(old) = agent.take_if(|old| !matches!(old, Agent::Codex(_))) {
                old.close().await;
            }
            let known = match agent.as_ref() {
                Some(Agent::Codex(known)) => Some(known.clone()),
                _ => None,
            };
            Agent::Codex(codex::begin(app, &core.codex, &plan, known).await?)
        }
        _ => {
            if let Some(old) = agent.take_if(|old| !matches!(old, Agent::Claude(_))) {
                old.close().await;
            }
            let known = match agent.take() {
                Some(Agent::Claude(known)) => Some(known),
                _ => None,
            };
            Agent::Claude(claude::begin(app, &plan, known).await?)
        }
    };
    let named = plan.thread["titleRegeneration"].is_null() && !plan.earlier_turns;
    if named {
        let (agent, title) = (started.clone(), text(&plan.thread, "title").to_owned());
        tokio::spawn(async move { agent.rename(&title).await });
    }
    *agent = Some(started);
    let run = run.to_owned();
    app.db
        .write(move |tx| work_done(tx, START, &run, Ok(())))
        .await
}

/// The records that say a run is now worked on.
pub fn running(
    plan: &Plan,
    native_thread: &str,
    new_session: Option<Value>,
    more: &Value,
) -> Vec<Event> {
    let turn = &plan.turn;
    let now = time::now();
    let agent = json!({ "driver": turn.driver, "providerInstanceId": turn.instance });
    let mut events = Vec::new();
    if let Some(session) = new_session {
        events.push(Event::new(
            "provider-session.attached",
            session,
            agent.clone(),
        ));
    }
    let mut conversation = plan.provider_thread.clone();
    merge(
        &mut conversation,
        &json!({ "status": "active", "nativeThreadRef": turn.reference(native_thread), "updatedAt": now }),
    );
    for (name, value) in [
        ("contextUsage", Value::Null),
        ("goal", Value::Null),
        ("pendingBackgroundTasks", json!([])),
    ] {
        if conversation.get(name).is_none() {
            conversation[name] = value;
        }
    }
    merge(&mut conversation, more);
    if let Some(copy) = &plan.copy {
        conversation["forkedFrom"] = copy.from.clone();
    }
    events.push(Event::new("provider-thread.updated", conversation, agent));
    let mut run = plan.run.clone();
    merge(&mut run, &json!({ "status": "running", "startedAt": now }));
    events.push(Event::new("run.updated", run, turn.run_meta()));
    events
}

/// The attempt and the root step of a run, which change together with it.
fn follow(
    tx: &Transaction,
    turn: &Turn,
    attempt_fields: &Value,
    fields: &Value,
) -> Result<(Option<Event>, Option<Event>), Failure> {
    let attempt = get(tx, Table::Attempts, &turn.attempt)?.map(|mut attempt| {
        merge(&mut attempt, fields);
        merge(&mut attempt, attempt_fields);
        Event::new("run-attempt.updated", attempt, turn.run_meta())
    });
    let node = get(tx, Table::Nodes, &turn.node)?.map(|mut node| {
        merge(&mut node, fields);
        Event::new("node.updated", node, turn.run_meta())
    });
    Ok((attempt, node))
}

pub async fn store_running(
    app: &App,
    plan: &Plan,
    native_thread: &str,
    mut events: Vec<Event>,
) -> Result<(), Failure> {
    let turn = plan.turn.clone();
    let copied = plan.copy.is_some().then(|| turn.reference(native_thread));
    if let Some(from) = &plan.not_copied {
        events.push(super::fork::not_copied(plan, from));
    }
    // The conversation remembers what it was told.
    let told = events
        .iter()
        .find(|event| event.kind == "context-handoff.updated");
    let handoff = told.map(|event| text(&event.payload, "id").to_owned());
    if let Some(handoff) = &handoff {
        for event in &mut events {
            if event.kind == "provider-thread.updated"
                && let Some(ids) = event.payload["handoffIds"].as_array_mut()
                && !ids.contains(&json!(handoff))
            {
                ids.push(json!(handoff));
            }
        }
    }
    let modes = json!({
        "nativeThreadId": native_thread,
        "startedModes": {
            "runtimeMode": plan.thread["runtimeMode"], "interactionMode": plan.thread["interactionMode"],
        },
    });
    app.db
        .write(move |tx| {
            let now = time::now();
            let fields = json!({ "status": "running", "startedAt": now });
            let (attempt, node) = follow(tx, &turn, &modes, &fields)?;
            events.extend(attempt);
            events.extend(node);
            events.extend(super::fork::told(
                tx,
                &turn.thread,
                &turn.run,
                &turn.instance,
                copied.as_ref(),
                handoff.as_deref(),
            )?);
            events::append(tx, &turn.thread, None, events).map(|_| ())
        })
        .await
}

/// How a turn ended.
pub struct End {
    /// `completed`, `failed` or `interrupted`.
    pub status: &'static str,
    pub failure: Option<Value>,
    /// What the record of the turn says besides its status, such as the tokens it used.
    pub turn: Value,
    /// Changes to the record of the conversation.
    pub conversation: Value,
}

/// Rows of a run that still say "in progress" when nothing works on them any more.
fn close_rows(
    tx: &Transaction,
    turn: &Turn,
    status: &str,
    seen: &[Event],
) -> Result<Vec<Event>, Failure> {
    let now = time::now();
    let closed: std::collections::HashSet<_> = seen
        .iter()
        .filter(|event| event.payload["status"].as_str().is_some_and(ended))
        .filter_map(|event| event.payload["id"].as_str())
        .collect();
    let open = "AND status IN ('pending', 'running', 'waiting')";
    let mut out = Vec::new();
    for (table, kind) in [
        (Table::Nodes, "node.updated"),
        (Table::Items, "turn-item.updated"),
    ] {
        for mut row in list_of_run(tx, table, turn, open)? {
            if row["id"] == turn.node.as_str() || closed.contains(text(&row, "id")) {
                continue;
            }
            let asked = [&row["kind"], &row["type"]]
                .iter()
                .any(|kind| **kind == "approval_request" || **kind == "user_input_request");
            // Never read: `place_unread` decides what becomes of it.
            if row["type"] == "user_message" {
                continue;
            }
            let end = match (asked, status) {
                (true, _) => "cancelled",
                (_, "completed") => "completed",
                _ => "interrupted",
            };
            merge(&mut row, &json!({ "status": end, "completedAt": now }));
            if kind == "turn-item.updated" {
                row["updatedAt"] = json!(now);
            }
            if row["type"] == "assistant_message" {
                row["streaming"] = json!(false);
            }
            let meta = turn.meta(row["nodeId"].as_str().unwrap_or(text(&row, "id")));
            out.push(Event::new(kind, row, meta));
        }
    }
    for mut message in list_of_run(tx, Table::Messages, turn, "AND streaming = 1")? {
        if closed_message(seen, text(&message, "id")) {
            continue;
        }
        merge(
            &mut message,
            &json!({ "streaming": false, "updatedAt": now }),
        );
        let meta = turn.meta(text(&message, "nodeId"));
        out.push(Event::new("message.updated", message, meta));
    }
    for mut request in list(tx, Table::Requests, &turn.thread, "AND status = 'pending'")? {
        if request["providerTurnId"] != turn.id() {
            continue;
        }
        merge(
            &mut request,
            &json!({ "status": "cancelled", "resolvedAt": now }),
        );
        let meta = turn.meta(text(&request, "nodeId"));
        out.push(Event::new("runtime-request.updated", request, meta));
    }
    Ok(out)
}

fn closed_message(seen: &[Event], id: &str) -> bool {
    seen.iter().any(|event| {
        event.kind == "message.updated"
            && event.payload["id"] == id
            && event.payload["streaming"] == false
    })
}

fn list_of_run(
    tx: &Transaction,
    table: Table,
    turn: &Turn,
    rest: &str,
) -> Result<Vec<Value>, Failure> {
    let mut rows = list(tx, table, &turn.thread, rest)?;
    rows.retain(|row| row["runId"] == turn.run.as_str());
    Ok(rows)
}

fn interrupt_result(turn: &Turn, reason: &str) -> Event {
    let now = time::now();
    let payload = json!({
        "id": ids::signal(&turn.run, "interrupt-result"),
        "threadId": turn.thread,
        "runId": turn.run,
        "nodeId": turn.node,
        "providerThreadId": turn.provider_thread,
        "providerTurnId": null,
        "nativeItemRef": null,
        "parentItemId": ids::signal(&turn.run, "interrupt-request"),
        "ordinal": 0,
        "status": "interrupted",
        "title": "Interrupted",
        "startedAt": now,
        "completedAt": now,
        "updatedAt": now,
        "type": "run_interrupt_result",
        "message": reason,
    });
    Event::new("turn-item.updated", payload, turn.run_meta())
}

/// Stores the end of a turn, with the last things the agent did in `events`. Then the snapshot
/// and the next waiting message follow by themselves.
pub async fn finish(
    app: &App,
    turn: &Turn,
    end: End,
    mut events: Vec<Event>,
) -> Result<(), Failure> {
    if let Some(failure) = end.failure.clone() {
        // The line that says what went wrong comes a moment before the end, as in the original. When
        // the app draws both at once, it stops a little above the end of the thread.
        let turn = turn.clone();
        app.db
            .write(move |tx| {
                let run = get(tx, Table::Runs, &turn.run)?;
                if run.as_ref().is_some_and(is_active) {
                    events::append(tx, &turn.thread, None, vec![turn.failure(&failure)])?;
                }
                Ok(())
            })
            .await?;
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }
    let stored = turn.clone();
    let ended = app
        .db
        .write(move |tx| {
            let turn = &stored;
            let Some(mut run) = get(tx, Table::Runs, &turn.run)? else {
                return Ok(false);
            };
            if !is_active(&run) {
                return Ok(false);
            }
            let now = time::now();
            let rows = close_rows(tx, turn, end.status, &events)?;
            events.extend(rows);
            if get(tx, Table::ProviderTurns, &turn.id())?.is_some()
                || events
                    .iter()
                    .any(|event| event.kind == "provider-turn.updated")
            {
                let mut fields = json!({ "status": end.status, "completedAt": now });
                merge(&mut fields, &end.turn);
                events.push(turn.record(&fields));
            }
            let fields = json!({ "status": end.status, "completedAt": now });
            let (attempt, node) = follow(tx, turn, &json!({}), &fields)?;
            events.extend(attempt);
            if end.status == "interrupted" {
                let request = get(
                    tx,
                    Table::Items,
                    &ids::signal(&turn.run, "interrupt-request"),
                )?;
                let reason = request
                    .as_ref()
                    .and_then(|request| request["message"].as_str())
                    .unwrap_or("Interrupted");
                events.push(interrupt_result(turn, reason));
            }
            merge(&mut run, &fields);
            events.push(Event::new("run.updated", run.clone(), turn.run_meta()));
            events.extend(node);
            if let Some(mut conversation) = get(tx, Table::ProviderThreads, &turn.provider_thread)?
            {
                merge(
                    &mut conversation,
                    &json!({ "status": "idle", "updatedAt": now }),
                );
                merge(&mut conversation, &end.conversation);
                let meta = json!({ "providerInstanceId": turn.instance });
                events.push(Event::new("provider-thread.updated", conversation, meta));
            }
            events::append(tx, &turn.thread, None, events)?;
            super::recovery::place_unread(tx, &turn.thread, &run)?;
            leave_work(
                tx,
                &turn.thread,
                &format!("command:effect:{CAPTURE}:{}", turn.run),
                CAPTURE,
                &turn.run,
                &[(
                    "scopeId",
                    &crate::extra::checkpoints::service::scope_id(&turn.thread),
                )],
            )?;
            Ok(true)
        })
        .await?;
    if ended {
        after(app, turn.clone());
    }
    Ok(())
}

/// Rows of messages that the agent has read by now.
pub async fn steered(
    app: &App,
    turn: &Turn,
    messages: impl Iterator<Item = String>,
) -> Result<Vec<Event>, Failure> {
    let ids: Vec<_> = messages.map(|id| ids::message_item(&id)).collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let meta = turn.meta(&turn.node);
    app.db
        .read(move |tx| {
            let now = time::now();
            let mut events = Vec::new();
            for id in ids {
                if let Some(mut row) =
                    get(tx, Table::Items, &id)?.filter(|row| row["status"] == "pending")
                {
                    merge(
                        &mut row,
                        &json!({ "status": "completed", "completedAt": now, "updatedAt": now }),
                    );
                    events.push(Event::new("turn-item.updated", row, meta.clone()));
                }
            }
            Ok(events)
        })
        .await
}

/// What follows a finished run. It never holds up the agent, which may already say more.
pub fn after(app: &App, turn: Turn) {
    app.shared::<Core>().ended.notify_one();
    let app = app.clone();
    tokio::spawn(async move {
        {
            let slot = app.shared::<Core>().slot(&turn.thread);
            let _agent = slot.lock().await;
            capture(&app, &turn).await;
        }
        if let Err(error) = next(&app, &turn.thread).await {
            eprintln!("the next message could not start: {error}");
        }
    });
}

/// The caller holds the slot of the thread. A failure is written down, so nothing waits for it.
pub async fn capture(app: &App, turn: &Turn) {
    let Err(error) = take_snapshot(app, turn).await else {
        return;
    };
    eprintln!("the snapshot after a run failed: {error}");
    let run = turn.run.clone();
    let failed = "The snapshot could not be taken.";
    let stored = app
        .db
        .write(move |tx| work_done(tx, CAPTURE, &run, Err(failed)))
        .await;
    if let Err(error) = stored {
        eprintln!("the failed snapshot could not be stored: {error}");
    }
}

async fn take_snapshot(app: &App, turn: &Turn) -> Result<(), Failure> {
    let (run_id, scope) = (
        turn.run.clone(),
        crate::extra::checkpoints::service::scope_id(&turn.thread),
    );
    let thread_id = turn.thread.clone();
    let (run, start_known, side_chat) = app
        .db
        .read(move |tx| {
            let known: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM orchestration_v2_projection_checkpoints
                   WHERE scope_id = ?1 AND ordinal_within_scope = 0 AND status = 'ready')",
                [&scope],
                |row| row.get(0),
            )?;
            let thread = get(tx, Table::Threads, &thread_id)?.unwrap_or_default();
            let deleted = !thread["deletedAt"].is_null();
            // A run that began in the meantime may have taken it already.
            let open: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM orchestration_v2_effect_outbox WHERE effect_type = ?1
                   AND json_extract(payload_json, '$.runId') = ?2 AND status IN ('pending', 'running'))",
                rusqlite::params![CAPTURE, run_id],
                |row| row.get(0),
            )?;
            let run = get(tx, Table::Runs, &run_id)?.filter(|_| open && !deleted);
            Ok((run, known, thread["lineage"]["sideChat"] == true))
        })
        .await?;
    let Some(run) = run else { return Ok(()) };
    let checkpoints = app.shared::<Checkpoints>();
    let ordinal = run["ordinal"].as_i64().unwrap_or(turn.run_ordinal);
    let snapshot = Snapshot {
        thread_id: &turn.thread,
        run_id: &turn.run,
        node_id: &turn.node,
        ordinal,
        cwd: Path::new(&turn.cwd),
        side_chat,
    };
    let start = if start_known {
        None
    } else {
        Some(
            checkpoints
                .baseline(&snapshot, 0, text(&run, "requestedAt"))
                .await,
        )
    };
    let taken = checkpoints.after_turn(&snapshot, &time::now()).await;
    app.shared::<crate::branches::Changed>().tell();
    let turn = turn.clone();
    app.db
        .write(move |tx| {
            let Some(mut run) = get(tx, Table::Runs, &turn.run)? else {
                return Ok(());
            };
            let command = format!("command:effect:{CAPTURE}:{}", turn.run);
            let now = time::now();
            let mut events = Vec::new();
            if let Some(start) = start {
                let meta = json!({ "driver": turn.driver, "providerInstanceId": turn.instance, "nodeId": turn.node });
                events.push(Event::new("checkpoint.captured", start, meta));
            }
            let id = text(&taken, "id").to_owned();
            let item = json!({
                "id": ids::item("turn-item", turn.driver, &format!("checkpoint:{id}")),
                "threadId": turn.thread,
                "runId": turn.run,
                "nodeId": turn.node,
                "providerThreadId": turn.provider_thread,
                "providerTurnId": null,
                "nativeItemRef": null,
                "parentItemId": null,
                "ordinal": 0,
                "status": "completed",
                "title": null,
                "startedAt": now,
                "completedAt": now,
                "updatedAt": now,
                "type": "checkpoint",
                "scopeId": taken["scopeId"],
                "checkpointId": id,
                "files": taken["files"],
            });
            events.push(Event::new("checkpoint.captured", taken, turn.meta(&turn.node)));
            events.push(Event::new("turn-item.updated", item, turn.meta(&turn.node)));
            run["checkpointId"] = json!(id);
            events.push(Event::new("run.updated", run, turn.run_meta()));
            let last = events::append(tx, &turn.thread, Some(&command), events)?;
            if events::receipt(tx, &command)?.is_none() {
                events::write_receipt(tx, (&command, CAPTURE), ("thread", &turn.thread), Ok(last))?;
            }
            work_done(tx, CAPTURE, &turn.run, Ok(()))
        })
        .await
}

/// Starts the first waiting message, if nothing runs and a person did not hold the queue.
pub async fn next(app: &App, thread: &str) -> Result<(), Failure> {
    let id = thread.to_owned();
    let accounts = super::accounts::all(&app.settings.get());
    let run = app
        .db
        .write(move |tx| take_next(tx, &id, &accounts))
        .await?;
    if let Some(run) = run {
        start(app, thread, &run);
    }
    Ok(())
}

fn take_next(
    tx: &Transaction,
    thread_id: &str,
    accounts: &[Account],
) -> Result<Option<String>, Failure> {
    let Some(thread) = get(tx, Table::Threads, thread_id)? else {
        return Ok(None);
    };
    if !thread["archivedAt"].is_null() || !thread["deletedAt"].is_null() {
        return Ok(None);
    }
    let runs = list(tx, Table::Runs, thread_id, "ORDER BY ordinal")?;
    let waiting = runs
        .iter()
        .filter(|run| run["status"] == "queued")
        .min_by_key(|run| run["queuePosition"].as_i64());
    let Some(run) = waiting else { return Ok(None) };
    // Going back ends with a look at what waits.
    let goes_back = super::rewind::is_pending(tx, thread_id, None)?;
    if goes_back || runs.iter().any(is_active) || run["queueHeld"] == true {
        return Ok(None);
    }
    let now = time::now();
    let mut run = run.clone();
    // A message that was overtaken gets the next number, so the timeline keeps the real order.
    let started = runs
        .iter()
        .filter(|other| other["status"] != "queued" && !other["startedAt"].is_null())
        .filter_map(|other| other["ordinal"].as_i64())
        .max()
        .unwrap_or(0);
    if run["ordinal"].as_i64().unwrap_or(0) < started {
        let last = runs.iter().filter_map(|run| run["ordinal"].as_i64()).max();
        run["ordinal"] = json!(last.unwrap_or(0) + 1);
    }
    let message = get(tx, Table::Messages, text(&run, "userMessageId"))?;
    if let Some(message) = &message
        && message["followsThreadSelection"] == true
    {
        run["modelSelection"] = thread["modelSelection"].clone();
    }
    let instance = text(&run["modelSelection"], "instanceId").to_owned();
    run["providerInstanceId"] = json!(instance);
    let meta =
        json!({ "providerInstanceId": instance, "runId": run["id"], "nodeId": run["rootNodeId"] });
    let mut events = Vec::new();
    if thread["modelSelection"] != run["modelSelection"] {
        let mut thread = thread.clone();
        let switched = thread["providerInstanceId"] != run["providerInstanceId"];
        merge(
            &mut thread,
            &json!({ "modelSelection": run["modelSelection"], "providerInstanceId": instance, "updatedAt": now }),
        );
        events.push(Event::new(
            if switched {
                "thread.provider-switched"
            } else {
                "thread.model-selection-updated"
            },
            thread,
            json!({ "providerInstanceId": instance }),
        ));
    }
    let mut conversation = get(tx, Table::ProviderThreads, text(&run, "providerThreadId"))?;
    // Another account since it was queued is another conversation, one it had before or a new one.
    if conversation
        .as_ref()
        .is_none_or(|known| known["providerInstanceId"] != instance.as_str())
        && let Some(driver) = super::accounts::driver_of(accounts, &instance)
    {
        let mut known = list(
            tx,
            Table::ProviderThreads,
            thread_id,
            "AND owner_node_id IS NULL ORDER BY coalesce(last_run_ordinal, 0) DESC",
        )?;
        known.retain(|known| known["providerInstanceId"] == instance.as_str());
        let ordinal = run["ordinal"].as_i64().unwrap_or(1);
        let new = || super::commands::new_conversation(thread_id, &instance, driver, ordinal, &now);
        let chosen = known.into_iter().next().unwrap_or_else(new);
        run["providerThreadId"] = chosen["id"].clone();
        for (table, name, kind) in [
            (Table::Attempts, "activeAttemptId", "run-attempt.updated"),
            (Table::Nodes, "rootNodeId", "node.updated"),
        ] {
            if let Some(mut row) = get(tx, table, text(&run, name))? {
                if kind == "run-attempt.updated" {
                    row["providerInstanceId"] = json!(instance);
                }
                row["providerThreadId"] = chosen["id"].clone();
                events.push(Event::new(kind, row, meta.clone()));
            }
        }
        conversation = Some(chosen);
    }
    let told = super::handoff::announce(tx, &mut run, &now)?;
    if let Some(mut conversation) = conversation {
        merge(
            &mut conversation,
            &json!({ "status": "not_loaded", "lastRunOrdinal": run["ordinal"], "updatedAt": now }),
        );
        super::handoff::note(&mut conversation, &run);
        events.push(Event::new(
            "provider-thread.updated",
            conversation,
            json!({ "providerInstanceId": instance }),
        ));
    }
    events.extend(told);
    if let Some(message) = message {
        events.push(Event::new(
            "turn-item.updated",
            super::commands::message_row(&message, &run, "queued_turn", "completed", None),
            meta.clone(),
        ));
    }
    merge(
        &mut run,
        &json!({ "status": "starting", "queuePosition": null }),
    );
    if let Some(run) = run.as_object_mut() {
        run.shift_remove("explicitQueue");
    }
    let id = text(&run, "id").to_owned();
    // The ordinal decides where its rows go, so the run is stored first.
    events.insert(0, Event::new("run.updated", run, meta));
    events::append(tx, thread_id, None, events)?;
    leave_work(tx, thread_id, &format!("queue:{id}"), START, &id, &[])?;
    Ok(Some(id))
}

/// A run that never got to its agent, also when it was written down as running already.
async fn fail_start(app: &App, thread: &str, run: &str, message: &str) -> Result<(), Failure> {
    let (thread, run, message) = (thread.to_owned(), run.to_owned(), message.to_owned());
    let (id, reason) = (run.clone(), message.clone());
    let turn = app
        .db
        .read(move |tx| super::recovery::open_turn(tx, &thread, &run))
        .await?;
    if let Some(turn) = turn {
        let end = End {
            status: "failed",
            failure: Some(failure("provider_error", None, &message)),
            turn: json!({}),
            conversation: json!({}),
        };
        finish(app, &turn, end, Vec::new()).await?;
    }
    app.db
        .write(move |tx| work_done(tx, START, &id, Err(&reason)))
        .await
}

/// Starts a run for something the agent began by itself, such as the end of background work or a
/// message it had put aside. Gives back the turn to report in.
pub async fn wake(app: &App, turn: &Turn) -> Result<Turn, Failure> {
    let old = turn.clone();
    let turn = app
        .db
        .write(move |tx| {
            let now = time::now();
            let last: i64 = tx.query_row(
                "SELECT max(ordinal) FROM orchestration_v2_projection_runs WHERE thread_id = ?1",
                [&old.thread],
                |row| row.get(0),
            )?;
            let before = get(tx, Table::Runs, &old.run)?.ok_or("no earlier run")?;
            let message = format!("message:thread:{}:ordinal:{last}:{}", ids::part(&old.thread), time::uuid());
            let new = super::commands::NewRun {
                thread: &old.thread,
                ordinal: last + 1,
                selection: &before["modelSelection"],
                instance: &old.instance,
                conversation: &old.provider_thread,
                message: &message,
                status: "running",
                queue_position: None,
                now: &now,
            };
            let (mut events, run, name) = new.events(tx, &old.cwd)?;
            events[0].payload["startedAt"] = json!(now);
            // The time shown for the work goes on from where the run before began.
            let since = [&before["workStartedAt"], &before["startedAt"]];
            if let Some(since) = since.into_iter().find(|since| since.is_string()) {
                events[0].payload["workStartedAt"] = since.clone();
            }
            let attempt = get(tx, Table::Attempts, &old.attempt)?.unwrap_or_default();
            let meta = events[0].meta.clone();
            let notification = json!({
                "source": { "kind": "background_task" },
                "outcome": "updated",
                "summary": "Background activity updated",
            });
            events.push(Event::new(
                "message.updated",
                json!({
                    "id": message, "threadId": old.thread, "runId": run, "nodeId": format!("node:run:{name}"),
                    "role": "user", "text": "Background task completed.", "attachments": [],
                    "streaming": false, "createdBy": "agent", "creationSource": "provider",
                    "createdAt": now, "updatedAt": now, "notification": notification,
                }),
                meta.clone(),
            ));
            events.push(Event::new(
                "turn-item.updated",
                json!({
                    "id": ids::message_item(&message), "threadId": old.thread, "runId": run,
                    "nodeId": format!("node:run:{name}"), "providerThreadId": old.provider_thread,
                    "providerTurnId": null, "nativeItemRef": null, "parentItemId": null, "ordinal": 0,
                    "status": "completed", "title": null, "startedAt": now, "completedAt": now,
                    "updatedAt": now, "type": "notification", "source": notification["source"],
                    "outcome": "updated", "summary": notification["summary"],
                }),
                meta,
            ));
            for event in &mut events {
                if event.kind == "run-attempt.created" {
                    for name in ["nativeThreadId", "startedModes"] {
                        event.payload[name] = attempt[name].clone();
                    }
                }
                if matches!(event.kind, "run-attempt.created" | "node.updated") {
                    merge(&mut event.payload, &json!({ "status": "running", "startedAt": now }));
                }
            }
            if let Some(mut conversation) = get(tx, Table::ProviderThreads, &old.provider_thread)? {
                merge(&mut conversation, &json!({ "status": "active", "lastRunOrdinal": last + 1, "updatedAt": now }));
                events.push(Event::new(
                    "provider-thread.updated",
                    conversation,
                    json!({ "driver": old.driver, "providerInstanceId": old.instance }),
                ));
            }
            events::append(tx, &old.thread, None, events)?;
            let attempt = format!("run-attempt:{name}:1");
            Ok(Turn {
                run,
                run_ordinal: last + 1,
                native: format!("turn:{attempt}"),
                attempt,
                node: format!("node:run:{name}"),
                started_at: now,
                ordinal: old.ordinal + 1,
                ..old
            })
        })
        .await?;
    store(app, &turn.thread, vec![turn.record(&json!({}))]).await?;
    Ok(turn)
}
