//! What a stop of the server does to work. Nothing stays "working", a message that waits is held
//! until the person sends it, and the next start goes on with the turns that were cut off.

use super::Core;
use super::events::{self, Event, Table, get, leave_work, list};
use super::ids;
use super::runs::{self, End, text};
use super::titles;
use super::turn::{Turn, failure, merge};
use crate::App;
use crate::db::Failure;
use crate::time;
use rusqlite::{Connection, Transaction, params};
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

/// The turn of a run that may have lost its agent, as far as it is stored.
fn turn_of(tx: &Connection, thread: &str, run: &Value) -> Result<Turn, Failure> {
    use rusqlite::OptionalExtension;
    let attempt = text(run, "activeAttemptId").to_owned();
    let conversation =
        get(tx, Table::ProviderThreads, text(run, "providerThreadId"))?.unwrap_or_default();
    let known: Option<String> = tx
        .query_row(
            "SELECT payload_json FROM orchestration_v2_projection_provider_turns
             WHERE thread_id = ?1 AND run_attempt_id = ?2 ORDER BY ordinal DESC LIMIT 1",
            [thread, &attempt],
            |row| row.get(0),
        )
        .optional()?;
    let known: Value = known
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default();
    let driver = crate::agents::of(text(&conversation, "driver"));
    let driver = driver.map_or(super::accounts::CLAUDE, |agent| agent.driver);
    let cwd: Option<String> = tx
        .query_row(
            "SELECT json_extract(payload_json, '$.cwd') FROM orchestration_v2_projection_checkpoint_scopes
             WHERE thread_id = ?1 AND kind = 'root_run' LIMIT 1",
            [thread],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let native = known["nativeTurnRef"]["nativeId"]
        .as_str()
        .map(str::to_owned);
    // The id of the record decides, because Claude renames a turn at its end.
    let native = text(&known, "id")
        .rsplit_once(':')
        .map(|(_, part)| decode(part))
        .or(native)
        .unwrap_or_else(|| format!("turn:{attempt}"));
    Ok(Turn {
        thread: thread.to_owned(),
        run: text(run, "id").to_owned(),
        run_ordinal: run["ordinal"].as_i64().unwrap_or(1),
        native,
        attempt,
        node: text(run, "rootNodeId").to_owned(),
        driver,
        instance: text(run, "providerInstanceId").to_owned(),
        provider_thread: text(run, "providerThreadId").to_owned(),
        session: text(&conversation, "providerSessionId").to_owned(),
        cwd: cwd.unwrap_or_default(),
        started_at: known["startedAt"]
            .as_str()
            .map_or_else(time::now, str::to_owned),
        ordinal: known["ordinal"].as_i64().unwrap_or(1),
    })
}

fn decode(part: &str) -> String {
    let mut out = Vec::with_capacity(part.len());
    let mut rest = part.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let byte = after
            .get(..2)
            .filter(|_| first == b'%')
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        match byte {
            Some(byte) => {
                out.push(byte);
                rest = &after[2..];
            }
            None => {
                out.push(first);
                rest = after;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The turn of a run that did not end yet.
pub fn open_turn(tx: &Connection, thread: &str, run: &str) -> Result<Option<Turn>, Failure> {
    match get(tx, Table::Runs, run)?.filter(runs::is_active) {
        Some(run) => turn_of(tx, thread, &run).map(Some),
        None => Ok(None),
    }
}

/// Snapshots that still have to be taken, of one thread or of all.
pub fn open_captures(tx: &Connection, thread: Option<&str>) -> Result<Vec<Turn>, Failure> {
    let mut statement = tx.prepare_cached(
        "SELECT thread_id, json_extract(payload_json, '$.runId') FROM orchestration_v2_effect_outbox
         WHERE status IN ('pending', 'running') AND effect_type = 'checkpoint.capture'
           AND (?1 IS NULL OR thread_id = ?1) ORDER BY rowid",
    )?;
    let open: Vec<(String, String)> = statement
        .query_map([thread], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut turns = Vec::new();
    for (thread, run) in open {
        if let Some(run) = get(tx, Table::Runs, &run)? {
            turns.push(turn_of(tx, &thread, &run)?);
        }
    }
    Ok(turns)
}

/// Closes a run whose agent is gone. It does nothing when the run already ended.
pub async fn end_run(
    app: &App,
    thread: &str,
    run: &str,
    status: &'static str,
) -> Result<(), Failure> {
    let (thread, run) = (thread.to_owned(), run.to_owned());
    let turn = app.db.read(move |tx| open_turn(tx, &thread, &run)).await?;
    let Some(turn) = turn else { return Ok(()) };
    let why = (status == "failed").then(|| {
        failure(
            "transport_error",
            Some("server_restarted"),
            "The server stopped while this was running.",
        )
    });
    let end = End {
        status,
        failure: why,
        turn: json!({ "turnTokenUsage": { "usageScope": "main_agent", "usageStatus": "unavailable", "hasSubagents": false } }),
        conversation: json!({}),
    };
    runs::finish(app, &turn, end, Vec::new()).await
}

#[derive(Clone, Copy, PartialEq)]
enum When {
    /// The server stops in the usual way.
    Stop,
    /// The last server ended without that.
    Start,
}

impl When {
    fn verb(self) -> &'static str {
        match self {
            When::Stop => "shut down",
            When::Start => "restarted",
        }
    }
}

const GO_ON: &str = "Continue where you left off. Your last turn was cut short, so a command or other action it started may have finished or may still be running. Before you repeat one that changes state, confirm it did not take effect and is not still running; if you cannot tell, say so instead of repeating it.";
const CONTINUE: &str = "provider-runtime.continue";

/// A turn that takes the server down with it is not tried for ever.
const MOST_LOSSES: i64 = 3;

/// How long the first message of a thread, if it was never sent, may wait for the next start.
const FRESH_MS: i64 = 5 * 60 * 1000;

/// A project can have its own choice.
fn may_go_on(settings: &Value, thread: &Value) -> bool {
    let name = "continueThreadsAfterServerUpdate";
    let own = &settings["projectSettingsOverrides"][text(thread, "projectId")][name];
    let choice = if own.is_null() { &settings[name] } else { own };
    *choice != false
}

/// Before the agents are closed: writes down which turns are cut off, so that the next start goes
/// on with them.
pub async fn stop(app: &App) -> Result<(), Failure> {
    app.shared::<Core>().stopping.store(true, Ordering::Release);
    settle(app, When::Stop).await.map(|_| ())
}

/// Called once, before anyone can connect.
pub async fn recover(app: &App) -> Result<(), Failure> {
    let cut = settle(app, When::Start).await?;
    if cut > 0 {
        println!("The last stop cut off {cut} replies. Their threads can go on.");
    }
    let (captures, starts, continues) = app
        .db
        .read(|tx| {
            let mut statement = tx.prepare(
                "SELECT effect_type, thread_id, payload_json FROM orchestration_v2_effect_outbox
                 WHERE status = 'pending' AND effect_type IN ('checkpoint.capture', 'provider-turn.start', ?1) ORDER BY rowid",
            )?;
            let work: Vec<(String, String, String)> = statement
                .query_map([CONTINUE], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<Result<_, _>>()?;
            let (mut captures, mut starts, mut continues) = (Vec::new(), Vec::new(), Vec::new());
            for (kind, thread, payload) in work {
                let payload: Value = serde_json::from_str(&payload)?;
                if kind == CONTINUE {
                    continues.push((thread, payload));
                    continue;
                }
                let Some(run) = get(tx, Table::Runs, text(&payload, "runId"))? else {
                    continue;
                };
                if kind == "checkpoint.capture" {
                    captures.push(turn_of(tx, &thread, &run)?);
                } else if run["status"] == "starting" {
                    starts.push((thread, text(&run, "id").to_owned()));
                }
            }
            Ok((captures, starts, continues))
        })
        .await?;
    titles::left_over(app).await?;
    super::rewind::left_over(app).await?;
    for turn in captures {
        runs::after(app, turn);
    }
    for (thread, run) in starts {
        runs::start(app, &thread, &run);
    }
    for (thread, payload) in continues {
        if let Some(run) = go_on(app, &thread, &payload).await? {
            runs::start(app, &thread, &run);
        }
    }
    Ok(())
}

/// Settles every thread that was busy. Gives back how many replies were cut off.
async fn settle(app: &App, when: When) -> Result<usize, Failure> {
    let settings = app.settings.get();
    app.db
        .write(move |tx| {
            let mut statement = tx.prepare(
                "SELECT thread_id FROM orchestration_v2_projection_runs
                 WHERE status IN ('preparing', 'starting', 'running', 'waiting', 'queued')
                 UNION SELECT b.thread_id FROM orchestration_v2_projection_provider_session_bindings b
                   JOIN orchestration_v2_projection_provider_sessions s USING (provider_session_id)
                   WHERE s.status NOT IN ('stopped', 'error')",
            )?;
            let threads: Vec<String> = statement.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?;
            let mut cut = 0;
            for thread in threads {
                cut += settle_thread(tx, &thread, when, &settings)?;
            }
            let now = time::now();
            let why = format!("Cancelled because the server {} before the provider work completed.", when.verb());
            // Nobody knows what a program did with work that was handed to it.
            tx.execute(
                "UPDATE orchestration_v2_effect_outbox SET status = 'cancelled', updated_at = ?1, completed_at = ?1, last_error = ?2
                 WHERE status IN ('pending', 'running') AND effect_type NOT IN ('checkpoint.capture', ?3, ?4, ?5)
                   AND NOT (effect_type = 'provider-turn.start' AND EXISTS (
                     SELECT 1 FROM orchestration_v2_projection_runs r
                     WHERE r.run_id = json_extract(orchestration_v2_effect_outbox.payload_json, '$.runId') AND r.status = 'starting'))",
                params![now, why, CONTINUE, titles::WORK, super::rewind::WORK],
            )?;
            tx.execute(
                "UPDATE orchestration_v2_effect_outbox SET status = 'pending', updated_at = ?1 WHERE status = 'running'",
                [&now],
            )?;
            Ok(cut)
        })
        .await
}

/// Whether the start of a run is written down, and can still happen at the next start. The first
/// message of a thread must be new and never tried. A run that goes on after a restart has no
/// person who would send its message again, so it stays, but not for ever.
fn waits(tx: &Connection, run: &Value) -> Result<bool, Failure> {
    if !run["restartContinuationOfRunId"].is_null() {
        return Ok(tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM orchestration_v2_effect_outbox WHERE status IN ('pending', 'running')
               AND effect_type = 'provider-turn.start' AND json_extract(payload_json, '$.runId') = ?1 AND attempt_count <= ?2)",
            params![text(run, "id"), MOST_LOSSES],
            |row| row.get(0),
        )?);
    }
    if run["ordinal"] != 1 {
        return Ok(false);
    }
    let recent = time::iso(time::now_ms() - FRESH_MS);
    Ok(tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM orchestration_v2_effect_outbox WHERE status = 'pending' AND attempt_count = 0
           AND effect_type = 'provider-turn.start' AND json_extract(payload_json, '$.runId') = ?1 AND created_at > ?2)",
        [text(run, "id"), &recent],
        |row| row.get(0),
    )?)
}

fn settle_thread(
    tx: &Transaction,
    id: &str,
    when: When,
    settings: &Value,
) -> Result<usize, Failure> {
    let Some(thread) = get(tx, Table::Threads, id)? else {
        return Ok(0);
    };
    let goes_on = may_go_on(settings, &thread);
    let now = time::now();
    let (mut events, mut back, mut lost) = (Vec::new(), Vec::new(), Vec::new());
    for run in list(
        tx,
        Table::Runs,
        id,
        "AND status IN ('preparing', 'starting', 'running', 'waiting')",
    )? {
        let turn = turn_of(tx, id, &run)?;
        let unsent = run["status"] == "starting"
            && run["startedAt"].is_null()
            && get(tx, Table::ProviderTurns, &turn.id())?.is_none();
        if !unsent {
            lost.push((run, turn));
            continue;
        }
        if goes_on && waits(tx, &run)? {
            // Counted here, because one that takes the server down never gets to its end.
            if when == When::Start {
                tx.execute(
                    "UPDATE orchestration_v2_effect_outbox SET attempt_count = attempt_count + 1
                     WHERE effect_type = 'provider-turn.start' AND status IN ('pending', 'running')
                       AND json_extract(payload_json, '$.runId') = ?1",
                    [text(&run, "id")],
                )?;
            }
            continue;
        }
        let message = get(tx, Table::Messages, text(&run, "userMessageId"))?;
        if message.is_some_and(|message| message["createdBy"] == "user") {
            back.push(run);
        } else {
            lost.push((run, turn));
        }
    }
    let mut queued = list(tx, Table::Runs, id, "AND status = 'queued'")?;
    queued.sort_by_key(|run| run["queuePosition"].as_i64());
    let moved = !back.is_empty();
    for run in &back {
        let item = ids::message_item(text(run, "userMessageId"));
        if let Some(mut item) = get(tx, Table::Items, &item)? {
            merge(
                &mut item,
                &json!({ "inputIntent": "queued_turn", "status": "pending", "startedAt": null, "completedAt": null, "updatedAt": now }),
            );
            events.push(Event::new(
                "turn-item.updated",
                item,
                json!({ "runId": run["id"] }),
            ));
        }
    }
    // Work that waits stays, but a person has to say that it may start.
    for (index, mut run) in back.into_iter().chain(queued).enumerate() {
        if run["queueHeld"] == true && !moved {
            continue;
        }
        merge(&mut run, &json!({ "status": "queued", "queueHeld": true }));
        if moved {
            run["queuePosition"] = json!(index + 1);
        }
        let meta = json!({ "providerInstanceId": run["providerInstanceId"], "runId": run["id"] });
        events.push(Event::new("run.updated", run, meta));
    }
    let asked = close_requests(tx, id, when, &now, &mut events)?;
    let mut unread = Vec::new();
    for (run, turn) in &lost {
        end_lost(tx, run, turn, when, &asked, &mut events, &mut unread)?;
    }
    // What agents left running ended with them.
    let open = "AND (status = 'active'
        OR json_array_length(payload_json, '$.pendingBackgroundTasks') > 0)";
    for mut conversation in list(tx, Table::ProviderThreads, id, open)? {
        merge(
            &mut conversation,
            &json!({ "status": "idle", "pendingBackgroundTasks": [], "updatedAt": now }),
        );
        let meta = json!({ "driver": conversation["driver"], "providerInstanceId": conversation["providerInstanceId"] });
        events.push(Event::new("provider-thread.updated", conversation, meta));
    }
    events.extend(close_sessions(tx, id, &now)?);
    if !events.is_empty() {
        let name = if when == When::Stop {
            "shutdown"
        } else {
            "startup"
        };
        let command = format!("command:runtime-reconcile:{name}:{id}:{now}");
        let last = events::append(tx, id, Some(&command), events)?;
        events::write_receipt(
            tx,
            (&command, "provider-runtime.reconcile"),
            ("thread", id),
            Ok(last),
        )?;
    }
    for (run, _) in &lost {
        if goes_on && can_go_on(tx, &thread, run)? {
            let losses = losses(tx, run)? + i64::from(when == When::Start);
            let run = text(run, "id");
            tx.execute(
                "INSERT INTO orchestration_v2_effect_outbox (effect_id, command_id, thread_id, effect_type,
                   payload_json, status, attempt_count, available_at, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'pending', 0, ?6, ?6, ?6) ON CONFLICT(effect_id) DO NOTHING",
                params![
                    format!("effect:restart-continuation:{run}"),
                    format!("command:restart-prepare:{run}"),
                    id,
                    CONTINUE,
                    json!({ "type": CONTINUE, "sourceRunId": run, "processLossCount": losses }).to_string(),
                    now
                ],
            )?;
        }
    }
    for message in unread {
        queue_again(tx, &thread, &message, true)?;
    }
    Ok(lost.len())
}

/// A question stays open: its answer goes to the agent as a message. An approval cannot be given
/// any more, because the program that asked is gone. Gives back the steps of the questions.
fn close_requests(
    tx: &Connection,
    thread: &str,
    when: When,
    now: &str,
    events: &mut Vec<Event>,
) -> Result<Vec<Value>, Failure> {
    let mut asked = Vec::new();
    for mut request in list(tx, Table::Requests, thread, "AND status = 'pending'")? {
        let by_message = request["responseCapability"]["type"] == "message";
        if by_message || request["kind"] == "user_input" {
            asked.push(request["nodeId"].clone());
        }
        if by_message {
            continue;
        }
        if request["kind"] == "user_input" {
            request["responseCapability"] = json!({ "type": "message" });
        } else {
            let why = format!(
                "The server {} before this runtime request was resolved.",
                when.verb()
            );
            merge(
                &mut request,
                &json!({
                    "status": if when == When::Start { "expired" } else { "cancelled" },
                    "responseCapability": { "type": "not_resumable", "reason": why }, "resolvedAt": now,
                }),
            );
        }
        let meta = json!({ "nodeId": request["nodeId"] });
        events.push(Event::new("runtime-request.updated", request, meta));
    }
    Ok(asked)
}

fn end_lost(
    tx: &Connection,
    run: &Value,
    turn: &Turn,
    when: When,
    asked: &[Value],
    events: &mut Vec<Event>,
    unread: &mut Vec<String>,
) -> Result<(), Failure> {
    let now = time::now();
    let end = json!({ "status": "cancelled", "completedAt": now });
    let mut run = run.clone();
    merge(&mut run, &end);
    run["queuePosition"] = Value::Null;
    events.push(Event::new("run.updated", run, turn.run_meta()));
    if let Some(mut attempt) = get(tx, Table::Attempts, &turn.attempt)? {
        merge(&mut attempt, &end);
        events.push(Event::new("run-attempt.updated", attempt, turn.run_meta()));
    }
    let of_run = |table| -> Result<Vec<Value>, Failure> {
        let mut rows = list(
            tx,
            table,
            &turn.thread,
            "AND status IN ('pending', 'running', 'waiting')",
        )?;
        rows.retain(|row| row["runId"] == turn.run.as_str());
        Ok(rows)
    };
    for mut node in of_run(Table::Nodes)? {
        // The card of an open question keeps waiting for its answer.
        if !asked.contains(&node["id"]) {
            merge(&mut node, &end);
            let meta = json!({ "providerInstanceId": turn.instance, "runId": turn.run, "nodeId": node["id"] });
            events.push(Event::new("node.updated", node, meta));
        }
    }
    if let Some(mut record) =
        get(tx, Table::ProviderTurns, &turn.id())?.filter(|turn| turn["status"] == "running")
    {
        merge(&mut record, &end);
        events.push(Event::new("provider-turn.updated", record, turn.run_meta()));
    }
    for mut item in of_run(Table::Items)? {
        if item["type"] == "user_message" {
            // Sent into the turn, but the agent never said that it read it.
            unread.push(text(&item, "messageId").to_owned());
            continue;
        }
        if asked.contains(&item["nodeId"]) {
            continue;
        }
        let meta = json!({ "providerInstanceId": turn.instance, "runId": turn.run, "nodeId": item["nodeId"] });
        merge(&mut item, &end);
        item["updatedAt"] = json!(now);
        if item["type"] == "assistant_message" {
            item["streaming"] = json!(false);
            // Codex has no message while its text streams, so here it is written whole.
            let message = json!({
                "createdBy": "agent", "creationSource": "provider", "id": item["messageId"], "threadId": turn.thread,
                "runId": turn.run, "nodeId": item["nodeId"], "role": "assistant", "text": item["text"], "attachments": [],
                "streaming": false, "createdAt": item["startedAt"], "updatedAt": now,
            });
            events.push(Event::new("message.updated", message, meta.clone()));
        }
        events.push(Event::new("turn-item.updated", item, meta));
    }
    let title = if when == When::Stop {
        "Server shut down"
    } else {
        "Server restarted"
    };
    events.push(Event::new(
        "turn-item.updated",
        json!({
            "id": ids::signal(&turn.run, "server-recovery"), "threadId": turn.thread, "runId": turn.run,
            "nodeId": turn.node, "providerThreadId": turn.provider_thread, "providerTurnId": null,
            "nativeItemRef": null, "parentItemId": null, "ordinal": 0, "status": "completed", "title": title,
            "startedAt": now, "completedAt": now, "updatedAt": now, "type": "system_notice",
            "message": format!("Cancelled because the server {} before the provider work completed.", when.verb()),
        }),
        turn.run_meta(),
    ));
    Ok(())
}

/// The programs of this server are gone or go now, whatever the records say.
fn close_sessions(tx: &Connection, thread: &str, now: &str) -> Result<Vec<Event>, Failure> {
    let mut statement = tx.prepare_cached(
        "SELECT s.payload_json FROM orchestration_v2_projection_provider_session_bindings b
         JOIN orchestration_v2_projection_provider_sessions s USING (provider_session_id)
         WHERE b.thread_id = ?1 AND s.status NOT IN ('stopped', 'error')",
    )?;
    let sessions: Vec<String> = statement
        .query_map([thread], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let mut events = Vec::new();
    for session in sessions {
        let mut session: Value = serde_json::from_str(&session)?;
        merge(
            &mut session,
            &json!({ "status": "stopped", "lastError": null, "updatedAt": now }),
        );
        if let Some(session) = session.as_object_mut() {
            session.remove("startupPhase");
        }
        let meta = json!({ "driver": session["driver"], "providerInstanceId": session["providerInstanceId"], "cleanup": true });
        events.push(Event::new("provider-session.updated", session, meta));
    }
    Ok(events)
}

/// How often the turn that this run continues took the server down before.
fn losses(tx: &Connection, run: &Value) -> Result<i64, Failure> {
    let Some(before) = run["restartContinuationOfRunId"].as_str() else {
        return Ok(0);
    };
    Ok(tx.query_row(
        "SELECT coalesce(max(json_extract(payload_json, '$.processLossCount')), 0)
         FROM orchestration_v2_effect_outbox WHERE effect_id = ?1",
        [format!("effect:restart-continuation:{before}")],
        |row| row.get(0),
    )?)
}

/// Whether a person asked to stop a run.
pub fn stop_asked(tx: &Connection, run: &str) -> Result<bool, Failure> {
    Ok(get(tx, Table::Items, &ids::signal(run, "interrupt-request"))?.is_some())
}

/// Only a turn that really ran, that nobody stopped and that waits for no approval goes on.
fn can_go_on(tx: &Connection, thread: &Value, run: &Value) -> Result<bool, Failure> {
    let resting = !thread["archivedAt"].is_null()
        || !thread["deletedAt"].is_null()
        || thread["settledOverride"] == "settled"
        || thread["snoozedUntil"]
            .as_str()
            .is_some_and(|until| until > time::now().as_str());
    let stopped = stop_asked(tx, text(run, "id"))?;
    if resting
        || stopped
        || run["startedAt"].is_null()
        || thread["providerInstanceId"] != run["providerInstanceId"]
    {
        return Ok(false);
    }
    let turn = turn_of(tx, text(thread, "id"), run)?;
    if get(tx, Table::ProviderTurns, &turn.id())?.is_none_or(|turn| turn["status"] != "cancelled") {
        return Ok(false);
    }
    let requests = list(tx, Table::Requests, &turn.thread, "")?;
    Ok(!requests.iter().any(|request| {
        request["providerTurnId"] == turn.id()
            && request["responseCapability"]["type"] == "not_resumable"
    }))
}

/// A run for `message`, after all others of the thread.
fn new_run(
    tx: &Transaction,
    thread: &Value,
    before: &Value,
    message: &str,
    status: &str,
) -> Result<(Vec<Event>, Value), Failure> {
    let id = text(thread, "id");
    let (last, waiting): (i64, i64) = tx.query_row(
        "SELECT max(ordinal), coalesce(max(iif(status = 'queued', json_extract(payload_json, '$.queuePosition'), 0)), 0)
         FROM orchestration_v2_projection_runs WHERE thread_id = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let new = super::commands::NewRun {
        thread: id,
        ordinal: last + 1,
        selection: &before["modelSelection"],
        instance: text(before, "providerInstanceId"),
        conversation: text(before, "providerThreadId"),
        message,
        status,
        queue_position: (status == "queued").then_some(waiting + 1),
        now: &time::now(),
    };
    let (events, _, _) = new.events(tx, "")?;
    let run = events[0].payload.clone();
    Ok((events, run))
}

/// A message that the agent never read gets a run of its own, behind what waited already when it
/// was sent. With `held`, a person has to say that it may start.
fn queue_again(tx: &Transaction, thread: &Value, message: &str, held: bool) -> Result<(), Failure> {
    let Some(mut stored) = get(tx, Table::Messages, message)? else {
        return Ok(());
    };
    let Some(before) = get(tx, Table::Runs, text(&stored, "runId"))? else {
        return Ok(());
    };
    let now = time::now();
    let mut queued = list(tx, Table::Runs, text(thread, "id"), "AND status = 'queued'")?;
    queued.sort_by_key(|run| run["queuePosition"].as_i64());
    let sent = text(&stored, "createdAt").to_owned();
    let place = queued
        .iter()
        .take_while(|run| text(run, "requestedAt") <= sent.as_str())
        .count();
    let (mut events, mut run) = new_run(tx, thread, &before, message, "queued")?;
    run["queuePosition"] = json!(place + 1);
    if held || queued.iter().any(|run| run["queueHeld"] == true) {
        run["queueHeld"] = json!(true);
    }
    let meta = events[0].meta.clone();
    events[0].payload = run.clone();
    for (index, mut later) in queued.into_iter().enumerate().skip(place) {
        later["queuePosition"] = json!(index + 2);
        let meta =
            json!({ "providerInstanceId": later["providerInstanceId"], "runId": later["id"] });
        events.push(Event::new("run.updated", later, meta));
    }
    merge(
        &mut stored,
        &json!({ "runId": run["id"], "nodeId": run["rootNodeId"], "updatedAt": now }),
    );
    events.push(Event::new("message.updated", stored, meta.clone()));
    if let Some(mut row) = get(tx, Table::Items, &ids::message_item(message))? {
        merge(
            &mut row,
            &json!({
                "runId": run["id"], "nodeId": run["rootNodeId"], "providerThreadId": run["providerThreadId"],
                "providerTurnId": null, "inputIntent": "queued_turn", "status": "pending", "startedAt": null,
                "completedAt": null, "updatedAt": now,
            }),
        );
        events.push(Event::new("turn-item.updated", row, meta));
    }
    events::append(tx, text(thread, "id"), None, events).map(|_| ())
}

/// The messages that were sent into a run that ended without reading them. They come next, but
/// after a stop they are dropped, and the thread says so.
pub fn place_unread(tx: &Transaction, thread: &str, run: &Value) -> Result<(), Failure> {
    let (Some(thread), run_id) = (get(tx, Table::Threads, thread)?, text(run, "id")) else {
        return Ok(());
    };
    let id = text(&thread, "id");
    let mut rows = list(
        tx,
        Table::Items,
        id,
        "AND status = 'pending' AND type = 'user_message'",
    )?;
    rows.retain(|row| row["runId"] == run_id);
    rows.sort_by_key(|row| row["ordinal"].as_i64());
    let stopped = stop_asked(tx, run_id)?;
    for mut row in rows {
        let message = text(&row, "messageId").to_owned();
        if !stopped {
            queue_again(tx, &thread, &message, false)?;
            continue;
        }
        let now = time::now();
        let meta = json!({ "providerInstanceId": run["providerInstanceId"], "runId": run_id, "nodeId": row["nodeId"] });
        let notice = json!({
            "id": ids::signal(run_id, &format!("unread-steer:{message}")), "threadId": id, "runId": run_id,
            "nodeId": row["nodeId"], "providerThreadId": row["providerThreadId"],
            "providerTurnId": row["providerTurnId"], "nativeItemRef": null, "parentItemId": null, "ordinal": 0,
            "type": "system_notice", "status": "completed", "title": "Steer delivery not confirmed",
            "message": format!("The agent did not confirm reading your steer before Stop. It may not have been delivered. Resend it if needed: \"{}\"", text(&row, "text")),
            "startedAt": now, "completedAt": now, "updatedAt": now,
        });
        merge(
            &mut row,
            &json!({ "status": "cancelled", "completedAt": now, "updatedAt": now }),
        );
        let events = vec![
            Event::new("turn-item.updated", row, meta.clone()),
            Event::new("turn-item.updated", notice, meta),
        ];
        events::append(tx, id, None, events)?;
    }
    Ok(())
}

/// Tells the agent to go on with a turn that a restart cut off. Gives back the new run.
async fn go_on(app: &App, thread: &str, payload: &Value) -> Result<Option<String>, Failure> {
    let (id, source) = (thread.to_owned(), text(payload, "sourceRunId").to_owned());
    let settings = app.settings.get();
    let few = payload["processLossCount"].as_i64().unwrap_or(0) <= MOST_LOSSES;
    app.db
        .write(move |tx| {
            let effect = format!("effect:restart-continuation:{source}");
            let now = time::now();
            tx.execute(
                "UPDATE orchestration_v2_effect_outbox SET status = 'succeeded', attempt_count = attempt_count + 1,
                   updated_at = ?1, completed_at = ?1 WHERE effect_id = ?2",
                [&now, &effect],
            )?;
            let (Some(thread), Some(run)) = (get(tx, Table::Threads, &id)?, get(tx, Table::Runs, &source)?) else {
                return Ok(None);
            };
            let message = format!("message:restart-continuation:{source}");
            // The person may have written, stopped or put the thread away in the meantime.
            let ordinal = run["ordinal"].as_i64();
            let newer = list(tx, Table::Runs, &id, "AND status <> 'queued'")?
                .iter()
                .any(|other| runs::is_active(other) || (other["ordinal"].as_i64() > ordinal && !other["startedAt"].is_null()));
            if !(few && may_go_on(&settings, &thread))
                || newer
                || run["status"] != "cancelled"
                || !can_go_on(tx, &thread, &run)?
                || get(tx, Table::Messages, &message)?.is_some()
            {
                return Ok(None);
            }
            let (mut events, mut next) = new_run(tx, &thread, &run, &message, "starting")?;
            let since = [&run["workStartedAt"], &run["startedAt"]];
            next["restartContinuationOfRunId"] = json!(source);
            next["workStartedAt"] = since.into_iter().find(|since| !since.is_null()).cloned().unwrap_or_default();
            events[0].payload = next.clone();
            let meta = events[0].meta.clone();
            if let Some(mut conversation) = get(tx, Table::ProviderThreads, text(&run, "providerThreadId"))? {
                merge(&mut conversation, &json!({ "lastRunOrdinal": next["ordinal"], "updatedAt": now }));
                let meta = json!({ "driver": conversation["driver"], "providerInstanceId": conversation["providerInstanceId"] });
                events.insert(0, Event::new("provider-thread.updated", conversation, meta));
            }
            let news = json!({
                "source": { "kind": "system" }, "outcome": "updated",
                "summary": "Slop Factory restarted and resumed this turn", "detail": GO_ON,
            });
            let stored = json!({
                "notification": news, "createdBy": "agent", "creationSource": "server", "id": message, "threadId": id,
                "runId": next["id"], "nodeId": next["rootNodeId"], "role": "user", "text": GO_ON, "attachments": [],
                "streaming": false, "createdAt": now, "updatedAt": now,
            });
            let mut row = json!({
                "id": ids::message_item(&message), "threadId": id, "runId": next["id"], "nodeId": next["rootNodeId"],
                "providerThreadId": next["providerThreadId"], "providerTurnId": null, "nativeItemRef": null,
                "parentItemId": null, "ordinal": 0, "status": "completed", "title": null, "startedAt": now,
                "completedAt": now, "updatedAt": now, "type": "notification",
            });
            merge(&mut row, &news);
            events.push(Event::new("message.updated", stored, meta.clone()));
            events.push(Event::new("turn-item.updated", row, meta));
            let command = format!("command:restart-continuation:{source}");
            let last = events::append(tx, &id, Some(&command), events)?;
            events::write_receipt(tx, (&command, "message.dispatch"), ("thread", &id), Ok(last))?;
            let next = text(&next, "id").to_owned();
            leave_work(tx, &id, &command, "provider-turn.start", &next, &[])?;
            Ok(Some(next))
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn reads_an_encoded_part_of_an_id() {
        assert_eq!(decode("turn%3Arun-attempt%3Aa%3A1"), "turn:run-attempt:a:1");
        assert_eq!(decode("100%"), "100%");
    }
}
