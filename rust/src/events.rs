//! The writer. An event, the rows that show its effect, the command's receipt and the work that
//! follows from it are stored in one transaction, as `EventSink.ts` and `ProjectionStore.ts` do.

use crate::db::Failure;
use crate::time;
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, Transaction, params, params_from_iter};
use serde_json::{Map, Value, json};

/// Something that happened in a thread. `payload` is the whole record as it is afterwards.
#[derive(Clone, Debug)]
pub struct Event {
    pub kind: &'static str,
    pub thread: String,
    pub run: Option<String>,
    pub node: Option<String>,
    pub driver: Option<String>,
    pub instance: Option<String>,
    pub payload: Value,
}

impl Event {
    pub fn new(kind: &'static str, thread: &str, payload: Value) -> Self {
        Event {
            kind,
            thread: thread.to_owned(),
            run: None,
            node: None,
            driver: None,
            instance: None,
            payload,
        }
    }
}

/// The rows of one kind of record: its table, its key, and the columns copied from the payload.
struct Table {
    name: &'static str,
    key: &'static str,
    columns: &'static [(&'static str, &'static str)],
}

/// `@thread` is the event's thread; `@null` clears what an older writer put there.
fn table(kind: &str) -> Option<Table> {
    let of = |name, key, columns| Some(Table { name, key, columns });
    match kind.split_once('.').map_or(kind, |(record, _)| record) {
        "thread" => of(
            "threads",
            "thread_id",
            &[
                ("project_id", "projectId"),
                ("title", "title"),
                ("default_provider", "providerInstanceId"),
                ("runtime_mode", "runtimeMode"),
                ("interaction_mode", "interactionMode"),
                ("active_provider_thread_id", "activeProviderThreadId"),
                ("created_at", "createdAt"),
                ("updated_at", "updatedAt"),
                ("archived_at", "archivedAt"),
                ("deleted_at", "deletedAt"),
                ("provider_instance_id", "providerInstanceId"),
            ],
        ),
        "run" => of(
            "runs",
            "run_id",
            &[
                ("thread_id", "@thread"),
                ("ordinal", "ordinal"),
                ("provider", "providerInstanceId"),
                ("provider_thread_id", "providerThreadId"),
                ("status", "status"),
                ("requested_at", "requestedAt"),
                ("completed_at", "completedAt"),
                ("provider_instance_id", "providerInstanceId"),
            ],
        ),
        "run-attempt" => of(
            "run_attempts",
            "attempt_id",
            &[
                ("thread_id", "@thread"),
                ("run_id", "runId"),
                ("attempt_ordinal", "attemptOrdinal"),
                ("root_node_id", "rootNodeId"),
                ("provider", "providerInstanceId"),
                ("provider_thread_id", "providerThreadId"),
                ("provider_turn_id", "providerTurnId"),
                ("status", "status"),
                ("provider_instance_id", "providerInstanceId"),
            ],
        ),
        "node" => of(
            "nodes",
            "node_id",
            &[
                ("thread_id", "@thread"),
                ("run_id", "runId"),
                ("parent_node_id", "parentNodeId"),
                ("root_node_id", "rootNodeId"),
                ("kind", "kind"),
                ("status", "status"),
                ("provider_thread_id", "@null"),
                ("provider_turn_id", "@null"),
                ("runtime_request_id", "runtimeRequestId"),
                ("checkpoint_scope_id", "checkpointScopeId"),
                ("started_at", "startedAt"),
                ("completed_at", "completedAt"),
            ],
        ),
        "provider-session" => of(
            "provider_sessions",
            "provider_session_id",
            &[
                ("thread_id", "@thread"),
                ("provider", "providerInstanceId"),
                ("status", "status"),
                ("model", "model"),
                ("updated_at", "updatedAt"),
                ("driver", "driver"),
                ("provider_instance_id", "providerInstanceId"),
            ],
        ),
        "provider-thread" => of(
            "provider_threads",
            "provider_thread_id",
            &[
                ("thread_id", "appThreadId"),
                ("owner_node_id", "ownerNodeId"),
                ("provider", "providerInstanceId"),
                ("provider_session_id", "providerSessionId"),
                ("status", "status"),
                ("first_run_ordinal", "firstRunOrdinal"),
                ("last_run_ordinal", "lastRunOrdinal"),
                ("updated_at", "updatedAt"),
                ("driver", "driver"),
                ("provider_instance_id", "providerInstanceId"),
            ],
        ),
        "provider-turn" => of(
            "provider_turns",
            "provider_turn_id",
            &[
                ("thread_id", "@thread"),
                ("provider_thread_id", "providerThreadId"),
                ("node_id", "nodeId"),
                ("run_attempt_id", "runAttemptId"),
                ("ordinal", "ordinal"),
                ("status", "status"),
                ("started_at", "startedAt"),
                ("completed_at", "completedAt"),
            ],
        ),
        "runtime-request" => of(
            "runtime_requests",
            "runtime_request_id",
            &[
                ("thread_id", "@thread"),
                ("node_id", "nodeId"),
                ("provider_turn_id", "providerTurnId"),
                ("kind", "kind"),
                ("status", "status"),
                ("created_at", "createdAt"),
                ("resolved_at", "resolvedAt"),
            ],
        ),
        "message" => of(
            "messages",
            "message_id",
            &[
                ("thread_id", "threadId"),
                ("run_id", "runId"),
                ("node_id", "nodeId"),
                ("role", "role"),
                ("streaming", "streaming"),
                ("created_at", "createdAt"),
                ("updated_at", "updatedAt"),
            ],
        ),
        "plan" => of(
            "plans",
            "plan_id",
            &[
                ("thread_id", "threadId"),
                ("run_id", "runId"),
                ("node_id", "nodeId"),
                ("kind", "kind"),
                ("status", "status"),
            ],
        ),
        "turn-item" => of(
            "turn_items",
            "turn_item_id",
            &[
                ("thread_id", "threadId"),
                ("run_id", "runId"),
                ("node_id", "nodeId"),
                ("provider_thread_id", "providerThreadId"),
                ("provider_turn_id", "providerTurnId"),
                ("parent_item_id", "parentItemId"),
                ("ordinal", "ordinal"),
                ("type", "type"),
                ("status", "status"),
                ("updated_at", "updatedAt"),
            ],
        ),
        "checkpoint-scope" => of(
            "checkpoint_scopes",
            "scope_id",
            &[
                ("thread_id", "threadId"),
                ("run_id", "runId"),
                ("node_id", "nodeId"),
                ("parent_scope_id", "parentScopeId"),
                ("provider_thread_id", "providerThreadId"),
                ("kind", "kind"),
                ("ordinal_within_parent", "ordinalWithinParent"),
                ("advances_app_run_count", "advancesAppRunCount"),
                ("created_at", "createdAt"),
            ],
        ),
        "checkpoint" => of(
            "checkpoints",
            "checkpoint_id",
            &[
                ("thread_id", "threadId"),
                ("scope_id", "scopeId"),
                ("run_id", "runId"),
                ("node_id", "nodeId"),
                ("parent_checkpoint_id", "parentCheckpointId"),
                ("ordinal_within_scope", "ordinalWithinScope"),
                ("app_run_ordinal", "appRunOrdinal"),
                ("status", "status"),
                ("captured_at", "capturedAt"),
            ],
        ),
        _ => None,
    }
}

fn sql(value: &Value) -> Sql {
    match value {
        Value::Null => Sql::Null,
        Value::Bool(flag) => Sql::Integer(i64::from(*flag)),
        Value::Number(number) => number.as_i64().map_or(Sql::Null, Sql::Integer),
        Value::String(text) => Sql::Text(text.clone()),
        other => Sql::Text(other.to_string()),
    }
}

fn project(transaction: &Transaction, event: &Event) -> Result<(), Failure> {
    let payload = &event.payload;
    if event.kind == "provider-session.detached" {
        transaction
            .prepare_cached(
                "DELETE FROM orchestration_v2_projection_provider_session_bindings
                 WHERE provider_session_id = ?1 AND thread_id = ?2",
            )?
            .execute([text(payload, "providerSessionId"), &event.thread])?;
        return Ok(());
    }
    if event.kind == "thread.visit-recorded" {
        // It says only what changed, so a long thread is not written again for being looked at.
        if let Some(mut thread) = record(transaction, "threads", &event.thread)? {
            crate::turn::merge(&mut thread, payload);
            transaction
                .prepare_cached(
                    "UPDATE orchestration_v2_projection_threads SET payload_json = ?1 WHERE thread_id = ?2",
                )?
                .execute([&thread.to_string(), &event.thread])?;
        }
        return Ok(());
    }
    let Some(table) = table(event.kind) else {
        return Err(format!("No table for {}", event.kind).into());
    };
    let mut kept = Value::Null;
    // The last count of tokens stays, because the app shows how full the conversation is.
    if table.name == "provider_turns"
        && payload.get("tokenUsage").is_none()
        && let Some(before) = record(transaction, table.name, text(payload, "id"))?
        && let Some(usage) = before.get("tokenUsage")
    {
        kept = payload.clone();
        kept["tokenUsage"] = usage.clone();
    }
    let payload = if kept.is_null() { payload } else { &kept };
    let names: Vec<_> = table.columns.iter().map(|(column, _)| *column).collect();
    let places: Vec<_> = (3..names.len() + 3)
        .map(|index| format!("?{index}"))
        .collect();
    let updates: Vec<_> = names
        .iter()
        .map(|name| format!("{name} = excluded.{name}"))
        .collect();
    let statement = format!(
        "INSERT INTO orchestration_v2_projection_{} ({key}, payload_json, {}) VALUES (?1, ?2, {})
         ON CONFLICT({key}) DO UPDATE SET payload_json = excluded.payload_json, {}",
        table.name,
        names.join(", "),
        places.join(", "),
        updates.join(", "),
        key = table.key,
    );
    let mut values = vec![sql(&payload["id"]), Sql::Text(payload.to_string())];
    values.extend(table.columns.iter().map(|(_, field)| match *field {
        "@thread" => Sql::Text(event.thread.clone()),
        "@null" => Sql::Null,
        field => sql(&payload[field]),
    }));
    transaction
        .prepare_cached(&statement)?
        .execute(params_from_iter(values))?;
    match event.kind {
        "provider-session.attached" => {
            transaction
                .prepare_cached(
                    "INSERT OR IGNORE INTO orchestration_v2_projection_provider_session_bindings
                       (provider_session_id, thread_id) VALUES (?1, ?2)",
                )?
                .execute([text(payload, "id"), &event.thread])?;
        }
        // A provider thread that is in use moves its thread's own time and pointer along.
        "provider-thread.updated" if payload["appThreadId"].is_string() => {
            let queued = payload["status"] == "not_loaded"
                && ["firstRunOrdinal", "nativeThreadRef", "providerSessionId"]
                    .iter()
                    .all(|name| payload[*name].is_null());
            if !queued
                && let Some(mut thread) =
                    record(transaction, "threads", text(payload, "appThreadId"))?
            {
                thread["activeProviderThreadId"] = payload["id"].clone();
                thread["updatedAt"] = payload["updatedAt"].clone();
                transaction
                    .prepare_cached(
                        "UPDATE orchestration_v2_projection_threads
                         SET active_provider_thread_id = ?1, updated_at = ?2, payload_json = ?3
                         WHERE thread_id = ?4",
                    )?
                    .execute([
                        text(payload, "id"),
                        text(payload, "updatedAt"),
                        &thread.to_string(),
                        text(payload, "appThreadId"),
                    ])?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// The key column of each table that `record` reads.
fn key(table: &str) -> &'static str {
    match table {
        "threads" => "thread_id",
        "runs" => "run_id",
        "run_attempts" => "attempt_id",
        "nodes" => "node_id",
        "provider_sessions" => "provider_session_id",
        "provider_threads" => "provider_thread_id",
        "provider_turns" => "provider_turn_id",
        "runtime_requests" => "runtime_request_id",
        "messages" => "message_id",
        "plans" => "plan_id",
        "turn_items" => "turn_item_id",
        "checkpoint_scopes" => "scope_id",
        _ => "checkpoint_id",
    }
}

/// One record as it is now.
pub fn record(connection: &Connection, table: &str, id: &str) -> Result<Option<Value>, Failure> {
    let json: Option<String> = connection
        .prepare_cached(&format!(
            "SELECT payload_json FROM orchestration_v2_projection_{table} WHERE {} = ?1",
            key(table)
        ))?
        .query_row([id], |row| row.get(0))
        .optional()?;
    Ok(json.as_deref().map(serde_json::from_str).transpose()?)
}

/// The records of a thread that match `condition`, which may use `?2`.
pub fn records(
    connection: &Connection,
    table: &str,
    thread: &str,
    condition: &str,
    argument: &str,
) -> Result<Vec<Value>, Failure> {
    let mut statement = connection.prepare_cached(&format!(
        "SELECT payload_json FROM orchestration_v2_projection_{table}
         WHERE thread_id = ?1 AND ?2 IS ?2 AND {condition}"
    ))?;
    let rows = statement.query_map([thread, argument], |row| row.get::<_, String>(0))?;
    let mut out = Vec::new();
    for json in rows {
        out.push(serde_json::from_str(&json?)?);
    }
    Ok(out)
}

pub fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name].as_str().unwrap_or_default()
}

/// A place in the timeline: a million places for each run, in the order things appear.
fn position(transaction: &Transaction, item: &Value) -> Result<i64, Failure> {
    let (thread, id) = (text(item, "threadId"), text(item, "id"));
    let base: i64 = transaction
        .prepare_cached(
            "SELECT coalesce((SELECT ordinal FROM orchestration_v2_projection_runs
               WHERE thread_id = ?1 AND run_id = ?2), 0) * 1000000",
        )?
        .query_row(params![thread, item["runId"].as_str()], |row| row.get(0))?;
    let known: Option<i64> = transaction
        .prepare_cached(
            "SELECT ordinal FROM orchestration_v2_turn_item_positions
             WHERE thread_id = ?1 AND turn_item_id = ?2",
        )?
        .query_row([thread, id], |row| row.get(0))
        .optional()?;
    // A message that missed its turn moves into the run that takes it up.
    let stays = known.is_some_and(|known| {
        (base..base + 1_000_000).contains(&known)
            || item["status"] == "pending"
            || item["runId"].is_null()
    });
    if let (true, Some(known)) = (stays, known) {
        return Ok(known);
    }
    let next: i64 = transaction
        .prepare_cached(
            "SELECT coalesce(max(ordinal), ?2) + 1 FROM orchestration_v2_turn_item_positions
             WHERE thread_id = ?1 AND ordinal BETWEEN ?2 AND ?2 + 999999",
        )?
        .query_row(params![thread, base], |row| row.get(0))?;
    transaction
        .prepare_cached(
            "INSERT INTO orchestration_v2_turn_item_positions (thread_id, turn_item_id, ordinal)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(thread_id, turn_item_id) DO UPDATE SET ordinal = excluded.ordinal",
        )?
        .execute(params![thread, id, next])?;
    Ok(next)
}

/// Keeps a place in the timeline for something that is not worth a row yet.
pub const PLACE: &str = "place";

/// Stores events in order with the rows that show them. Returns the last one's sequence.
pub fn store(
    transaction: &Transaction,
    command: Option<&str>,
    events: Vec<Event>,
) -> Result<i64, Failure> {
    let now = time::now();
    let mut last = 0;
    for mut event in events {
        if event.kind == PLACE {
            position(transaction, &event.payload)?;
            continue;
        }
        if event.kind == "turn-item.updated" {
            event.payload["ordinal"] = position(transaction, &event.payload)?.into();
        }
        let mut metadata = Map::new();
        for (name, value) in [
            ("runId", &event.run),
            ("nodeId", &event.node),
            ("driver", &event.driver),
            ("providerInstanceId", &event.instance),
        ] {
            if let Some(value) = value {
                metadata.insert(name.to_owned(), value.as_str().into());
            }
        }
        last = transaction
            .prepare_cached(
                "INSERT INTO orchestration_events (event_id, aggregate_kind, stream_id,
                   stream_version, event_type, occurred_at, command_id, causation_event_id,
                   correlation_id, actor_kind, payload_json, metadata_json, application_event_version)
                 VALUES (?1, 'thread', ?2,
                   coalesce((SELECT stream_version + 1 FROM orchestration_events
                     WHERE aggregate_kind = 'thread' AND stream_id = ?2
                     ORDER BY stream_version DESC LIMIT 1), 0),
                   ?3, ?4, ?5, NULL, ?5, 'server', ?6, ?7, 2)
                 RETURNING sequence",
            )?
            .query_row(
                params![
                    time::event_id(),
                    event.thread,
                    event.kind,
                    now,
                    command,
                    event.payload.to_string(),
                    Value::Object(metadata).to_string(),
                ],
                |row| row.get(0),
            )?;
        project(transaction, &event)?;
    }
    if last > 0 {
        transaction
            .prepare_cached(
                "INSERT INTO orchestration_v2_projection_metadata
                   (projection_name, schema_version, last_sequence, updated_at)
                 VALUES ('thread-projections', 2, ?1, ?2)
                 ON CONFLICT(projection_name) DO UPDATE SET
                   last_sequence = excluded.last_sequence, updated_at = excluded.updated_at",
            )?
            .execute(params![last, now])?;
    }
    Ok(last)
}

/// What became of an earlier command with this id: its sequence, or why it was refused.
pub fn receipt(
    connection: &Connection,
    command: &str,
) -> Result<Option<Result<i64, String>>, Failure> {
    Ok(connection
        .prepare_cached(
            "SELECT status, result_sequence, coalesce(error, '') FROM orchestration_command_receipts
             WHERE command_id = ?1",
        )?
        .query_row([command], |row| {
            Ok(if row.get_ref(0)?.as_str()? == "accepted" {
                Ok(row.get(1)?)
            } else {
                Err(row.get(2)?)
            })
        })
        .optional()?)
}

pub fn accept(
    transaction: &Transaction,
    command: &str,
    kind: &str,
    (aggregate, id): (&str, &str),
    outcome: Result<i64, &str>,
) -> Result<(), Failure> {
    let (sequence, status, error) = match outcome {
        Ok(sequence) => (sequence, "accepted", None),
        Err(error) => (0, "rejected", Some(error)),
    };
    transaction
        .prepare_cached(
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
            status,
            error,
            kind
        ])?;
    Ok(())
}

/// Work to do after the commit. It waits in the database, so a stop in between loses nothing.
pub fn effect(
    transaction: &Transaction,
    id: &str,
    command: &str,
    thread: &str,
    kind: &str,
    mut payload: Value,
) -> Result<(), Failure> {
    let now = time::now();
    let mut ordered = json!({ "type": kind });
    if let (Some(all), Some(more)) = (ordered.as_object_mut(), payload.as_object_mut()) {
        all.append(more);
    }
    transaction
        .prepare_cached(
            "INSERT OR IGNORE INTO orchestration_v2_effect_outbox (effect_id, command_id, thread_id,
               effect_type, payload_json, status, attempt_count, available_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'pending', 0, ?6, ?6, ?6)",
        )?
        .execute([id, command, thread, kind, &ordered.to_string(), &now])?;
    Ok(())
}
