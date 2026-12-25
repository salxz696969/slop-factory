//! The writer. It stores events, the tables the app reads, the receipt of the command and the work
//! that is left to do, all in one transaction. Nothing else writes the records of threads.

use crate::db::Failure;
use crate::time;
use rusqlite::{OptionalExtension, Transaction, params, params_from_iter, types};
use serde_json::{Map, Value, json};

/// Not an event but a place in the timeline for an item that only shows later: a reply stands
/// where it began, before what a person said meanwhile.
pub const PLACE: &str = "place";

#[derive(Clone)]
pub struct Event {
    pub kind: &'static str,
    pub payload: Value,
    /// `runId`, `nodeId`, `driver`, `providerInstanceId` and `cleanup`, as far as they apply.
    pub meta: Value,
}

impl Event {
    pub fn new(kind: &'static str, payload: Value, meta: Value) -> Self {
        Event {
            kind,
            payload,
            meta,
        }
    }
}

/// The tables of records that have an id and a payload.
#[derive(Clone, Copy)]
pub enum Table {
    Threads,
    Runs,
    Attempts,
    Nodes,
    ProviderThreads,
    ProviderTurns,
    Requests,
    Messages,
    Items,
    Checkpoints,
    Scopes,
    Plans,
}

impl Table {
    const fn names(self) -> (&'static str, &'static str) {
        match self {
            Table::Threads => ("threads", "thread_id"),
            Table::Runs => ("runs", "run_id"),
            Table::Attempts => ("run_attempts", "attempt_id"),
            Table::Nodes => ("nodes", "node_id"),
            Table::ProviderThreads => ("provider_threads", "provider_thread_id"),
            Table::ProviderTurns => ("provider_turns", "provider_turn_id"),
            Table::Requests => ("runtime_requests", "runtime_request_id"),
            Table::Messages => ("messages", "message_id"),
            Table::Items => ("turn_items", "turn_item_id"),
            Table::Checkpoints => ("checkpoints", "checkpoint_id"),
            Table::Scopes => ("checkpoint_scopes", "scope_id"),
            Table::Plans => ("plans", "plan_id"),
        }
    }
}

/// Reads one record as it is stored now.
pub fn get(tx: &rusqlite::Connection, table: Table, id: &str) -> Result<Option<Value>, Failure> {
    let (name, key) = table.names();
    let text: Option<String> = tx
        .prepare_cached(&format!(
            "SELECT payload_json FROM orchestration_v2_projection_{name} WHERE {key} = ?1"
        ))?
        .query_row([id], |row| row.get(0))
        .optional()?;
    Ok(text.as_deref().map(serde_json::from_str).transpose()?)
}

/// The same, but only when it belongs to this thread.
pub fn get_of(
    tx: &rusqlite::Connection,
    table: Table,
    thread: &str,
    id: &str,
) -> Result<Option<Value>, Failure> {
    let (name, key) = table.names();
    let text: Option<String> = tx
        .prepare_cached(&format!(
            "SELECT payload_json FROM orchestration_v2_projection_{name}
             WHERE {key} = ?1 AND thread_id = ?2"
        ))?
        .query_row([id, thread], |row| row.get(0))
        .optional()?;
    Ok(text.as_deref().map(serde_json::from_str).transpose()?)
}

/// Reads records of a thread. `rest` is the end of the query, such as `AND status = 'queued'`.
pub fn list(
    tx: &rusqlite::Connection,
    table: Table,
    thread: &str,
    rest: &str,
) -> Result<Vec<Value>, Failure> {
    let (name, _) = table.names();
    let mut statement = tx.prepare_cached(&format!(
        "SELECT payload_json FROM orchestration_v2_projection_{name} WHERE thread_id = ?1 {rest}"
    ))?;
    let mut rows = statement.query([thread])?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        found.push(serde_json::from_str(row.get_ref(0)?.as_str()?)?);
    }
    Ok(found)
}

/// The value of a column: a text, a number, or nothing.
fn column(value: &Value) -> types::Value {
    match value {
        Value::String(text) => text.clone().into(),
        Value::Number(number) => number.as_i64().map_or(types::Value::Null, Into::into),
        Value::Bool(yes) => i64::from(*yes).into(),
        _ => types::Value::Null,
    }
}

fn upsert(
    tx: &Transaction,
    table: &str,
    key: &str,
    columns: &[(&str, types::Value)],
) -> Result<(), Failure> {
    let names: Vec<_> = columns.iter().map(|(name, _)| *name).collect();
    let marks: Vec<_> = (1..=columns.len()).map(|n| format!("?{n}")).collect();
    let sets: Vec<_> = names
        .iter()
        .filter(|name| **name != key)
        .map(|name| format!("{name} = excluded.{name}"))
        .collect();
    tx.prepare_cached(&format!(
        "INSERT INTO orchestration_v2_projection_{table} ({}) VALUES ({})
         ON CONFLICT({key}) DO UPDATE SET {}",
        names.join(", "),
        marks.join(", "),
        sets.join(", ")
    ))?
    .execute(params_from_iter(columns.iter().map(|(_, value)| value)))?;
    Ok(())
}

/// Every two adjacent letters of Chinese, Japanese and Korean, which the search looks up.
fn letter_pairs(text: &str) -> Option<String> {
    use unicode_normalization::UnicodeNormalization;
    let is_letter = |letter: char| {
        matches!(u32::from(letter),
            0x3041..=0x3096 | 0x309D..=0x309F | 0x30A1..=0x30FA
            | 0x30FC..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF)
    };
    if !text.chars().any(|letter| letter >= '\u{1100}') {
        return None;
    }
    let mut seen = std::collections::HashSet::new();
    let mut pairs = Vec::new();
    let mut before = None;
    for letter in text.nfc() {
        let now = is_letter(letter).then_some(letter);
        if let (Some(first), Some(second)) = (before, now)
            && seen.insert((first, second))
        {
            pairs.push(format!("{first}{second}"));
        }
        before = now;
    }
    (!pairs.is_empty()).then(|| pairs.join(" "))
}

/// Where an item stands in the timeline: a million places for each run, in the order of arrival.
fn position(tx: &Transaction, thread: &str, item: &Value) -> Result<i64, Failure> {
    let id = item["id"].as_str().unwrap_or_default();
    let known: Option<i64> = tx
        .prepare_cached(
            "SELECT ordinal FROM orchestration_v2_turn_item_positions
             WHERE thread_id = ?1 AND turn_item_id = ?2",
        )?
        .query_row([thread, id], |row| row.get(0))
        .optional()?;
    let run = item["runId"].as_str();
    let of_newest_run = run.is_none()
        && !item["nodeId"].is_null()
        && matches!(
            item["type"].as_str(),
            Some("approval_request" | "user_input_request" | "user_message" | "error")
        );
    let ordinal: Option<i64> = if of_newest_run {
        tx.prepare_cached(
            "SELECT max(ordinal) FROM orchestration_v2_projection_runs
             WHERE thread_id = ?1 AND status <> 'queued'",
        )?
        .query_row([thread], |row| row.get(0))?
    } else {
        tx.prepare_cached(
            "SELECT ordinal FROM orchestration_v2_projection_runs WHERE thread_id = ?1 AND run_id = ?2",
        )?
        .query_row(params![thread, run], |row| row.get(0))
        .optional()?
    };
    let base = ordinal.unwrap_or(0) * 1_000_000;
    if let Some(known) = known
        // A steer that missed its turn moves into the range of the next run.
        && (item["status"] == "pending"
            || run.is_none()
            || ordinal.is_none()
            || (base..base + 1_000_000).contains(&known))
    {
        return Ok(known);
    }
    let last: Option<i64> = tx
        .prepare_cached(
            "SELECT max(ordinal) FROM orchestration_v2_turn_item_positions
             WHERE thread_id = ?1 AND ordinal BETWEEN ?2 AND ?2 + 999999",
        )?
        .query_row(params![thread, base], |row| row.get(0))?;
    // An agent that lost its conversation is only noticed after its message is stored.
    let front = item["type"] == "handoff"
        && matches!(
            item["title"].as_str(),
            Some("Recovered context" | "Fork context")
        );
    let next = if front {
        base
    } else {
        last.unwrap_or(base) + 1
    };
    tx.prepare_cached(
        "INSERT INTO orchestration_v2_turn_item_positions (thread_id, turn_item_id, ordinal)
         VALUES (?1, ?2, ?3)
         ON CONFLICT (thread_id, turn_item_id) DO UPDATE SET ordinal = excluded.ordinal",
    )?
    .execute(params![thread, id, next])?;
    Ok(next)
}

/// Stores the events of one thread and everything the app reads from them.
/// Gives back the number of the last one, or 0 when there was nothing to store.
pub fn append(
    tx: &Transaction,
    thread: &str,
    command: Option<&str>,
    events: Vec<Event>,
) -> Result<i64, Failure> {
    if events.is_empty() {
        return Ok(0);
    }
    let now = time::now();
    let version: i64 = tx
        .prepare_cached(
            "SELECT coalesce(max(stream_version) + 1, 0) FROM orchestration_events
             WHERE aggregate_kind = 'thread' AND stream_id = ?1",
        )?
        .query_row([thread], |row| row.get(0))?;
    let mut last = 0;
    let mut touched = false;
    let mut version = version..;
    for mut event in events {
        if event.kind == PLACE {
            position(tx, thread, &event.payload)?;
            continue;
        }
        let version = version.next();
        if event.kind == "turn-item.updated" {
            event.payload["ordinal"] = position(tx, thread, &event.payload)?.into();
        }
        let payload = event.payload.to_string();
        tx.prepare_cached(
            "INSERT INTO orchestration_events (event_id, aggregate_kind, stream_id, stream_version,
               event_type, occurred_at, command_id, causation_event_id, correlation_id, actor_kind,
               payload_json, metadata_json, application_event_version)
             VALUES (?1, 'thread', ?2, ?3, ?4, ?5, ?6, NULL, ?6, 'server', ?7, ?8, 2)",
        )?
        .execute(params![
            time::event_id(),
            thread,
            version,
            event.kind,
            now,
            command,
            payload,
            event.meta.to_string(),
        ])?;
        last = tx.last_insert_rowid();
        project(tx, thread, &event, payload)?;
        touched |= !event.kind.starts_with("thread.")
            && !event.kind.starts_with("provider-session.")
            && event.meta["cleanup"] != true;
    }
    if touched {
        tx.prepare_cached(
            "UPDATE orchestration_v2_projection_threads
             SET updated_at = ?1, payload_json = json_set(payload_json, '$.updatedAt', ?1)
             WHERE thread_id = ?2",
        )?
        .execute([&now, thread])?;
    }
    tx.prepare_cached(
        "INSERT INTO orchestration_v2_projection_metadata
           (projection_name, schema_version, last_sequence, updated_at)
         VALUES ('thread-projections', 2, ?1, ?2)
         ON CONFLICT(projection_name) DO UPDATE SET schema_version = 2,
           last_sequence = excluded.last_sequence, updated_at = excluded.updated_at",
    )?
    .execute(params![last, now])?;
    Ok(last)
}

fn project(tx: &Transaction, thread: &str, event: &Event, json: String) -> Result<(), Failure> {
    let value = &event.payload;
    let of = |name: &str| column(&value[name]);
    let text = |text: &str| types::Value::from(text.to_owned());
    match event.kind {
        "thread.visit-recorded" => {
            let mut found = get(tx, Table::Threads, thread)?.ok_or("no such thread")?;
            for name in ["lastVisitedAt", "opens"] {
                if let Some(value) = value.get(name) {
                    found[name] = value.clone();
                }
            }
            store_thread(tx, &found)
        }
        "context-transfer.created" | "context-transfer.updated" => upsert(
            tx,
            "context_transfers",
            "context_transfer_id",
            &[
                ("context_transfer_id", of("id")),
                ("source_thread_id", of("sourceThreadId")),
                ("target_thread_id", of("targetThreadId")),
                ("target_run_id", of("targetRunId")),
                ("type", of("type")),
                ("status", of("status")),
                ("updated_at", of("updatedAt")),
                ("payload_json", json.into()),
            ],
        ),
        "context-handoff.updated" => upsert(
            tx,
            "context_handoffs",
            "context_handoff_id",
            &[
                ("context_handoff_id", of("id")),
                ("thread_id", text(thread)),
                ("target_run_id", of("targetRunId")),
                ("to_provider_thread_id", of("toProviderThreadId")),
                ("strategy", of("strategy")),
                ("status", of("status")),
                ("updated_at", of("updatedAt")),
                ("payload_json", json.into()),
            ],
        ),
        "thread.created" if value["forkedFrom"]["type"] == "run" => {
            store_thread(tx, value)?;
            // The runs it shows of its source. Later ones, and those that are taken back, do not count.
            let from = &value["forkedFrom"];
            tx.execute(
                "UPDATE orchestration_v2_projection_threads SET fork_run_ids_json = (
                   SELECT json_group_array(run_id) FROM orchestration_v2_projection_runs
                   WHERE thread_id = ?1 AND status <> 'rolled_back' AND ordinal <= (
                     SELECT ordinal FROM orchestration_v2_projection_runs WHERE thread_id = ?1 AND run_id = ?2))
                 WHERE thread_id = ?3 AND fork_run_ids_json IS NULL",
                params![column(&from["threadId"]), column(&from["runId"]), thread],
            )?;
            Ok(())
        }
        kind if kind.starts_with("thread.") => store_thread(tx, value),
        "run.created" | "run.updated" => upsert(
            tx,
            "runs",
            "run_id",
            &[
                ("run_id", of("id")),
                ("thread_id", of("threadId")),
                ("ordinal", of("ordinal")),
                ("provider", of("providerInstanceId")),
                ("provider_instance_id", of("providerInstanceId")),
                ("provider_thread_id", of("providerThreadId")),
                ("status", of("status")),
                ("requested_at", of("requestedAt")),
                ("completed_at", of("completedAt")),
                ("payload_json", json.into()),
            ],
        ),
        "run-attempt.created" | "run-attempt.updated" => upsert(
            tx,
            "run_attempts",
            "attempt_id",
            &[
                ("attempt_id", of("id")),
                ("thread_id", text(thread)),
                ("run_id", of("runId")),
                ("attempt_ordinal", of("attemptOrdinal")),
                ("root_node_id", of("rootNodeId")),
                ("provider", of("providerInstanceId")),
                ("provider_instance_id", of("providerInstanceId")),
                ("provider_thread_id", of("providerThreadId")),
                ("provider_turn_id", of("providerTurnId")),
                ("status", of("status")),
                ("payload_json", json.into()),
            ],
        ),
        "node.updated" => upsert(
            tx,
            "nodes",
            "node_id",
            &[
                ("node_id", of("id")),
                ("thread_id", of("threadId")),
                ("run_id", of("runId")),
                ("parent_node_id", of("parentNodeId")),
                ("root_node_id", of("rootNodeId")),
                ("kind", of("kind")),
                ("status", of("status")),
                ("started_at", of("startedAt")),
                ("completed_at", of("completedAt")),
                ("payload_json", json.into()),
            ],
        ),
        "provider-session.attached" | "provider-session.updated" => {
            upsert(
                tx,
                "provider_sessions",
                "provider_session_id",
                &[
                    ("provider_session_id", of("id")),
                    ("thread_id", text(thread)),
                    ("provider", of("providerInstanceId")),
                    ("driver", of("driver")),
                    ("provider_instance_id", of("providerInstanceId")),
                    ("status", of("status")),
                    ("updated_at", of("updatedAt")),
                    ("payload_json", json.into()),
                ],
            )?;
            if event.kind == "provider-session.attached" {
                tx.execute(
                    "INSERT OR IGNORE INTO orchestration_v2_projection_provider_session_bindings
                       (provider_session_id, thread_id) VALUES (?1, ?2)",
                    params![of("id"), thread],
                )?;
            }
            Ok(())
        }
        "provider-session.detached" => {
            tx.execute(
                "DELETE FROM orchestration_v2_projection_provider_session_bindings
                 WHERE provider_session_id = ?1 AND thread_id = ?2",
                params![of("providerSessionId"), thread],
            )?;
            Ok(())
        }
        "provider-thread.updated" => {
            upsert(
                tx,
                "provider_threads",
                "provider_thread_id",
                &[
                    ("provider_thread_id", of("id")),
                    ("thread_id", of("appThreadId")),
                    ("owner_node_id", of("ownerNodeId")),
                    ("provider", of("providerInstanceId")),
                    ("driver", of("driver")),
                    ("provider_instance_id", of("providerInstanceId")),
                    ("provider_session_id", of("providerSessionId")),
                    ("status", of("status")),
                    ("first_run_ordinal", of("firstRunOrdinal")),
                    ("last_run_ordinal", of("lastRunOrdinal")),
                    ("updated_at", of("updatedAt")),
                    ("payload_json", json.into()),
                ],
            )?;
            tx.prepare_cached(
                "UPDATE orchestration_v2_projection_threads SET active_provider_thread_id = ?1,
                   payload_json = json_set(payload_json, '$.activeProviderThreadId', ?1)
                 WHERE thread_id = ?2",
            )?
            .execute(params![of("id"), thread])?;
            Ok(())
        }
        "provider-turn.updated" => upsert(
            tx,
            "provider_turns",
            "provider_turn_id",
            &[
                ("provider_turn_id", of("id")),
                ("thread_id", text(thread)),
                ("provider_thread_id", of("providerThreadId")),
                ("node_id", of("nodeId")),
                ("run_attempt_id", of("runAttemptId")),
                ("ordinal", of("ordinal")),
                ("status", of("status")),
                ("started_at", of("startedAt")),
                ("completed_at", of("completedAt")),
                (
                    "payload_json",
                    with_earlier_usage(tx, value)?.unwrap_or(json).into(),
                ),
            ],
        ),
        "runtime-request.updated" => upsert(
            tx,
            "runtime_requests",
            "runtime_request_id",
            &[
                ("runtime_request_id", of("id")),
                ("thread_id", text(thread)),
                ("node_id", of("nodeId")),
                ("provider_turn_id", of("providerTurnId")),
                ("kind", of("kind")),
                ("status", of("status")),
                ("created_at", of("createdAt")),
                ("resolved_at", of("resolvedAt")),
                ("payload_json", json.into()),
            ],
        ),
        "message.updated" => {
            let pairs = if value["streaming"] == true {
                None
            } else {
                letter_pairs(value["text"].as_str().unwrap_or_default())
            };
            let text = value["text"].as_str().unwrap_or_default();
            let shown = (value["streaming"] != true)
                .then(|| crate::message_search::readable(text, false))
                .filter(|shown| shown != text);
            upsert(
                tx,
                "messages",
                "message_id",
                &[
                    ("message_id", of("id")),
                    ("thread_id", of("threadId")),
                    ("run_id", of("runId")),
                    ("node_id", of("nodeId")),
                    ("role", of("role")),
                    ("streaming", of("streaming")),
                    ("created_at", of("createdAt")),
                    ("updated_at", of("updatedAt")),
                    ("payload_json", json.into()),
                    ("search_text", shown.into()),
                    ("cjk_bigrams", pairs.into()),
                ],
            )
        }
        "plan.updated" => upsert(
            tx,
            "plans",
            "plan_id",
            &[
                ("plan_id", of("id")),
                ("thread_id", of("threadId")),
                ("run_id", of("runId")),
                ("node_id", of("nodeId")),
                ("kind", of("kind")),
                ("status", of("status")),
                ("payload_json", json.into()),
            ],
        ),
        "turn-item.updated" => upsert(
            tx,
            "turn_items",
            "turn_item_id",
            &[
                ("turn_item_id", of("id")),
                ("thread_id", of("threadId")),
                ("run_id", of("runId")),
                ("node_id", of("nodeId")),
                ("provider_thread_id", of("providerThreadId")),
                ("provider_turn_id", of("providerTurnId")),
                ("parent_item_id", of("parentItemId")),
                ("ordinal", of("ordinal")),
                ("type", of("type")),
                ("status", of("status")),
                ("updated_at", of("updatedAt")),
                ("payload_json", json.into()),
            ],
        ),
        "checkpoint-scope.created" => upsert(
            tx,
            "checkpoint_scopes",
            "scope_id",
            &[
                ("scope_id", of("id")),
                ("thread_id", of("threadId")),
                ("run_id", of("runId")),
                ("node_id", of("nodeId")),
                ("parent_scope_id", of("parentScopeId")),
                ("provider_thread_id", of("providerThreadId")),
                ("kind", of("kind")),
                ("ordinal_within_parent", of("ordinalWithinParent")),
                ("advances_app_run_count", of("advancesAppRunCount")),
                ("created_at", of("createdAt")),
                ("payload_json", json.into()),
            ],
        ),
        "checkpoint.captured" => upsert(
            tx,
            "checkpoints",
            "checkpoint_id",
            &[
                ("checkpoint_id", of("id")),
                ("thread_id", of("threadId")),
                ("scope_id", of("scopeId")),
                ("run_id", of("runId")),
                ("node_id", of("nodeId")),
                ("parent_checkpoint_id", of("parentCheckpointId")),
                ("ordinal_within_scope", of("ordinalWithinScope")),
                ("app_run_ordinal", of("appRunOrdinal")),
                ("status", of("status")),
                ("captured_at", of("capturedAt")),
                ("payload_json", json.into()),
            ],
        ),
        // The thread and its runs say what comes of it.
        "checkpoint.rollback-requested" => Ok(()),
        other => Err(format!("the writer does not know the event {other}").into()),
    }
}

/// A finished turn keeps the token counts it last reported, which its last event leaves out.
fn with_earlier_usage(tx: &Transaction, turn: &Value) -> Result<Option<String>, Failure> {
    if !turn["tokenUsage"].is_null() {
        return Ok(None);
    }
    let id = turn["id"].as_str().unwrap_or_default();
    let earlier = get(tx, Table::ProviderTurns, id)?;
    Ok(earlier
        .and_then(|mut earlier| earlier.get_mut("tokenUsage").map(Value::take))
        .filter(|usage| !usage.is_null())
        .map(|usage| {
            let mut turn = turn.clone();
            turn["tokenUsage"] = usage;
            turn.to_string()
        }))
}

fn store_thread(tx: &Transaction, thread: &Value) -> Result<(), Failure> {
    let of = |name: &str| column(&thread[name]);
    upsert(
        tx,
        "threads",
        "thread_id",
        &[
            ("thread_id", of("id")),
            ("project_id", of("projectId")),
            ("title", of("title")),
            ("default_provider", of("providerInstanceId")),
            ("provider_instance_id", of("providerInstanceId")),
            ("runtime_mode", of("runtimeMode")),
            ("interaction_mode", of("interactionMode")),
            ("active_provider_thread_id", of("activeProviderThreadId")),
            ("created_at", of("createdAt")),
            ("updated_at", of("updatedAt")),
            ("archived_at", of("archivedAt")),
            ("deleted_at", of("deletedAt")),
            ("payload_json", thread.to_string().into()),
        ],
    )
}

/// What a command led to before, when it is sent again: the app repeats one whose answer was lost.
pub enum Receipt {
    Accepted(i64),
    Rejected(String),
}

pub fn receipt(tx: &rusqlite::Connection, command: &str) -> Result<Option<Receipt>, Failure> {
    Ok(tx
        .prepare_cached(
            "SELECT status, result_sequence, error FROM orchestration_command_receipts WHERE command_id = ?1",
        )?
        .query_row([command], |row| {
            let status: String = row.get(0)?;
            Ok(if status == "accepted" {
                Receipt::Accepted(row.get(1)?)
            } else {
                Receipt::Rejected(row.get::<_, Option<String>>(2)?.unwrap_or_default())
            })
        })
        .optional()?)
}

pub fn write_receipt(
    tx: &Transaction,
    (command, kind): (&str, &str),
    (aggregate, id): (&str, &str),
    result: Result<i64, &str>,
) -> Result<(), Failure> {
    let sequence = match result {
        Ok(sequence) if sequence > 0 => sequence,
        _ => tx
            .prepare_cached(
                "SELECT coalesce(max(sequence), 0) FROM orchestration_events WHERE stream_id = ?1",
            )?
            .query_row([id], |row| row.get(0))?,
    };
    tx.prepare_cached(
        "INSERT INTO orchestration_command_receipts (command_id, aggregate_kind, aggregate_id,
           accepted_at, result_sequence, status, error, command_type)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?
    .execute(params![
        command,
        aggregate,
        id,
        time::now(),
        sequence,
        if result.is_ok() {
            "accepted"
        } else {
            "rejected"
        },
        result.err(),
        kind,
    ])?;
    Ok(())
}

/// Work that must still happen after this transaction, also when the server stops before it did.
pub fn leave_work(
    tx: &Transaction,
    thread: &str,
    command: &str,
    kind: &str,
    run: &str,
    more: &[(&str, &str)],
) -> Result<(), Failure> {
    let mut payload = Map::from_iter([
        ("type".to_owned(), json!(kind)),
        ("runId".to_owned(), json!(run)),
    ]);
    payload.extend(
        more.iter()
            .map(|(name, value)| ((*name).to_owned(), json!(value))),
    );
    let now = time::now();
    tx.prepare_cached(
        "INSERT INTO orchestration_v2_effect_outbox (effect_id, command_id, thread_id, effect_type,
           payload_json, status, attempt_count, available_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'pending', 0, ?6, ?6, ?6) ON CONFLICT(effect_id) DO NOTHING",
    )?
    .execute(params![
        work_id(kind, run),
        command,
        thread,
        kind,
        Value::Object(payload).to_string(),
        now
    ])?;
    Ok(())
}

fn work_id(kind: &str, run: &str) -> String {
    format!("effect:{kind}:{run}")
}

pub fn work_done(
    tx: &Transaction,
    kind: &str,
    run: &str,
    result: Result<(), &str>,
) -> Result<(), Failure> {
    let status = if result.is_ok() {
        "succeeded"
    } else {
        "failed"
    };
    tx.prepare_cached(
        "UPDATE orchestration_v2_effect_outbox SET status = ?1, attempt_count = attempt_count + 1,
           lease_owner = NULL, lease_expires_at = NULL, updated_at = ?2, completed_at = ?2, last_error = ?3
         WHERE effect_type = ?4 AND json_extract(payload_json, '$.runId') = ?5
           AND status IN ('pending', 'running')",
    )?
    .execute(params![status, time::now(), result.err(), kind, run])?;
    Ok(())
}
