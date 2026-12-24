//! What happens to work when the server stops: nothing stays "working", nothing that waits is lost,
//! and the next start goes on with the turns that were cut off. As the original does it.

use crate::App;
use crate::commands::{self, LIVE};
use crate::db::Failure;
use crate::engine;
use crate::events::{self, Event, record, records, text};
use crate::time::{self, part};
use crate::turn::{Scope, Write, merge};
use rusqlite::Transaction;
use serde_json::{Value, json};
use std::collections::HashMap;

const GO_ON: &str = "Continue where you left off. Your last turn was cut short, so a command or other action it started may have finished or may still be running. Before you repeat one that changes state, confirm it did not take effect and is not still running; if you cannot tell, say so instead of repeating it.";

/// A turn that takes the server down with it is not tried for ever.
const MOST_LOSSES: i64 = 3;

/// How long a first message that was never sent may wait for the next start.
const FRESH_MS: i64 = 5 * 60 * 1000;

#[derive(Clone, Copy, PartialEq)]
pub enum When {
    /// The server stops in the usual way.
    Stop,
    /// The last run of the server ended without that.
    Start,
}

impl When {
    fn verb(self) -> &'static str {
        if self == When::Stop {
            "shut down"
        } else {
            "restarted"
        }
    }
}

/// Settles every thread that was busy. Returns how many replies were cut off.
pub async fn settle(app: &App, when: When) -> Result<usize, Failure> {
    let goes_on = app.settings.get()["continueThreadsAfterServerUpdate"] != false;
    app.db
        .write(move |transaction| {
            let mut statement = transaction.prepare(&format!(
                "SELECT thread_id FROM orchestration_v2_projection_runs WHERE {LIVE} OR status = 'queued'
                 UNION SELECT b.thread_id FROM orchestration_v2_projection_provider_session_bindings b
                   JOIN orchestration_v2_projection_provider_sessions s USING (provider_session_id)
                   WHERE s.status NOT IN ('stopped', 'error')",
            ))?;
            let threads: Vec<String> = statement
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            drop(statement);
            let mut cut = 0;
            for thread in threads {
                cut += settle_thread(transaction, &thread, when, goes_on)?;
            }
            let now = time::now();
            let words = format!(
                "Cancelled because the server {} before the provider work completed.",
                when.verb()
            );
            // Nobody knows what a program did with work that was handed to it.
            transaction.execute(
                "UPDATE orchestration_v2_effect_outbox SET status = 'cancelled', updated_at = ?1, completed_at = ?1, last_error = ?2
                 WHERE status IN ('pending', 'running') AND (status = 'running' OR effect_type <> 'provider-turn.start')
                   AND effect_type NOT IN ('checkpoint.capture', 'queue.advance', 'provider-runtime.continue')",
                [&now, &words],
            )?;
            transaction.execute(
                "UPDATE orchestration_v2_effect_outbox SET status = 'pending', updated_at = ?1 WHERE status = 'running'",
                [&now],
            )?;
            Ok(cut)
        })
        .await
}

/// A run's start that is written down but was never handed to a program.
fn waits(transaction: &Transaction, run: &Value) -> Result<bool, Failure> {
    let recent = time::iso(time::now_ms() - FRESH_MS);
    Ok(transaction
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM orchestration_v2_effect_outbox WHERE status = 'pending' AND attempt_count = 0
               AND effect_type = 'provider-turn.start' AND json_extract(payload_json, '$.runId') = ?1 AND created_at > ?2)",
        )?
        .query_row([text(run, "id"), &recent], |row| row.get(0))?)
}

fn settle_thread(
    transaction: &Transaction,
    thread_id: &str,
    when: When,
    goes_on: bool,
) -> Result<usize, Failure> {
    let Some(thread) = record(transaction, "threads", thread_id)? else {
        return Ok(0);
    };
    let now = time::now();
    let command = format!(
        "command:runtime-reconcile:{}:{thread_id}:{now}",
        if when == When::Stop {
            "shutdown"
        } else {
            "startup"
        }
    );
    let mut events: Vec<Event> = Vec::new();
    let mut back: Vec<Value> = Vec::new();
    let mut lost: Vec<(Value, Scope)> = Vec::new();
    for run in records(transaction, "runs", thread_id, LIVE, "")? {
        let Some(scope) = commands::scope(transaction, &run)? else {
            continue;
        };
        let unsent = run["status"] == "starting"
            && run["startedAt"].is_null()
            && records(
                transaction,
                "provider_turns",
                thread_id,
                "run_attempt_id = ?2",
                &scope.attempt,
            )?
            .is_empty();
        if !unsent {
            lost.push((run, scope));
            continue;
        }
        // The very first message of a thread is simply sent at the next start.
        if goes_on && run["ordinal"] == 1 && waits(transaction, &run)? {
            continue;
        }
        let message = record(transaction, "messages", text(&run, "userMessageId"))?;
        if message.is_some_and(|message| message["createdBy"] == "user") {
            back.push(run);
        } else {
            lost.push((run, scope));
        }
    }
    let queued = records(
        transaction,
        "runs",
        thread_id,
        "status = 'queued' ORDER BY json_extract(payload_json, '$.queuePosition'), ordinal",
        "",
    )?;
    let moved = !back.is_empty();
    for run in &back {
        let id = format!("turn-item:message:{}", part(text(run, "userMessageId")));
        if let Some(mut item) = record(transaction, "turn_items", &id)? {
            merge(
                &mut item,
                &json!({ "inputIntent": "queued_turn", "status": "pending", "startedAt": null, "completedAt": null, "updatedAt": now }),
            );
            let mut event = Event::new("turn-item.updated", thread_id, item);
            event.run = Some(text(run, "id").to_owned());
            events.push(event);
        }
    }
    // Work that waits stays, but a person has to say that it may start.
    for (index, mut run) in back.into_iter().chain(queued).enumerate() {
        if run["queueHeld"] == true && !moved {
            continue;
        }
        merge(&mut run, &json!({ "status": "queued", "queueHeld": true }));
        if moved {
            run["queuePosition"] = (index + 1).into();
        }
        let mut event = commands::run_event("run.updated", &run);
        event.node = None;
        events.push(event);
    }
    close_requests(transaction, thread_id, when, &now, &mut events)?;
    let mut unread = Vec::new();
    for (run, scope) in &lost {
        end_run(
            transaction,
            run,
            scope,
            when,
            &now,
            &mut events,
            &mut unread,
        )?;
    }
    for mut provider_thread in records(
        transaction,
        "provider_threads",
        thread_id,
        "status = 'active'",
        "",
    )? {
        merge(
            &mut provider_thread,
            &json!({ "status": "idle", "pendingBackgroundTasks": [], "updatedAt": now }),
        );
        events.push(of_provider(
            "provider-thread.updated",
            thread_id,
            provider_thread,
        ));
    }
    let mut statement = transaction.prepare_cached(
        "SELECT s.payload_json FROM orchestration_v2_projection_provider_session_bindings b
         JOIN orchestration_v2_projection_provider_sessions s USING (provider_session_id)
         WHERE b.thread_id = ?1 AND s.status NOT IN ('stopped', 'error')",
    )?;
    let sessions: Vec<String> = statement
        .query_map([thread_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    for json in sessions {
        let mut session: Value = serde_json::from_str(&json)?;
        merge(
            &mut session,
            &json!({ "status": "stopped", "updatedAt": now, "lastError": null }),
        );
        events.push(of_provider("provider-session.updated", thread_id, session));
    }
    if !events.is_empty() {
        let sequence = events::store(transaction, Some(&command), events)?;
        events::accept(
            transaction,
            &command,
            "provider-runtime.reconcile",
            ("thread", thread_id),
            Ok(sequence),
        )?;
    }
    for (run, _) in &lost {
        if goes_on && may_go_on(transaction, &thread, run)? {
            let before = losses(transaction, run)?;
            let run = text(run, "id");
            events::effect(
                transaction,
                &format!("effect:restart-continuation:{run}"),
                &format!("command:restart-prepare:{run}"),
                thread_id,
                "provider-runtime.continue",
                json!({ "sourceRunId": run, "processLossCount": before + i64::from(when == When::Start) }),
            )?;
        }
    }
    for message in unread {
        queue_again(transaction, thread_id, &message)?;
    }
    Ok(lost.len())
}

fn of_provider(kind: &'static str, thread: &str, payload: Value) -> Event {
    Event {
        driver: payload["driver"].as_str().map(str::to_owned),
        instance: payload["providerInstanceId"].as_str().map(str::to_owned),
        ..Event::new(kind, thread, payload)
    }
}

/// A question stays open: its answer goes to the agent as a message. An approval cannot be given
/// any more, because the program that asked is gone.
fn close_requests(
    transaction: &Transaction,
    thread: &str,
    when: When,
    now: &str,
    events: &mut Vec<Event>,
) -> Result<(), Failure> {
    for mut request in records(
        transaction,
        "runtime_requests",
        thread,
        "status = 'pending'",
        "",
    )? {
        if request["responseCapability"]["type"] == "message" {
            continue;
        }
        if request["kind"] == "user_input" {
            request["responseCapability"] = json!({ "type": "message" });
        } else {
            let reason = format!(
                "The server {} before this runtime request was resolved.",
                when.verb()
            );
            merge(
                &mut request,
                &json!({
                    "status": if when == When::Start { "expired" } else { "cancelled" },
                    "responseCapability": { "type": "not_resumable", "reason": reason },
                    "resolvedAt": now,
                }),
            );
        }
        let mut event = Event::new("runtime-request.updated", thread, request);
        event.node = event.payload["nodeId"].as_str().map(str::to_owned);
        events.push(event);
    }
    Ok(())
}

fn end_run(
    transaction: &Transaction,
    run: &Value,
    scope: &Scope,
    when: When,
    now: &str,
    events: &mut Vec<Event>,
    unread: &mut Vec<String>,
) -> Result<(), Failure> {
    let ended = json!({ "status": "cancelled", "completedAt": now });
    let mut writes = Vec::new();
    let mut fields = ended.clone();
    fields["queuePosition"] = Value::Null;
    writes.push(scope.patch("run.updated", &scope.run, fields));
    writes.push(scope.patch("run-attempt.updated", &scope.attempt, ended.clone()));
    // The card of an open question keeps waiting for its answer.
    let asks: Vec<Value> = records(
        transaction,
        "runtime_requests",
        &scope.thread,
        "status = 'pending' AND kind = 'user_input'",
        "",
    )?;
    let asks = |node: &Value| asks.iter().any(|request| request["nodeId"] == *node);
    let open = "status IN ('pending', 'running', 'waiting') AND run_id = ?2";
    for node in records(transaction, "nodes", &scope.thread, open, &scope.run)? {
        if !asks(&node["id"]) {
            writes.push(scope.patch("node.updated", text(&node, "id"), ended.clone()));
        }
    }
    for turn in records(
        transaction,
        "provider_turns",
        &scope.thread,
        "status IN ('pending', 'running') AND run_attempt_id = ?2",
        &scope.attempt,
    )? {
        writes.push(scope.patch("provider-turn.updated", text(&turn, "id"), ended.clone()));
    }
    let mut stopped = ended.clone();
    stopped["updatedAt"] = now.into();
    for item in records(transaction, "turn_items", &scope.thread, open, &scope.run)? {
        if item["type"] == "user_message" {
            // Sent into the turn, but the agent never said that it read it.
            unread.push(text(&item, "messageId").to_owned());
            continue;
        }
        if asks(&item["nodeId"]) {
            continue;
        }
        let mut fields = stopped.clone();
        if item.get("streaming").is_some() {
            fields["streaming"] = false.into();
        }
        if item["type"] == "assistant_message" {
            // Codex keeps no message while its text streams, so here it is written whole.
            writes.push(Write::Event(scope.event(
                "message.updated",
                item["nodeId"].as_str(),
                json!({
                    "createdBy": "agent", "creationSource": "provider", "id": item["messageId"], "threadId": scope.thread,
                    "runId": scope.run, "nodeId": item["nodeId"], "role": "assistant", "text": item["text"], "attachments": [],
                    "streaming": false, "createdAt": item["startedAt"], "updatedAt": now,
                }),
            )));
        }
        writes.push(scope.patch("turn-item.updated", text(&item, "id"), fields));
    }
    let title = if when == When::Stop {
        "Server shut down"
    } else {
        "Server restarted"
    };
    writes.push(Write::Event(scope.event("turn-item.updated", None, json!({
        "id": format!("turn-item:run:{}:signal:server-recovery", part(&scope.run)),
        "threadId": scope.thread, "runId": scope.run, "nodeId": scope.root, "providerThreadId": run["providerThreadId"],
        "providerTurnId": null, "nativeItemRef": null, "parentItemId": null, "ordinal": 0, "status": "completed",
        "title": title, "startedAt": now, "completedAt": now, "updatedAt": now, "type": "system_notice",
        "message": format!("Cancelled because the server {} before the provider work completed.", when.verb()),
    }))));
    events.extend(scope.resolve(transaction, writes)?);
    Ok(())
}

/// How often the turn that this run continues took the server down before.
fn losses(transaction: &Transaction, run: &Value) -> Result<i64, Failure> {
    let Some(before) = run["restartContinuationOfRunId"].as_str() else {
        return Ok(0);
    };
    Ok(transaction
        .prepare_cached(
            "SELECT coalesce(max(json_extract(payload_json, '$.processLossCount')), 0) FROM orchestration_v2_effect_outbox WHERE effect_id = ?1",
        )?
        .query_row([format!("effect:restart-continuation:{before}")], |row| row.get(0))?)
}

fn asked_to_stop(transaction: &Transaction, run: &Value) -> Result<bool, Failure> {
    let id = format!(
        "turn-item:run:{}:signal:interrupt-request",
        part(text(run, "id"))
    );
    Ok(record(transaction, "turn_items", &id)?.is_some())
}

/// Only a turn that really ran, that nobody stopped and that waits for no approval goes on.
fn may_go_on(transaction: &Transaction, thread: &Value, run: &Value) -> Result<bool, Failure> {
    let resting = ["archivedAt", "deletedAt"]
        .iter()
        .any(|field| !thread[*field].is_null())
        || thread["settledOverride"] == "settled"
        || thread["snoozedUntil"]
            .as_str()
            .is_some_and(|until| until > time::now().as_str());
    if resting
        || run["startedAt"].is_null()
        || thread["providerInstanceId"] != run["providerInstanceId"]
        || asked_to_stop(transaction, run)?
    {
        return Ok(false);
    }
    let turns = records(
        transaction,
        "provider_turns",
        text(thread, "id"),
        "run_attempt_id = ?2",
        text(run, "activeAttemptId"),
    )?;
    let Some(turn) = turns.iter().find(|turn| turn["status"] == "cancelled") else {
        return Ok(false);
    };
    let blocked = records(
        transaction,
        "runtime_requests",
        text(thread, "id"),
        "provider_turn_id = ?2 AND (status = 'pending' AND json_extract(payload_json, '$.responseCapability.type') <> 'message'
           OR json_extract(payload_json, '$.responseCapability.type') = 'not_resumable')",
        text(turn, "id"),
    )?;
    Ok(blocked.is_empty())
}

fn queue_again(transaction: &Transaction, thread: &str, message: &str) -> Result<(), Failure> {
    let (Some(mut owner), Some(stored)) = (
        record(transaction, "threads", thread)?,
        record(transaction, "messages", message)?,
    ) else {
        return Ok(());
    };
    let drivers = drivers_of(transaction, thread)?;
    let mut extra = json!({});
    if let Some(context) = stored.get("context") {
        extra["context"] = context.clone();
    }
    let selection = owner["modelSelection"].clone();
    let (mut events, _) = commands::new_run(
        transaction,
        &drivers,
        &mut owner,
        commands::NewRun {
            message,
            text: text(&stored, "text"),
            attachments: &stored["attachments"],
            created_by: text(&stored, "createdBy"),
            source: text(&stored, "creationSource"),
            selection,
            status: "queued",
            explicit_queue: false,
            extra,
        },
        &time::now(),
    )?;
    for event in &mut events {
        if event.kind == "run.created" {
            event.payload["queueHeld"] = true.into();
        }
    }
    events::store(transaction, None, events)?;
    Ok(())
}

/// The kind of agent behind each account this thread used. The settings may have changed since.
fn drivers_of(transaction: &Transaction, thread: &str) -> Result<commands::Drivers, Failure> {
    let mut out = HashMap::new();
    for known in records(transaction, "provider_threads", thread, "1", "")? {
        let driver = if known["driver"] == crate::accounts::CODEX {
            crate::accounts::CODEX
        } else {
            crate::accounts::CLAUDE
        };
        out.insert(text(&known, "providerInstanceId").to_owned(), driver);
    }
    Ok(out)
}

/// Tells the agent to go on with a turn that a restart cut off.
pub async fn go_on(app: &App, thread: &str, payload: &Value) -> Result<(), Failure> {
    let (thread, source) = (thread.to_owned(), text(payload, "sourceRunId").to_owned());
    let losses = payload["processLossCount"].as_i64().unwrap_or(0);
    if app.settings.get()["continueThreadsAfterServerUpdate"] == false || losses > MOST_LOSSES {
        return Ok(());
    }
    app.db
        .write(move |transaction| {
            let (Some(mut owner), Some(run)) = (
                record(transaction, "threads", &thread)?,
                record(transaction, "runs", &source)?,
            ) else {
                return Ok(());
            };
            let message = format!("message:restart-continuation:{source}");
            // The person may have written, stopped or put the thread away in the meantime.
            let newer = !records(
                transaction,
                "runs",
                &thread,
                "status <> 'queued' AND ordinal > (SELECT ordinal FROM orchestration_v2_projection_runs WHERE run_id = ?2)
                   AND json_extract(payload_json, '$.startedAt') IS NOT NULL",
                &source,
            )?
            .is_empty();
            let busy = !records(transaction, "runs", &thread, LIVE, "")?.is_empty();
            if newer || busy || run["status"] != "cancelled" || !may_go_on(transaction, &owner, &run)?
                || record(transaction, "messages", &message)?.is_some()
            {
                return Ok(());
            }
            let drivers = drivers_of(transaction, &thread)?;
            let command = format!("command:restart-continuation:{source}");
            let now = time::now();
            let (mut events, next) = commands::new_run(
                transaction,
                &drivers,
                &mut owner,
                commands::NewRun {
                    message: &message,
                    text: GO_ON,
                    attachments: &json!([]),
                    created_by: "agent",
                    source: "server",
                    selection: run["modelSelection"].clone(),
                    status: "starting",
                    explicit_queue: false,
                    extra: json!({ "notification": {
                        "source": { "kind": "system" }, "outcome": "updated",
                        "summary": "Slop Factory restarted and resumed this turn", "detail": GO_ON,
                    } }),
                },
                &now,
            )?;
            for event in &mut events {
                if event.kind == "run.created" {
                    let since = [&run["workStartedAt"], &run["startedAt"]];
                    let since = since.into_iter().find(|since| !since.is_null());
                    event.payload["restartContinuationOfRunId"] = source.as_str().into();
                    event.payload["workStartedAt"] = since.cloned().unwrap_or_default();
                }
            }
            let sequence = events::store(transaction, Some(&command), events)?;
            events::accept(transaction, &command, "message.dispatch", ("thread", &thread), Ok(sequence))?;
            let next = text(&next, "id");
            events::effect(
                transaction,
                &format!("effect:{command}:provider-turn.start:{next}"),
                &command,
                &thread,
                "provider-turn.start",
                json!({ "runId": next }),
            )
        })
        .await?;
    engine::wake(app);
    Ok(())
}
