//! Decides what a command changes, as `Orchestrator.ts` does: it reads the thread, and gives the
//! events to store and the work to do afterwards. Nothing here talks to a program or the disk.

use crate::accounts;
use crate::db::Failure;
use crate::events::{self, Event, record, records, text};
use crate::time::{self, part};
use crate::turn::{Scope, Write, merge};
use crate::{App, attachments};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::collections::HashMap;

/// Work for after the commit: its id's last part, its kind and its details.
pub struct Effect {
    pub id: String,
    pub kind: &'static str,
    pub payload: Value,
}

#[derive(Default)]
pub struct Decision {
    pub events: Vec<Event>,
    pub effects: Vec<Effect>,
}

/// `Err(Ok(..))` is a refusal with words for the person, `Err(Err(..))` a fault of the server.
type Decided<T = ()> = Result<T, Refused>;
pub enum Refused {
    Because(String),
    Fault(Failure),
}

impl<E: Into<Failure>> From<E> for Refused {
    fn from(error: E) -> Self {
        Refused::Fault(error.into())
    }
}

fn refuse<T>(why: impl Into<String>) -> Decided<T> {
    Err(Refused::Because(why.into()))
}

pub const LIVE: &str = "status IN ('preparing', 'starting', 'running', 'waiting')";

/// The accounts a decision may need, read before the transaction.
pub type Drivers = HashMap<String, &'static str>;

pub fn drivers(app: &App) -> Drivers {
    accounts::all(&app.settings.get())
        .into_iter()
        .map(|account| (account.id, account.driver))
        .collect()
}

/// Whose checkpoints they are.
pub struct ScopeOf {
    pub id: String,
    pub thread: String,
    pub run: String,
    pub node: String,
}

struct Decider<'a> {
    transaction: &'a Transaction<'a>,
    command: &'a Value,
    drivers: &'a Drivers,
    out: Decision,
    now: String,
}

fn blank(value: &Value) -> bool {
    value.is_null()
}

pub fn thread_event(kind: &'static str, thread: &Value) -> Event {
    Event {
        instance: thread["providerInstanceId"].as_str().map(str::to_owned),
        ..Event::new(kind, text(thread, "id"), thread.clone())
    }
}

pub fn run_event(kind: &'static str, run: &Value) -> Event {
    Event {
        run: run["id"].as_str().map(str::to_owned),
        node: run["rootNodeId"].as_str().map(str::to_owned),
        instance: run["providerInstanceId"].as_str().map(str::to_owned),
        ..Event::new(kind, text(run, "threadId"), run.clone())
    }
}

/// The scope of a run that is stored.
pub fn scope(connection: &Connection, run: &Value) -> Result<Option<Scope>, Failure> {
    let id = text(run, "providerThreadId");
    let Some(provider_thread) = record(connection, "provider_threads", id)? else {
        return Ok(None);
    };
    Ok(Some(Scope {
        thread: text(run, "threadId").to_owned(),
        run: text(run, "id").to_owned(),
        attempt: text(run, "activeAttemptId").to_owned(),
        root: text(run, "rootNodeId").to_owned(),
        provider_thread: id.to_owned(),
        session: text(&provider_thread, "providerSessionId").to_owned(),
        driver: if provider_thread["driver"] == accounts::CODEX {
            accounts::CODEX
        } else {
            accounts::CLAUDE
        },
        instance: text(run, "providerInstanceId").to_owned(),
    }))
}

/// Whether a finished run still waits for its checkpoint. Until then the next message queues.
fn settles(connection: &Connection, thread: &str) -> Result<bool, Failure> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM orchestration_v2_effect_outbox
             WHERE thread_id = ?1 AND effect_type = 'checkpoint.capture' AND status IN ('pending', 'running'))",
        )?
        .query_row([thread], |row| row.get(0))?)
}

pub fn provider_session(driver: &str, instance: &str, thread: &str) -> String {
    if driver == accounts::CODEX {
        format!("provider-session:provider-instance:{instance}:shared")
    } else {
        format!(
            "provider-session:provider-instance:{instance}:thread:{thread}:{}",
            time::uuid()
        )
    }
}

/// A message that starts a run, or waits in the queue for one.
pub struct NewRun<'a> {
    pub message: &'a str,
    pub text: &'a str,
    pub attachments: &'a Value,
    pub created_by: &'a str,
    pub source: &'a str,
    pub selection: Value,
    pub status: &'static str,
    pub explicit_queue: bool,
    /// More fields of the message, such as the text a person selected.
    pub extra: Value,
}

/// The records of a new run, in the original's order. `thread` moves to another account when the
/// message names one.
pub fn new_run(
    transaction: &Transaction,
    drivers: &Drivers,
    thread: &mut Value,
    new: NewRun,
    now: &str,
) -> Result<(Vec<Event>, Value), Failure> {
    let id = text(thread, "id").to_owned();
    let instance = text(&new.selection, "instanceId").to_owned();
    let driver = drivers.get(&instance).copied().unwrap_or(accounts::CLAUDE);
    let queued = new.status == "queued";
    let ordinal: i64 = transaction
        .prepare_cached("SELECT coalesce(max(ordinal), 0) + 1 FROM orchestration_v2_projection_runs WHERE thread_id = ?1")?
        .query_row([&id], |row| row.get(0))?;
    let mut out = Vec::new();
    // The conversation goes on with the account's last one in this thread.
    let known: Option<String> = transaction
        .prepare_cached(
            "SELECT provider_thread_id FROM orchestration_v2_projection_provider_threads
             WHERE thread_id = ?1 AND provider_instance_id = ?2 AND owner_node_id IS NULL
             ORDER BY coalesce(last_run_ordinal, 0) DESC, rowid DESC LIMIT 1",
        )?
        .query_row([&id, &instance], |row| row.get(0))
        .optional()?;
    let of_provider = |kind, payload: Value| Event {
        driver: Some(driver.to_owned()),
        instance: Some(instance.clone()),
        ..Event::new(kind, &id, payload)
    };
    let provider_thread = match known {
        Some(known) => {
            let mut provider_thread =
                record(transaction, "provider_threads", &known)?.ok_or("no provider thread")?;
            if !queued {
                merge(
                    &mut provider_thread,
                    &json!({ "lastRunOrdinal": ordinal, "updatedAt": now }),
                );
                for (name, value) in [
                    ("pendingBackgroundTasks", json!([])),
                    ("goal", Value::Null),
                    ("nativeMetadata", Value::Null),
                ] {
                    if provider_thread.get(name).is_none() {
                        provider_thread[name] = value;
                    }
                }
                out.push(of_provider("provider-thread.updated", provider_thread));
            }
            known
        }
        None => {
            let new_id = format!("provider-thread:{}", time::short_id());
            out.push(of_provider(
                "provider-thread.updated",
                json!({
                    "id": new_id, "driver": driver, "providerInstanceId": instance,
                    "providerSessionId": provider_session(driver, &instance, &id),
                    "appThreadId": id, "ownerNodeId": null, "nativeThreadRef": null, "nativeConversationHeadRef": null,
                    "status": "not_loaded", "firstRunOrdinal": ordinal, "lastRunOrdinal": ordinal,
                    "handoffIds": [], "forkedFrom": null, "createdAt": now, "updatedAt": now,
                }),
            ));
            new_id
        }
    };
    let key = time::short_id();
    let (run_id, root, attempt) = (
        format!("run:thread:{id}:ordinal:{ordinal}"),
        format!("node:run:{key}"),
        format!("run-attempt:{key}:1"),
    );
    let mut run = json!({
        "id": run_id, "threadId": id, "ordinal": ordinal, "providerInstanceId": instance, "modelSelection": new.selection,
        "providerThreadId": provider_thread, "userMessageId": new.message, "rootNodeId": root, "activeAttemptId": attempt,
        "status": new.status, "queuePosition": null, "requestedAt": now, "startedAt": null, "completedAt": null,
        "checkpointId": null, "contextHandoffId": null,
    });
    if queued {
        let position: i64 = transaction
            .prepare_cached(
                "SELECT coalesce(max(json_extract(payload_json, '$.queuePosition')), 0) + 1
                 FROM orchestration_v2_projection_runs WHERE thread_id = ?1 AND status = 'queued'",
            )?
            .query_row([&id], |row| row.get(0))?;
        run["queuePosition"] = position.into();
    }
    if new.explicit_queue {
        run["explicitQueue"] = true.into();
    }
    let scope_id = format!("checkpoint-scope:thread:{id}:name:root");
    let known_scope = record(transaction, "checkpoint_scopes", &scope_id)?;
    out.push(run_event("run.created", &run));
    let of_run = |kind, payload: Value| Event {
        run: Some(run_id.clone()),
        node: Some(root.clone()),
        instance: Some(instance.clone()),
        ..Event::new(kind, &id, payload)
    };
    out.push(of_run(
        "run-attempt.created",
        json!({
            "id": attempt, "runId": run_id, "attemptOrdinal": 1, "providerInstanceId": instance,
            "providerThreadId": provider_thread, "providerTurnId": null, "rootNodeId": root, "reason": "initial",
            "status": "pending", "startedAt": null, "completedAt": null,
        }),
    ));
    let prepares = new.status == "preparing";
    out.push(of_run(
        "node.updated",
        json!({
            "id": root, "threadId": id, "runId": run_id, "parentNodeId": null, "rootNodeId": root, "kind": "root_turn",
            "status": "pending", "countsForRun": true, "providerThreadId": provider_thread, "providerTurnId": null,
            "nativeItemRef": null, "runtimeRequestId": null, "checkpointScopeId": if prepares { Value::Null } else { scope_id.as_str().into() },
            "startedAt": null, "completedAt": null,
        }),
    ));
    if !prepares {
        let mut checkpoint_scope =
            known_scope.unwrap_or_else(|| root_scope(&id, thread, &provider_thread, now));
        merge(
            &mut checkpoint_scope,
            &json!({ "nodeId": root, "runId": run_id }),
        );
        out.push(of_run("checkpoint-scope.created", checkpoint_scope));
    }
    let mut message = json!({
        "createdBy": new.created_by, "creationSource": new.source, "id": new.message, "threadId": id, "runId": run_id,
        "nodeId": root, "role": "user", "text": new.text, "attachments": new.attachments, "streaming": false,
        "createdAt": now, "updatedAt": now,
    });
    merge(&mut message, &new.extra);
    if !queued {
        out.push(of_run("message.updated", message.clone()));
        out.push(of_run(
            "turn-item.updated",
            message_item(&message, &run, "turn_start", "completed", Value::Null, now),
        ));
    } else {
        out.push(of_run("message.updated", message));
    }
    Ok((out, run))
}

pub fn root_scope(id: &str, thread: &Value, provider_thread: &str, now: &str) -> Value {
    json!({
        "id": format!("checkpoint-scope:thread:{id}:name:root"), "threadId": id, "runId": null, "nodeId": null,
        "parentScopeId": null, "providerThreadId": provider_thread, "kind": "root_run", "ordinalWithinParent": 0,
        "advancesAppRunCount": true, "cwd": thread["worktreePath"], "createdAt": now,
    })
}

/// How a person's message stands in the timeline.
pub fn message_item(
    message: &Value,
    run: &Value,
    intent: &str,
    status: &str,
    turn: Value,
    now: &str,
) -> Value {
    let mut item = json!({
        "id": format!("turn-item:message:{}", part(text(message, "id"))), "threadId": message["threadId"], "runId": run["id"],
        "nodeId": run["rootNodeId"], "providerThreadId": run["providerThreadId"], "providerTurnId": turn,
        "nativeItemRef": null, "parentItemId": null, "ordinal": 0, "status": status, "title": null, "startedAt": now,
        "completedAt": if status == "pending" { Value::Null } else { now.into() }, "updatedAt": now, "type": "user_message",
        "createdBy": message["createdBy"], "creationSource": message["creationSource"], "messageId": message["id"],
        "inputIntent": intent, "text": message["text"], "attachments": message["attachments"],
    });
    if let Some(context) = message.get("context") {
        item["context"] = context.clone();
    }
    // News from the server itself is shown as a line, not as something the person wrote.
    if let Some(news) = message.get("notification") {
        item["type"] = "notification".into();
        merge(
            &mut item,
            &json!({
                "-createdBy": 0, "-creationSource": 0, "-messageId": 0, "-inputIntent": 0, "-text": 0, "-attachments": 0,
            }),
        );
        merge(&mut item, news);
    }
    item
}

/// Starts the first message of the queue when nothing else runs. Returns its run.
pub fn start_next(transaction: &Transaction, thread_id: &str) -> Result<Option<String>, Failure> {
    let busy = !records(transaction, "runs", thread_id, LIVE, "")?.is_empty();
    let next = records(
        transaction,
        "runs",
        thread_id,
        "status = 'queued' AND json_extract(payload_json, '$.queueHeld') IS NOT 1
         ORDER BY json_extract(payload_json, '$.queuePosition'), ordinal LIMIT 1",
        "",
    )?;
    let Some(mut run) = next.into_iter().next().filter(|_| !busy) else {
        return Ok(None);
    };
    let thread = record(transaction, "threads", thread_id)?.ok_or("no thread")?;
    if !blank(&thread["deletedAt"]) || !blank(&thread["archivedAt"]) {
        return Ok(None);
    }
    let Some(scope) = scope(transaction, &run)? else {
        return Ok(None);
    };
    let now = time::now();
    let message =
        record(transaction, "messages", text(&run, "userMessageId"))?.ok_or("no message")?;
    let mut out = vec![scope.patch(
        "provider-thread.updated",
        &scope.provider_thread,
        json!({
            "status": "not_loaded", "lastRunOrdinal": run["ordinal"], "updatedAt": now,
        }),
    )];
    let item = message_item(
        &message,
        &run,
        "queued_turn",
        "completed",
        Value::Null,
        &now,
    );
    out.push(Write::Event(scope.event("turn-item.updated", None, item)));
    merge(
        &mut run,
        &json!({ "status": "starting", "queuePosition": null }),
    );
    let id = text(&run, "id").to_owned();
    out.push(Write::Event(scope.event("run.updated", None, run)));
    let events = scope.resolve(transaction, out)?;
    events::store(transaction, None, events)?;
    let command = format!("command:queued-run.start:{id}");
    events::effect(
        transaction,
        &format!("effect:{command}:provider-turn.start:{id}"),
        &command,
        thread_id,
        "provider-turn.start",
        json!({ "runId": id }),
    )?;
    Ok(Some(id))
}

/// The time a thread was opened and how often, which orders the search. As `paletteSearch.ts`.
fn opened(before: &Value, at: i64, query: &str) -> Value {
    const DAY: i64 = 24 * 60 * 60 * 1000;
    let query: String = query.trim().to_lowercase().chars().take(32).collect();
    let mut picks: Vec<Value> = before["picks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|pick| at - pick["at"].as_i64().unwrap_or(0) <= 21 * DAY)
        .cloned()
        .collect();
    if !query.is_empty() {
        picks.retain(|pick| pick["query"] != query.as_str());
        picks.insert(0, json!({ "query": query, "at": at }));
        picks.truncate(3);
    }
    let Some(last_open) = before["openedAt"].as_i64() else {
        return json!({ "openedAt": at, "score": 1, "picks": picks });
    };
    let scored = before["scoredAt"].as_i64().unwrap_or(last_open);
    let now = last_open.max(at);
    let mut out = before.clone();
    out["openedAt"] = now.into();
    if at - scored < 10 * 60 * 1000 {
        if scored != now {
            out["scoredAt"] = scored.into();
        }
    } else {
        let decay = 2_f64.powf(-((at - scored).max(0) as f64) / (14 * DAY) as f64);
        out["score"] = (before["score"].as_f64().unwrap_or(0.0) * decay + 1.0).into();
    }
    out["picks"] = picks.into();
    out
}

impl Decider<'_> {
    fn field(&self, name: &str) -> &str {
        text(self.command, name)
    }

    fn emit(&mut self, event: Event) {
        self.out.events.push(event);
    }

    fn effect(&mut self, kind: &'static str, about: &str, payload: Value) {
        let id = format!("effect:{}:{kind}:{about}", self.field("commandId"));
        self.out.effects.push(Effect { id, kind, payload });
    }

    fn thread(&self) -> Decided<Value> {
        let id = self.field("threadId");
        let Some(thread) = record(self.transaction, "threads", id)? else {
            return refuse(format!("Thread {id} does not exist."));
        };
        if !blank(&thread["deletedAt"]) {
            return refuse(format!("Thread {id} is deleted."));
        }
        Ok(thread)
    }

    fn runs(&self, condition: &str) -> Decided<Vec<Value>> {
        let id = self.field("threadId");
        Ok(records(self.transaction, "runs", id, condition, "")?)
    }

    /// The run that works now, with its scope and the agent's turn when it has begun.
    fn active(&self) -> Decided<Option<(Value, Scope, Option<Value>)>> {
        let Some(run) = self
            .runs(&format!("{LIVE} ORDER BY ordinal DESC LIMIT 1"))?
            .into_iter()
            .next()
        else {
            return Ok(None);
        };
        let Some(scope) = scope(self.transaction, &run)? else {
            return Ok(None);
        };
        let turn = records(
            self.transaction,
            "provider_turns",
            &scope.thread,
            "status = 'running' AND run_attempt_id = ?2 ORDER BY ordinal DESC LIMIT 1",
            &scope.attempt,
        )?;
        Ok(Some((run, scope, turn.into_iter().next())))
    }

    fn decide(&mut self) -> Decided {
        let kind = self.field("type").to_owned();
        match kind.as_str() {
            "message.dispatch" => self.message(),
            "thread.stop" | "run.interrupt" => self.stop(),
            "runtime-request.respond" => self.respond(),
            "thread.user-input.dismiss" => self.dismiss(),
            "queued-run.cancel"
            | "queued-run.edit"
            | "queued-run.reorder"
            | "queue.resume"
            | "queued-run.start"
            | "queued-message.promote-to-steer" => self.queue(&kind),
            "thread.create" => self.create(),
            "thread.visit" => self.visit(),
            _ if kind.starts_with("thread.") => self.thread_action(&kind),
            _ => refuse("The Rust server does not do this yet."),
        }
    }

    fn create(&mut self) -> Decided {
        let id = self.field("threadId").to_owned();
        if record(self.transaction, "threads", &id)?.is_some() {
            return refuse(format!("Thread {id} already exists. Use a new thread id."));
        }
        let thread = new_thread(self.command, &self.now);
        self.emit(thread_event("thread.created", &thread));
        Ok(())
    }

    fn visit(&mut self) -> Decided {
        let thread = self.thread()?;
        let visited = self.command["visitedAt"].clone();
        let forward = thread["lastVisitedAt"]
            .as_str()
            .is_none_or(|last| visited.as_str().is_some_and(|new| new > last));
        let opens = (self.command["opened"] == true)
            .then(|| opened(&thread["opens"], time::now_ms(), self.field("searchQuery")));
        if !forward && opens.is_none() {
            return Ok(());
        }
        let mut payload = json!({ "lastVisitedAt": if forward { visited } else { thread["lastVisitedAt"].clone() } });
        if let Some(opens) = opens {
            payload["opens"] = opens;
        }
        let mut event = thread_event("thread.visit-recorded", &thread);
        event.payload = payload;
        self.emit(event);
        Ok(())
    }

    fn message(&mut self) -> Decided {
        let mut thread = self.thread()?;
        let id = text(&thread, "id").to_owned();
        let message_id = self.field("messageId").to_owned();
        if record(self.transaction, "messages", &message_id)?.is_some() {
            return refuse(format!("Message {message_id} already exists."));
        }
        let selection = match &self.command["modelSelection"] {
            Value::Null => thread["modelSelection"].clone(),
            selection => selection.clone(),
        };
        if !self.drivers.contains_key(text(&selection, "instanceId")) {
            return refuse(
                "The Rust server runs only Claude and Codex so far. Choose one of them.",
            );
        }
        let (extra, words) = (self.message_extra(), self.field("text").to_owned());
        let attachments = self.command["attachments"].clone();
        let (created_by, source) = (
            self.field("createdBy").to_owned(),
            self.field("creationSource").to_owned(),
        );
        // A message wakes a thread that was put away.
        self.wake(&mut thread)?;
        if thread["modelSelection"] != selection {
            let other = thread["providerInstanceId"] != selection["instanceId"];
            merge(
                &mut thread,
                &json!({ "modelSelection": selection, "providerInstanceId": selection["instanceId"], "updatedAt": self.now }),
            );
            self.emit(thread_event(
                if other {
                    "thread.provider-switched"
                } else {
                    "thread.model-selection-updated"
                },
                &thread,
            ));
        }
        let mode = &self.command["dispatchMode"]["type"];
        let intent = self.field("deliveryIntent").to_owned();
        let queues = mode == "queue_after_active"
            || self.command["explicitQueue"] == true
            || intent.is_empty() && mode != "start_immediately";
        if let Some((run, scope, turn)) = self.active()? {
            let asks = !records(
                self.transaction,
                "runtime_requests",
                &id,
                "status = 'pending' AND kind = 'user_input'",
                "",
            )?
            .is_empty();
            let same = run["providerInstanceId"] == selection["instanceId"];
            let steers = matches!(intent.as_str(), "auto" | "steer") && !queues && same && !asks;
            if let (true, Some(turn)) = (steers, turn) {
                let message = json!({
                    "createdBy": created_by, "creationSource": source, "id": message_id, "threadId": id, "runId": scope.run,
                    "nodeId": scope.root, "role": "user", "text": words, "attachments": attachments, "streaming": false,
                    "createdAt": self.now, "updatedAt": self.now,
                });
                let mut message = message;
                merge(&mut message, &extra);
                let item = message_item(
                    &message,
                    &run,
                    "steer",
                    "pending",
                    turn["id"].clone(),
                    &self.now,
                );
                self.emit(scope.run_only("message.updated", message));
                self.emit(scope.run_only("turn-item.updated", item));
                self.effect(
                    "provider-turn.steer",
                    &message_id,
                    json!({
                        "providerSessionId": scope.session, "providerThreadId": scope.provider_thread,
                        "providerTurnId": turn["id"], "messageId": message_id,
                    }),
                );
                return Ok(());
            }
        }
        let busy = !self.runs(LIVE)?.is_empty() || settles(self.transaction, &id)?;
        // A person's new message lets the messages go that a stop had held back.
        for mut held in
            self.runs("status = 'queued' AND json_extract(payload_json, '$.queueHeld') IS 1")?
        {
            held["queueHeld"] = false.into();
            self.emit(run_event("run.updated", &held));
        }
        let waiting = !self.runs("status = 'queued'")?.is_empty();
        let (events, run) = new_run(
            self.transaction,
            self.drivers,
            &mut thread,
            NewRun {
                message: &message_id,
                text: &words,
                attachments: &attachments,
                created_by: &created_by,
                source: &source,
                selection,
                status: if busy || waiting {
                    "queued"
                } else {
                    "starting"
                },
                explicit_queue: self.command["explicitQueue"] == true,
                extra,
            },
            &self.now,
        )?;
        self.out.events.extend(events);
        if run["status"] == "starting" {
            self.effect(
                "provider-turn.start",
                text(&run, "id"),
                json!({ "runId": run["id"] }),
            );
        } else if !busy {
            self.effect("queue.advance", &id, json!({}));
        }
        Ok(())
    }

    fn message_extra(&self) -> Value {
        let mut extra = json!({});
        for name in ["context", "sourcePlanRef"] {
            if let Some(value) = self.command.get(name).filter(|value| !value.is_null()) {
                extra[name] = value.clone();
            }
        }
        extra
    }

    /// Takes a thread out of the archive or a snooze because something happens in it.
    fn wake(&mut self, thread: &mut Value) -> Decided {
        if !blank(&thread["archivedAt"]) {
            thread["archivedAt"] = Value::Null;
            thread["updatedAt"] = self.now.as_str().into();
            self.emit(thread_event("thread.unarchived", thread));
        }
        if thread["settledOverride"] == "settled" {
            merge(
                thread,
                &json!({ "settledOverride": "active", "settledAt": null, "unsettledAt": self.now, "updatedAt": self.now }),
            );
            self.emit(thread_event("thread.unsettled", thread));
        }
        if !blank(&thread["snoozedUntil"]) {
            merge(
                thread,
                &json!({ "snoozedUntil": null, "snoozedAt": null, "lastSnoozeWakeAt": self.now, "updatedAt": self.now }),
            );
            self.emit(thread_event("thread.unsnoozed", thread));
        }
        Ok(())
    }

    fn stop(&mut self) -> Decided {
        let _ = self.thread()?;
        for mut run in
            self.runs("status = 'queued' AND json_extract(payload_json, '$.queueHeld') IS NOT 1")?
        {
            run["queueHeld"] = true.into();
            self.emit(run_event("run.updated", &run));
        }
        let Some((_, scope, turn)) = self.active()? else {
            return Ok(());
        };
        let id = format!(
            "turn-item:run:{}:signal:interrupt-request",
            part(&scope.run)
        );
        if record(self.transaction, "turn_items", &id)?.is_none() {
            let item = json!({
                "id": id, "threadId": scope.thread, "runId": scope.run, "nodeId": scope.root,
                "providerThreadId": scope.provider_thread, "providerTurnId": turn.as_ref().map(|turn| turn["id"].clone()),
                "nativeItemRef": null, "parentItemId": null, "ordinal": 0, "status": "completed",
                "title": "Interrupt requested", "startedAt": self.now, "completedAt": self.now, "updatedAt": self.now,
                "type": "run_interrupt_request", "message": "Stopped by user",
            });
            self.emit(scope.run_only("turn-item.updated", item));
        }
        self.effect(
            "provider-turn.interrupt",
            &scope.run,
            json!({
                "providerSessionId": scope.session, "providerThreadId": scope.provider_thread,
                "providerTurnId": turn.map(|turn| turn["id"].clone()),
            }),
        );
        Ok(())
    }

    fn request(&self) -> Decided<(Value, Scope, Value)> {
        let id = self.field("requestId");
        let request = match record(self.transaction, "runtime_requests", id)? {
            Some(request) if request["status"] == "pending" => request,
            Some(_) => return refuse("This request was already answered."),
            None => return refuse("This request does not exist any more."),
        };
        let node = record(self.transaction, "nodes", text(&request, "nodeId"))?.unwrap_or_default();
        let run = record(self.transaction, "runs", text(&node, "runId"))?.unwrap_or_default();
        let Some(scope) = scope(self.transaction, &run)? else {
            return refuse("The run of this request does not exist any more.");
        };
        let item = records(
            self.transaction,
            "turn_items",
            &scope.thread,
            "json_extract(payload_json, '$.requestId') = ?2 LIMIT 1",
            id,
        )?;
        Ok((request, scope, item.into_iter().next().unwrap_or_default()))
    }

    fn respond(&mut self) -> Decided {
        let _ = self.thread()?;
        let (request, scope, item) = self.request()?;
        let (id, node) = (
            text(&request, "id").to_owned(),
            text(&request, "nodeId").to_owned(),
        );
        let now = self.now.clone();
        let mut answer = json!({ "resolvedAt": now, "status": "resolved" });
        let mut answered = json!({});
        let mut status = "completed";
        let mut effect = json!({ "providerSessionId": scope.session, "requestId": id });
        if request["kind"] == "user_input" {
            let answers = self.command["answers"].clone();
            let mut replies = Vec::new();
            let mut questions = json!({});
            for question in item["questions"].as_array().into_iter().flatten() {
                let name = text(question, "id");
                questions[name] = question["question"].clone();
                let resolve = |entry: &str| {
                    let options = question["options"].as_array().into_iter().flatten();
                    let named = options
                        .filter(|option| option["value"] == entry)
                        .find_map(|option| option["label"].as_str());
                    named.unwrap_or(entry).to_owned()
                };
                let reply = match &answers[name] {
                    Value::String(entry) => resolve(entry),
                    Value::Array(entries) => entries
                        .iter()
                        .filter_map(Value::as_str)
                        .map(resolve)
                        .collect::<Vec<_>>()
                        .join(", "),
                    _ => continue,
                };
                replies.push(format!("{}\n{}", text(question, "question"), reply.trim()));
            }
            if replies.is_empty() {
                return refuse("Answer at least one question.");
            }
            let message = json!({
                "createdBy": "user", "creationSource": "web", "id": format!("async-answer:{id}"), "threadId": scope.thread,
                "runId": scope.run, "nodeId": node, "role": "user", "text": replies.join("\n\n"), "attachments": [],
                "streaming": false, "createdAt": now, "updatedAt": now,
            });
            let run = json!({ "id": scope.run, "rootNodeId": node, "providerThreadId": scope.provider_thread });
            let shown = message_item(
                &message,
                &run,
                "steer",
                "completed",
                request["providerTurnId"].clone(),
                &now,
            );
            self.emit(scope.event("message.updated", Some(&node), message));
            self.emit(scope.event("turn-item.updated", Some(&node), shown));
            answer["answers"] = answers.clone();
            answered["questionAnswer"] = json!({
                "requestId": id, "answers": answers, "questionTextById": questions, "attachmentsByQuestionId": {},
            });
            effect["answers"] = answers;
        } else {
            let decision = self.command["decision"]
                .as_str()
                .unwrap_or("decline")
                .to_owned();
            if !matches!(decision.as_str(), "accept" | "acceptForSession") {
                status = "cancelled";
            }
            answer["decision"] = decision.clone().into();
            effect["decision"] = decision.into();
            if let Some(feedback) = self.command["feedback"].as_str() {
                effect["feedback"] = feedback.into();
            }
        }
        let ended = json!({ "completedAt": now, "status": status });
        merge(&mut answered, &ended);
        answered["updatedAt"] = now.as_str().into();
        let writes = vec![
            scope.patch("runtime-request.updated", &id, answer),
            scope.patch("node.updated", &node, ended),
            scope.patch("turn-item.updated", text(&item, "id"), answered),
        ];
        let events = scope.resolve(self.transaction, writes)?;
        self.out.events.extend(events);
        self.effect("runtime-request.respond", &id, effect);
        Ok(())
    }

    /// Closes a question without an answer.
    fn dismiss(&mut self) -> Decided {
        let _ = self.thread()?;
        let (request, scope, item) = self.request()?;
        let ended = json!({ "completedAt": self.now, "status": "cancelled" });
        let mut shown = ended.clone();
        shown["updatedAt"] = self.now.as_str().into();
        let writes = vec![
            scope.patch(
                "runtime-request.updated",
                text(&request, "id"),
                json!({ "resolvedAt": self.now, "status": "cancelled" }),
            ),
            scope.patch("node.updated", text(&request, "nodeId"), ended),
            scope.patch("turn-item.updated", text(&item, "id"), shown),
        ];
        let events = scope.resolve(self.transaction, writes)?;
        self.out.events.extend(events);
        self.effect(
            "runtime-request.respond",
            text(&request, "id"),
            json!({ "providerSessionId": scope.session, "requestId": request["id"], "decision": "cancel" }),
        );
        Ok(())
    }

    fn queued(&self, name: &str) -> Decided<Value> {
        let id = self.field(name);
        match record(self.transaction, "runs", id)? {
            Some(run) if run["status"] == "queued" => Ok(run),
            _ => refuse(format!("Run {id} is not queued.")),
        }
    }

    fn queue(&mut self, kind: &str) -> Decided {
        let thread = self.thread()?;
        let id = text(&thread, "id").to_owned();
        match kind {
            "queued-run.cancel" => {
                let run = self.queued("runId")?;
                self.drop_queued(&run)?;
            }
            "queued-run.edit" => {
                let run = self.queued("runId")?;
                let mut message =
                    record(self.transaction, "messages", text(&run, "userMessageId"))?
                        .unwrap_or_default();
                message["text"] = self.command["text"].clone();
                if !self.command["attachments"].is_null() {
                    message["attachments"] = self.command["attachments"].clone();
                }
                merge(&mut message, &self.message_extra());
                message["updatedAt"] = self.now.as_str().into();
                let mut event = run_event("message.updated", &run);
                event.payload = message;
                self.emit(event);
            }
            "queued-run.reorder" => {
                let moved = self.queued("runId")?;
                let mut order = self.runs("status = 'queued' ORDER BY json_extract(payload_json, '$.queuePosition'), ordinal")?;
                order.retain(|run| run["id"] != moved["id"]);
                let before = &self.command["beforeRunId"];
                let place = order
                    .iter()
                    .position(|run| run["id"] == *before)
                    .unwrap_or(order.len());
                order.insert(place, moved);
                for (index, mut run) in order.into_iter().enumerate() {
                    if run["queuePosition"] != index + 1 {
                        run["queuePosition"] = (index + 1).into();
                        self.emit(run_event("run.updated", &run));
                    }
                }
            }
            "queue.resume" => {
                for mut run in self
                    .runs("status = 'queued' AND json_extract(payload_json, '$.queueHeld') IS 1")?
                {
                    run["queueHeld"] = false.into();
                    self.emit(run_event("run.updated", &run));
                }
                self.effect("queue.advance", &id, json!({}));
            }
            "queued-run.start" => {
                // This one first, whatever its place was.
                let mut run = self.queued("runId")?;
                merge(&mut run, &json!({ "queueHeld": false, "queuePosition": 0 }));
                self.emit(run_event("run.updated", &run));
                self.effect("queue.advance", &id, json!({}));
            }
            _ => {
                let run = self.queued("queuedRunId")?;
                let Some((active, scope, Some(turn))) = self.active()? else {
                    return refuse(format!("Thread {id} is not active."));
                };
                if active["providerInstanceId"] != run["providerInstanceId"] {
                    return refuse(
                        "The current turn can't take this message as is, so it stays queued.",
                    );
                }
                let mut message =
                    record(self.transaction, "messages", text(&run, "userMessageId"))?
                        .unwrap_or_default();
                self.drop_queued(&run)?;
                merge(
                    &mut message,
                    &json!({ "runId": scope.run, "nodeId": scope.root, "updatedAt": self.now }),
                );
                let item = message_item(
                    &message,
                    &active,
                    "promoted_queued_to_steer",
                    "pending",
                    turn["id"].clone(),
                    &self.now,
                );
                self.emit(scope.run_only("message.updated", message.clone()));
                self.emit(scope.run_only("turn-item.updated", item));
                self.effect(
                    "provider-turn.steer",
                    text(&message, "id"),
                    json!({
                        "providerSessionId": scope.session, "providerThreadId": scope.provider_thread,
                        "providerTurnId": turn["id"], "messageId": message["id"],
                    }),
                );
            }
        }
        Ok(())
    }

    fn drop_queued(&mut self, run: &Value) -> Decided {
        let Some(scope) = scope(self.transaction, run)? else {
            return refuse("The queued message is missing its records.");
        };
        let ended = json!({ "status": "cancelled", "completedAt": self.now });
        let mut fields = ended.clone();
        fields["queuePosition"] = Value::Null;
        let writes = vec![
            scope.patch("run.updated", &scope.run, fields),
            scope.patch("run-attempt.updated", &scope.attempt, ended.clone()),
            scope.patch("node.updated", &scope.root, ended),
        ];
        let events = scope.resolve(self.transaction, writes)?;
        self.out.events.extend(events);
        Ok(())
    }

    fn detach(&mut self, thread: &str, reason: &str) -> Decided {
        let bound: Vec<(String, Option<String>, Option<String>)> = self
            .transaction
            .prepare_cached(
                "SELECT b.provider_session_id, s.driver, s.provider_instance_id
                 FROM orchestration_v2_projection_provider_session_bindings b
                 LEFT JOIN orchestration_v2_projection_provider_sessions s USING (provider_session_id)
                 WHERE b.thread_id = ?1",
            )?
            .query_map([thread], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<Result<_, _>>()?;
        for (session, driver, instance) in bound {
            let payload =
                json!({ "providerSessionId": session, "detachedAt": self.now, "reason": reason });
            self.emit(Event {
                driver,
                instance,
                ..Event::new("provider-session.detached", thread, payload)
            });
            self.effect(
                "provider-session.detach",
                &session,
                json!({ "providerSessionId": session, "detail": reason }),
            );
        }
        Ok(())
    }

    fn thread_action(&mut self, kind: &str) -> Decided {
        let mut thread = self.thread()?;
        let id = text(&thread, "id").to_owned();
        let now: Value = self.now.as_str().into();
        let busy = !self.runs(LIVE)?.is_empty();
        let settled = thread["settledOverride"] == "settled";
        let (event, fields): (&'static str, Value) = match kind {
            "thread.archive" => {
                if !blank(&thread["archivedAt"]) {
                    return refuse(format!("Thread {id} is already archived."));
                }
                (
                    "thread.archived",
                    json!({ "archivedAt": now, "titleRegeneration": null, "guestShare": null, "updatedAt": now }),
                )
            }
            "thread.unarchive" => {
                if blank(&thread["archivedAt"]) {
                    return refuse(format!("Thread {id} is not archived."));
                }
                (
                    "thread.unarchived",
                    json!({ "archivedAt": null, "updatedAt": now }),
                )
            }
            "thread.settle" | "thread.auto-settle" => {
                let asks = !records(
                    self.transaction,
                    "runtime_requests",
                    &id,
                    "status = 'pending'",
                    "",
                )?
                .is_empty();
                let blocker = if asks {
                    Some("is waiting on an approval or question. Answer it before settling.")
                } else if busy {
                    Some("is still running. Stop it before settling.")
                } else if !self.runs("status = 'queued'")?.is_empty() {
                    Some(
                        "has a queued message. Send it or remove it from the queue before settling.",
                    )
                } else {
                    None
                };
                if let Some(blocker) = blocker {
                    return refuse(format!("Thread {id} {blocker}"));
                }
                let already = settled && !blank(&thread["settledAt"]) && blank(&thread["pinnedAt"]);
                let at = match &self.command["settledAt"] {
                    _ if already => thread["settledAt"].clone(),
                    Value::Null => now.clone(),
                    at => at.clone(),
                };
                let unchanged =
                    already && blank(&thread["snoozedUntil"]) && blank(&thread["snoozedAt"]);
                (
                    "thread.settled",
                    json!({
                        "settledOverride": "settled", "settledAt": at,
                        "unsettledAt": if blank(&thread["activeOrderKey"]) { thread["unsettledAt"].clone() } else { Value::Null },
                        "pinnedAt": null, "pinOrderKey": null, "activeOrderKey": null, "activeOrderAt": null,
                        "snoozedUntil": null, "snoozedAt": null,
                        "updatedAt": if unchanged { thread["updatedAt"].clone() } else { now.clone() },
                    }),
                )
            }
            "thread.unsettle" => {
                let already = thread["settledOverride"] == "active";
                let at = match self.command.get("restoreUnsettledAt") {
                    _ if already => thread["unsettledAt"].clone(),
                    None => now.clone(),
                    Some(at) => at.clone(),
                };
                (
                    "thread.unsettled",
                    json!({
                        "settledOverride": "active", "settledAt": null, "unsettledAt": at,
                        "updatedAt": if already { thread["updatedAt"].clone() } else { now.clone() },
                    }),
                )
            }
            "thread.snooze" => {
                let until = self.command["snoozedUntil"].clone();
                if until
                    .as_str()
                    .is_none_or(|until| until <= self.now.as_str())
                {
                    return refuse(format!(
                        "Thread {id} snooze wake time {} is not in the future.",
                        self.field("snoozedUntil")
                    ));
                }
                if busy {
                    return refuse(format!(
                        "Thread {id} is still running and cannot be snoozed."
                    ));
                }
                (
                    "thread.snoozed",
                    json!({ "snoozedUntil": until, "snoozedAt": now, "updatedAt": now }),
                )
            }
            "thread.unsnooze" => {
                let awake = blank(&thread["snoozedUntil"]);
                let mut fields = json!({ "snoozedUntil": null, "snoozedAt": null });
                if !awake {
                    merge(
                        &mut fields,
                        &json!({ "lastSnoozeWakeAt": now, "updatedAt": now }),
                    );
                }
                ("thread.unsnoozed", fields)
            }
            "thread.auto-settle.set" => {
                let off = match (&self.command["enabled"], &thread["autoSettleDisabledAt"]) {
                    (Value::Bool(true), _) => Value::Null,
                    (_, Value::Null) => now.clone(),
                    (_, since) => since.clone(),
                };
                let changed = blank(&off) != blank(&thread["autoSettleDisabledAt"]);
                let mut fields = json!({ "autoSettleDisabledAt": off });
                if changed {
                    fields["updatedAt"] = now.clone();
                }
                ("thread.auto-settle-set", fields)
            }
            "thread.pin" => {
                let pinned = !blank(&thread["pinnedAt"]);
                let mut fields = json!({
                    "pinnedAt": if pinned { thread["pinnedAt"].clone() } else { now.clone() }, "snoozedUntil": null, "snoozedAt": null,
                });
                if let (false, Some(key)) = (pinned, self.command.get("orderKey")) {
                    fields["pinOrderKey"] = key.clone();
                }
                if settled {
                    merge(
                        &mut fields,
                        &json!({ "settledOverride": "active", "settledAt": null, "unsettledAt": now }),
                    );
                }
                if !blank(&thread["snoozedUntil"]) {
                    fields["lastSnoozeWakeAt"] = now.clone();
                }
                if !pinned || settled || !blank(&thread["snoozedUntil"]) {
                    fields["updatedAt"] = now.clone();
                }
                ("thread.pinned", fields)
            }
            "thread.unpin" => {
                let mut fields = json!({ "pinnedAt": null, "pinOrderKey": null });
                if !blank(&thread["pinnedAt"]) {
                    fields["updatedAt"] = now.clone();
                }
                ("thread.unpinned", fields)
            }
            "thread.pin.reorder" => {
                if blank(&thread["pinnedAt"]) {
                    return refuse(format!(
                        "Thread {id} is not pinned and cannot be reordered."
                    ));
                }
                (
                    "thread.pin-reordered",
                    json!({ "pinOrderKey": self.command["orderKey"], "updatedAt": now }),
                )
            }
            "thread.active.reorder" => (
                "thread.active-reordered",
                json!({ "activeOrderKey": self.command["orderKey"], "activeOrderAt": now }),
            ),
            "thread.group.set" => (
                "thread.tags-updated",
                json!({ "group": self.command["group"] }),
            ),
            "thread.tag.set" => {
                let tag = &self.command["tag"];
                let mut tags = thread["tags"].as_array().cloned().unwrap_or_default();
                let has = tags.contains(tag);
                if self.command["tagged"] == true && !has {
                    tags.push(tag.clone());
                } else if self.command["tagged"] != true {
                    tags.retain(|known| known != tag);
                }
                ("thread.tags-updated", json!({ "tags": tags }))
            }
            "thread.mark-unread" => {
                let done = self.runs("completed_at IS NOT NULL ORDER BY ordinal DESC LIMIT 1")?;
                let Some(at) = done.first().and_then(|run| run["completedAt"].as_str()) else {
                    return refuse(format!("Thread {id} has no completed run to mark unread."));
                };
                let before: String = self.transaction.query_row(
                    "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1, '-0.001 seconds')",
                    [at],
                    |row| row.get(0),
                )?;
                ("thread.marked-unread", json!({ "lastVisitedAt": before }))
            }
            "thread.metadata.update" => {
                let mut fields = json!({ "updatedAt": now });
                if let Some(title) = self.command["title"].as_str() {
                    merge(
                        &mut fields,
                        &json!({ "title": title, "titleRenamed": true }),
                    );
                    self.effect(
                        "provider-session.apply-thread-title",
                        &id,
                        json!({ "title": title }),
                    );
                }
                for name in ["branch", "worktreePath", "limitRecovery"] {
                    if let Some(value) = self.command.get(name) {
                        if name == "worktreePath" && *value != thread[name] && busy {
                            return refuse(format!(
                                "Thread {id} has an active turn. Stop the current turn to switch worktrees."
                            ));
                        }
                        fields[name] = value.clone();
                    }
                }
                ("thread.metadata-updated", fields)
            }
            "thread.runtime-mode.set" => {
                if busy {
                    return refuse(format!(
                        "Thread {id} has an active turn. Stop the current turn to change the runtime mode."
                    ));
                }
                (
                    "thread.runtime-mode-updated",
                    json!({ "runtimeMode": self.command["runtimeMode"], "updatedAt": now }),
                )
            }
            "thread.interaction-mode.set" => (
                "thread.interaction-mode-updated",
                json!({ "interactionMode": self.command["interactionMode"], "updatedAt": now }),
            ),
            "thread.model-selection.set" => {
                let selection = &self.command["modelSelection"];
                let other = selection["instanceId"] != thread["providerInstanceId"];
                (
                    if other {
                        "thread.provider-switched"
                    } else {
                        "thread.model-selection-updated"
                    },
                    json!({ "modelSelection": selection, "providerInstanceId": selection["instanceId"], "updatedAt": now }),
                )
            }
            "thread.delete" => {
                if self.command["onlyIfUnused"] == true && !self.runs("1")?.is_empty() {
                    return Ok(());
                }
                if let Some((_, scope, turn)) = self.active()? {
                    self.effect(
                        "provider-turn.interrupt",
                        &scope.run,
                        json!({
                            "providerSessionId": scope.session, "providerThreadId": scope.provider_thread,
                            "providerTurnId": turn.map(|turn| turn["id"].clone()),
                        }),
                    );
                }
                for run in self.runs("status = 'queued'")? {
                    self.drop_queued(&run)?;
                }
                (
                    "thread.deleted",
                    json!({ "deletedAt": now, "titleRegeneration": null, "updatedAt": now }),
                )
            }
            _ => return refuse("The Rust server does not do this yet."),
        };
        merge(&mut thread, &fields);
        self.emit(thread_event(event, &thread));
        match event {
            "thread.settled" => self.detach(&id, "Thread settled."),
            "thread.archived" => self.detach(&id, "Thread archived."),
            "thread.deleted" => self.detach(&id, "Thread deleted."),
            "thread.runtime-mode-updated" => self.detach(&id, "Runtime mode changed."),
            _ => Ok(()),
        }
    }
}

/// A thread as `thread.create` and a launch make it.
pub fn new_thread(input: &Value, now: &str) -> Value {
    let id = &input["threadId"];
    let or = |name: &str, other: Value| {
        input
            .get(name)
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or(other)
    };
    json!({
        "createdBy": or("createdBy", "user".into()), "creationSource": or("creationSource", "web".into()), "id": id,
        "projectId": input["projectId"], "title": or("title", "New thread".into()),
        "providerInstanceId": input["modelSelection"]["instanceId"], "modelSelection": input["modelSelection"],
        "runtimeMode": or("runtimeMode", "full-access".into()), "interactionMode": or("interactionMode", "default".into()),
        "branch": input["branch"], "worktreePath": input["worktreePath"], "pullRequests": [], "activeProviderThreadId": null,
        "lineage": { "parentThreadId": null, "relationshipToParent": null, "rootThreadId": id }, "forkedFrom": null,
        "createdAt": now, "updatedAt": now, "archivedAt": null, "settledOverride": null, "settledAt": null,
        "snoozedUntil": null, "snoozedAt": null, "lastVisitedAt": null, "deletedAt": null,
    })
}

/// Stores a decision under its command, or the refusal. A repeated command gets the first answer.
pub fn commit(
    transaction: &Transaction,
    drivers: &Drivers,
    command: &Value,
) -> Result<Result<i64, String>, Failure> {
    let id = text(command, "commandId");
    let kind = text(command, "type");
    if id.is_empty() {
        return Ok(Err("The command has no id.".into()));
    }
    if let Some(known) = events::receipt(transaction, id)? {
        return Ok(known);
    }
    let mut decider = Decider {
        transaction,
        command,
        drivers,
        out: Decision::default(),
        now: time::now(),
    };
    let thread = ("thread", text(command, "threadId"));
    match decider.decide() {
        Ok(()) => {}
        Err(Refused::Because(why)) => {
            events::accept(transaction, id, kind, thread, Err(&why))?;
            return Ok(Err(why));
        }
        Err(Refused::Fault(error)) => return Err(error),
    }
    let Decision { events, effects } = decider.out;
    let sequence = match events::store(transaction, Some(id), events)? {
        // Nothing changed, so the thread is as new as it was.
        0 => transaction
            .prepare_cached(
                "SELECT coalesce(max(sequence), 0) FROM orchestration_events WHERE stream_id = ?1",
            )?
            .query_row(params![thread.1], |row| row.get(0))?,
        sequence => sequence,
    };
    for effect in effects {
        events::effect(
            transaction,
            &effect.id,
            id,
            thread.1,
            effect.kind,
            effect.payload,
        )?;
    }
    events::accept(transaction, id, kind, thread, Ok(sequence))?;
    Ok(Ok(sequence))
}

/// Runs a command that a client sent, or this server itself.
pub async fn dispatch(app: &App, command: Value) -> Result<Result<i64, String>, Failure> {
    let drivers = drivers(app);
    let mut command = command;
    let kind = text(&command, "type").to_owned();
    let thread = text(&command, "threadId").to_owned();
    let mut files = Vec::new();
    if kind == "message.dispatch" {
        let id = text(&command, "commandId").to_owned();
        match claim(app, &id, &thread, &mut command["attachments"]).await? {
            Ok(copies) => files = copies,
            Err(why) => return Ok(Err(why)),
        }
    }
    let outcome = app
        .db
        .write(move |transaction| commit(transaction, &drivers, &command))
        .await;
    if !matches!(outcome, Ok(Ok(_))) {
        attachments::release(&files);
    }
    let outcome = outcome?;
    crate::engine::wake(app);
    if outcome.is_ok()
        && matches!(
            kind.as_str(),
            "thread.settle" | "thread.archive" | "thread.delete"
        )
    {
        let terminals = app.shared::<crate::terminal::Terminals>();
        tokio::task::spawn_blocking(move || terminals.close_on_settle(&thread));
    }
    Ok(outcome)
}

/// Makes the uploads of a message the thread's own. A command that was sent twice did that before.
pub async fn claim(
    app: &App,
    command: &str,
    thread: &str,
    list: &mut Value,
) -> Result<Result<Vec<std::path::PathBuf>, String>, Failure> {
    let uploads = match list.as_array() {
        Some(uploads) if !uploads.is_empty() => uploads.clone(),
        _ => return Ok(Ok(Vec::new())),
    };
    let id = command.to_owned();
    let again = app
        .db
        .read(move |connection| events::receipt(connection, &id))
        .await?;
    if again.is_some() {
        return Ok(Ok(Vec::new()));
    }
    let (folder, thread) = (app.identity.data_dir.clone(), thread.to_owned());
    let claimed =
        tokio::task::spawn_blocking(move || attachments::claim(&folder, &thread, &uploads)).await?;
    Ok(claimed.map(|claimed| {
        *list = claimed.attachments.into();
        claimed.files
    }))
}
