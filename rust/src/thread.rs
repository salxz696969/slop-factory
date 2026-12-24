//! One thread: its opening snapshot, older pages, and the events after them.

use crate::db::Failure;
use crate::wire;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// How much of a history one answer holds, as in `threadHistoryPaging.ts`.
#[derive(Clone, Copy)]
struct Limits {
    user_turns: usize,
    items: usize,
    /// Used once the history has a turn that a person started.
    turn_items: usize,
    raw_turns: usize,
    bytes: usize,
}

const OPENING: Limits = Limits {
    user_turns: 10,
    items: 75,
    turn_items: 500,
    raw_turns: 150,
    bytes: 1_048_576,
};
const OLDER: Limits = Limits {
    user_turns: 40,
    items: 150,
    turn_items: 1_000,
    raw_turns: 300,
    bytes: 2 * 1_048_576,
};

#[derive(Serialize, Deserialize)]
struct Cursor {
    v: u8,
    seq: i64,
    st: String,
    si: String,
    p: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    o: Option<i64>,
}

struct Row {
    source_thread_id: String,
    id: String,
    ordinal: i64,
    visibility: &'static str,
    run_id: Option<String>,
    message_id: Option<String>,
    json: String,
}

struct Window {
    /// Oldest first.
    rows: Vec<Row>,
    has_more: bool,
}

/// Where a thread's rows come from. A fork shows its own rows, then a marker, then its source's.
struct Segment {
    thread_id: String,
    /// For a source: the fork, whose list names the runs it had when the fork was made.
    fork_id: Option<String>,
    marker: Option<Row>,
}

fn quote(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

pub fn snapshot_sequence(connection: &Connection) -> Result<i64, Failure> {
    Ok(connection
        .prepare_cached(
            "SELECT coalesce(max(sequence), 0) FROM orchestration_events
             WHERE aggregate_kind = 'project'
                OR (application_event_version = 2 AND aggregate_kind = 'thread')",
        )?
        .query_row([], |row| row.get(0))?)
}

fn segments(connection: &Connection, thread_id: &str) -> Result<Vec<Segment>, Failure> {
    let mut found = vec![Segment {
        thread_id: thread_id.to_owned(),
        fork_id: None,
        marker: None,
    }];
    let mut statement = connection.prepare_cached(
        "SELECT json_extract(payload_json, '$.forkedFrom.threadId'),
                json_extract(payload_json, '$.forkedFrom.runId'),
                json_extract(payload_json, '$.createdAt')
         FROM orchestration_v2_projection_threads
         WHERE thread_id = ?1 AND json_extract(payload_json, '$.forkedFrom.type') = 'run'
           AND json_extract(payload_json, '$.lineage.sideChat') IS NOT 1",
    )?;
    let mut seen = HashSet::from([thread_id.to_owned()]);
    let mut current = thread_id.to_owned();
    loop {
        let fork: Option<(String, String, String)> = statement
            .query_row([&current], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()?;
        let Some((source, run, created_at)) = fork else {
            return Ok(found);
        };
        if !seen.insert(source.clone()) {
            return Ok(found);
        }
        let id = format!("turn-item:fork:{current}");
        let json = serde_json::json!({
            "id": id, "threadId": current, "runId": null, "nodeId": null, "providerTurnId": null,
            "nativeItemRef": null, "parentItemId": null, "ordinal": 0, "status": "completed",
            "title": "Forked from conversation", "startedAt": null, "completedAt": created_at,
            "updatedAt": created_at, "type": "fork",
            "source": { "type": "run", "threadId": source, "runId": run },
            "targetThreadId": current,
        })
        .to_string();
        found.push(Segment {
            marker: Some(Row {
                source_thread_id: source.clone(),
                id,
                ordinal: 0,
                visibility: if current == thread_id {
                    "synthetic"
                } else {
                    "inherited"
                },
                run_id: None,
                message_id: None,
                json,
            }),
            thread_id: source.clone(),
            fork_id: Some(current),
        });
        current = source;
    }
}

/// Rows the timeline does not show: rolled back runs, and input that never reached the agent.
const VISIBLE: &str = "
    AND NOT EXISTS (
      SELECT 1 FROM orchestration_v2_projection_runs run
      WHERE run.run_id = item.run_id AND run.status IN ('rolled_back', 'queued', 'cancelled')
        AND (
          (run.status = 'rolled_back' AND ?4 IS NULL)
          OR (
            run.status <> 'rolled_back' AND item.type = 'user_message'
            AND json_extract(run.payload_json, '$.startedAt') IS NULL
            AND json_extract(item.payload_json, '$.inputIntent') = 'queued_turn'
          )
        )
    )
    AND (
      ?4 IS NULL OR item.run_id IN (
        SELECT inherited.value FROM orchestration_v2_projection_threads fork,
          json_each(coalesce(fork.fork_run_ids_json, '[]')) inherited
        WHERE fork.thread_id = ?4
      )
    )";

/// Walks the history from its end, or from a cursor, until a limit is reached.
fn read_window(
    connection: &Connection,
    thread_id: &str,
    cursor: Option<&Cursor>,
    limits: Option<Limits>,
) -> Result<Window, Failure> {
    let segments = segments(connection, thread_id)?;
    let has_user_turn: bool = connection
        .prepare_cached(
            "SELECT EXISTS (
               SELECT 1 FROM orchestration_v2_projection_turn_items
               WHERE thread_id = ?1 AND type = 'user_message'
                 AND json_extract(payload_json, '$.createdBy') = 'user'
                 AND json_extract(payload_json, '$.inputIntent') IN ('turn_start', 'queued_turn'))",
        )?
        .query_row([thread_id], |row| row.get(0))?;
    let max_items = limits.map_or(usize::MAX, |limits| {
        if has_user_turn {
            limits.turn_items
        } else {
            limits.items
        }
    });

    let mut statement = connection.prepare_cached(&format!(
        "SELECT item.turn_item_id, item.ordinal, item.type, item.payload_json, item.run_id
         FROM orchestration_v2_projection_turn_items item
         WHERE item.thread_id = ?1 AND (item.ordinal, item.turn_item_id) < (?2, ?3) {VISIBLE}
         ORDER BY item.ordinal DESC, item.turn_item_id DESC"
    ))?;
    let mut rows: Vec<Row> = Vec::new();
    let mut bytes = 0;
    let (mut user_turns, mut raw_turns) = (0, 0);
    let mut reached = cursor.is_none();

    'segments: for segment in segments {
        let from_cursor = cursor.filter(|cursor| !reached && cursor.st == segment.thread_id);
        if let Some(marker) = segment.marker
            && reached
        {
            if rows.len() >= max_items {
                return Ok(finish(rows, true));
            }
            rows.push(marker);
        }
        // The cursor of a marker names the source thread, whose rows all come after it.
        let (ordinal, id) = match from_cursor {
            Some(cursor) if cursor.si.starts_with("turn-item:fork:") => (i64::MAX, ""),
            Some(cursor) => (cursor.o.unwrap_or(i64::MAX), cursor.si.as_str()),
            None if reached => (i64::MAX, ""),
            None => continue 'segments,
        };
        reached = true;
        let mut found =
            statement.query(params![segment.thread_id, ordinal, id, segment.fork_id])?;
        while let Some(row) = found.next()? {
            if let Some(limits) = limits
                && !rows.is_empty()
                && (rows.len() >= max_items
                    || (has_user_turn
                        && (user_turns >= limits.user_turns || raw_turns >= limits.raw_turns)))
            {
                return Ok(finish(rows, true));
            }
            let kind = row.get_ref(2)?.as_str()?;
            let json = wire::turn_item(kind, row.get(3)?)?;
            let local = segment.fork_id.is_none();
            // A local row is sent twice: in the timeline and in the thread's own records.
            let cost = json.len() * if local { 2 } else { 1 } + 300;
            if limits.is_some_and(|limits| !rows.is_empty() && bytes + cost > limits.bytes) {
                return Ok(finish(rows, true));
            }
            bytes += cost;
            let mut message_id = None;
            if matches!(kind, "user_message" | "assistant_message") {
                let fields = wire::Fields::parse(&json)?;
                message_id = fields.text("messageId").map(str::to_owned);
                let starts = kind == "user_message"
                    && matches!(
                        fields.text("inputIntent"),
                        Some("turn_start" | "queued_turn")
                    );
                raw_turns += usize::from(starts);
                user_turns += usize::from(starts && fields.text("createdBy") == Some("user"));
            }
            rows.push(Row {
                source_thread_id: segment.thread_id.clone(),
                id: row.get(0)?,
                ordinal: row.get(1)?,
                visibility: if local { "local" } else { "inherited" },
                run_id: row.get(4)?,
                message_id,
                json,
            });
        }
    }
    let mut trimmed = false;
    if let Some(limits) = limits
        && cursor.is_none()
        && user_turns == 0
        && rows.len() > limits.items
    {
        rows.truncate(limits.items);
        trimmed = true;
    }
    Ok(finish(rows, trimmed))
}

fn finish(mut rows: Vec<Row>, has_more: bool) -> Window {
    rows.reverse();
    Window { rows, has_more }
}

impl Window {
    fn cursor(&self, sequence: i64) -> String {
        match self.rows.first() {
            Some(oldest) if self.has_more => {
                let cursor = Cursor {
                    v: 1,
                    seq: sequence,
                    st: oldest.source_thread_id.clone(),
                    si: oldest.id.clone(),
                    p: 0,
                    o: (oldest.visibility != "synthetic").then_some(oldest.ordinal),
                };
                let json = serde_json::to_vec(&cursor).unwrap_or_default();
                format!("\"{}\"", URL_SAFE_NO_PAD.encode(json))
            }
            _ => "null".to_owned(),
        }
    }

    fn write_visible(&self, out: &mut String) {
        out.push('[');
        for (position, row) in self.rows.iter().enumerate() {
            if position > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                r#"{{"position":{position},"visibility":"{}","sourceThreadId":{},"sourceItemId":{},"item":{}}}"#,
                row.visibility,
                quote(&row.source_thread_id),
                quote(&row.id),
                row.json
            );
        }
        out.push(']');
    }
}

fn write_list<I: IntoIterator<Item = String>>(out: &mut String, items: I) {
    out.push('[');
    for (index, item) in items.into_iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&item);
    }
    out.push(']');
}

fn payloads(
    connection: &Connection,
    sql: &str,
    thread_id: &str,
    first_turn: Option<i64>,
) -> Result<Vec<String>, Failure> {
    let mut statement = connection.prepare_cached(sql)?;
    let rows = statement.query_map(params![thread_id, first_turn], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The thread's other records, in the original's order. `?2` is the ordinal of the first turn in
/// view: what belongs to an earlier, finished turn is left out. Without it, everything is sent.
const RECORDS: [(&str, &str); 11] = [
    (
        "runs",
        "SELECT payload_json FROM orchestration_v2_projection_runs
         WHERE thread_id = ?1 AND (?2 IS NULL OR ordinal >= ?2
           OR status IN ('queued', 'preparing', 'starting', 'running', 'waiting'))
         ORDER BY ordinal",
    ),
    (
        "attempts",
        "SELECT a.payload_json FROM orchestration_v2_projection_run_attempts a
         WHERE a.thread_id = ?1 AND (?2 IS NULL OR a.run_id IN (
           SELECT run_id FROM orchestration_v2_projection_runs
           WHERE thread_id = ?1 AND (ordinal >= ?2
             OR status IN ('queued', 'preparing', 'starting', 'running', 'waiting'))))
         ORDER BY a.run_id, a.attempt_ordinal",
    ),
    (
        "nodes",
        // By row number from the indexes, so an earlier turn's steps are never read.
        "SELECT n.payload_json FROM orchestration_v2_projection_nodes n
         WHERE n.rowid IN (
           SELECT rowid FROM orchestration_v2_projection_nodes WHERE thread_id = ?1 AND ?2 IS NULL
           UNION
           SELECT owned.rowid FROM orchestration_v2_projection_runs r
           CROSS JOIN orchestration_v2_projection_nodes owned
             ON owned.thread_id = ?1 AND owned.run_id = r.run_id
           WHERE r.thread_id = ?1 AND r.ordinal >= ?2
           UNION
           SELECT rowid FROM orchestration_v2_projection_nodes WHERE thread_id = ?1 AND run_id IS NULL
           UNION
           SELECT rowid FROM orchestration_v2_projection_nodes
           WHERE thread_id = ?1 AND status IN ('pending', 'starting', 'running', 'waiting'))
         ORDER BY coalesce(n.started_at, ''), n.node_id",
    ),
    (
        "subagents",
        "SELECT payload_json FROM orchestration_v2_projection_subagents
         WHERE thread_id = ?1 AND ?2 IS ?2 ORDER BY rowid",
    ),
    (
        "providerSessions",
        "SELECT s.payload_json FROM orchestration_v2_projection_provider_session_bindings b
         JOIN orchestration_v2_projection_provider_sessions s USING (provider_session_id)
         WHERE b.thread_id = ?1 AND ?2 IS ?2 ORDER BY s.updated_at, s.provider_session_id",
    ),
    (
        "providerThreads",
        "SELECT payload_json FROM orchestration_v2_projection_provider_threads
         WHERE thread_id = ?1 AND ?2 IS ?2
         ORDER BY coalesce(first_run_ordinal, 0), provider_thread_id",
    ),
    (
        "providerTurns",
        "SELECT t.payload_json FROM orchestration_v2_projection_provider_turns t
         WHERE t.thread_id = ?1 AND (?2 IS NULL OR t.run_attempt_id IS NULL
           OR t.status NOT IN ('completed', 'failed', 'interrupted', 'cancelled')
           OR t.run_attempt_id IN (
             SELECT a.attempt_id FROM orchestration_v2_projection_run_attempts a
             JOIN orchestration_v2_projection_runs r ON r.run_id = a.run_id
             WHERE a.thread_id = ?1 AND r.ordinal >= ?2))
         ORDER BY t.provider_thread_id, t.ordinal",
    ),
    (
        "runtimeRequests",
        "SELECT payload_json FROM orchestration_v2_projection_runtime_requests
         WHERE thread_id = ?1 AND ?2 IS ?2 ORDER BY created_at, runtime_request_id",
    ),
    (
        "checkpointScopes",
        "SELECT payload_json FROM orchestration_v2_projection_checkpoint_scopes
         WHERE thread_id = ?1 AND ?2 IS ?2 ORDER BY ordinal_within_parent, scope_id",
    ),
    (
        "checkpoints",
        "SELECT payload_json FROM orchestration_v2_projection_checkpoints
         WHERE thread_id = ?1 AND ?2 IS ?2 ORDER BY scope_id, ordinal_within_scope",
    ),
    (
        "contextTransfers",
        "SELECT payload_json FROM orchestration_v2_projection_context_transfers
         WHERE (source_thread_id = ?1 OR target_thread_id = ?1) AND ?2 IS ?2 ORDER BY rowid",
    ),
];

/// The ordinal of the oldest turn a window shows, or nothing when it shows no turn.
fn first_turn(connection: &Connection, window: &Window) -> Result<Option<i64>, Failure> {
    let local = window.rows.iter().filter(|row| row.visibility == "local");
    let ids: Vec<_> = local.filter_map(|row| row.run_id.as_ref()).collect();
    Ok(connection
        .prepare_cached(
            "SELECT min(ordinal) FROM orchestration_v2_projection_runs
             WHERE run_id IN (SELECT value FROM json_each(?1))",
        )?
        .query_row([serde_json::json!(ids).to_string()], |row| row.get(0))?)
}

/// All messages, or those a window needs: its own, a live run's, and the latest run's.
fn messages(
    connection: &Connection,
    thread_id: &str,
    window: Option<&Window>,
) -> Result<Vec<String>, Failure> {
    let wanted = window.map(|window| {
        let ids: Vec<_> = window
            .rows
            .iter()
            .filter_map(|row| row.message_id.as_ref())
            .collect();
        serde_json::json!(ids).to_string()
    });
    let mut statement = connection.prepare_cached(
        "WITH live AS (
           SELECT run_id, json_extract(payload_json, '$.userMessageId') AS prompt_id
           FROM orchestration_v2_projection_runs run
           WHERE thread_id = ?1 AND (
             status IN ('preparing', 'starting', 'running', 'waiting', 'queued')
             OR ordinal = (SELECT max(ordinal) FROM orchestration_v2_projection_runs WHERE thread_id = ?1))
         )
         SELECT message.payload_json FROM orchestration_v2_projection_messages message
         WHERE message.thread_id = ?1 AND (
           ?2 IS NULL
           OR message.message_id IN (SELECT value FROM json_each(?2))
           OR message.message_id IN (SELECT prompt_id FROM live)
           OR message.run_id IN (SELECT run_id FROM live)
           -- The text search is a cheap first look: parsing every message would cost far more.
           OR (instr(message.payload_json, '\"delegatedCompletion\"')
             AND json_type(message.payload_json, '$.delegatedCompletion') IS NOT NULL)
           OR (instr(message.payload_json, '\"workflowScript\"')
             AND json_extract(message.payload_json, '$.workflowScript') = 1))
         ORDER BY coalesce((
             SELECT min(item.ordinal) FROM orchestration_v2_projection_turn_items item
               INDEXED BY orchestration_v2_projection_turn_items_message_ordinal_idx
             WHERE item.thread_id = ?1 AND item.type IN ('user_message', 'assistant_message')
               AND json_valid(item.payload_json)
               AND json_extract(item.payload_json, '$.messageId') = message.message_id
           ), 9007199254740991), message.created_at, message.message_id",
    )?;
    let rows = statement.query_map(params![thread_id, wanted], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Live plans whole; a plan the window shows is a stub, because its text is in the item.
fn plans(
    connection: &Connection,
    thread_id: &str,
    window: &Window,
) -> Result<Vec<String>, Failure> {
    let mut statement = connection.prepare_cached(
        "SELECT plan.payload_json, plan.kind, plan.status, plan.plan_id, run.ordinal
         FROM orchestration_v2_projection_plans plan
         LEFT JOIN orchestration_v2_projection_runs run ON run.run_id = plan.run_id
         WHERE plan.thread_id = ?1 ORDER BY plan.plan_id",
    )?;
    type PlanRow = (String, String, String, String, Option<i64>);
    let rows: Vec<PlanRow> = statement
        .query_map([thread_id], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    let latest = rows
        .iter()
        .filter(|(_, kind, status, _, ordinal)| {
            kind == "todo_list" && status != "superseded" && ordinal.is_some()
        })
        .max_by_key(|(_, _, _, _, ordinal)| *ordinal)
        .map(|(_, _, _, id, _)| id.clone());
    let mut shown = HashSet::new();
    for row in window.rows.iter().filter(|row| row.visibility == "local") {
        if row.json.contains("\"planId\"")
            && let Some(id) = wire::Fields::parse(&row.json)?.raw("planId")
        {
            shown.insert(id.to_owned());
        }
    }
    let mut out = Vec::new();
    for (json, kind, status, id, _) in rows {
        if status == "active" || latest.as_deref() == Some(&id) {
            out.push(json);
        } else if shown.contains(&quote(&id)) {
            let (without, added): (&[&str], &[(&str, &str)]) = if kind == "proposed_plan" {
                (&[], &[("markdown", "\"\""), ("detailInTurnItem", "true")])
            } else {
                (&["explanation"], &[("detailInTurnItem", "true")])
            };
            out.push(wire::Fields::parse(&json)?.rebuild(without, added));
        }
    }
    Ok(out)
}

fn handoffs(
    connection: &Connection,
    thread_id: &str,
    window: Option<&Window>,
) -> Result<Vec<String>, Failure> {
    let mut statement = connection.prepare_cached(
        "SELECT context_handoff_id, status, payload_json
         FROM orchestration_v2_projection_context_handoffs WHERE thread_id = ?1 ORDER BY rowid",
    )?;
    let mut rows = statement.query([thread_id])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let live = matches!(row.get_ref(1)?.as_str()?, "pending" | "ready");
        let shown = live
            || window.is_none_or(|window| {
                window
                    .rows
                    .iter()
                    .any(|item| item.visibility == "local" && item.json.contains(&quote(&id)))
            });
        if shown {
            let json = wire::context_handoff(row.get_ref(2)?.as_str()?)?;
            out.push(if live || window.is_none() {
                json
            } else {
                wire::Fields::parse(&json)?.rebuild(&[], &[("detailInTurnItem", "true")])
            });
        }
    }
    Ok(out)
}

/// A whole thread, as a launch answers it.
pub fn projection(connection: &Connection, thread_id: &str) -> Result<Option<String>, Failure> {
    let Some((_, item)) = snapshot(connection, thread_id, false)? else {
        return Ok(None);
    };
    Ok(wire::Fields::parse(&item)?
        .raw("projection")
        .map(str::to_owned))
}

/// Some parts of a thread, which the app asks for when it lacks them. The others come empty.
pub fn parts(
    connection: &Connection,
    thread_id: &str,
    wanted: &[&str],
) -> Result<Option<String>, Failure> {
    let Some((_, item)) = snapshot(connection, thread_id, true)? else {
        return Ok(None);
    };
    let whole: serde_json::Value = serde_json::from_str(&item)?;
    let mut out = whole["projection"].clone();
    for (name, value) in out.as_object_mut().into_iter().flatten() {
        let kept =
            matches!(name.as_str(), "thread" | "updatedAt") || wanted.contains(&name.as_str());
        if value.is_array() && !kept {
            *value = serde_json::json!([]);
        }
    }
    out["visibleTurnItems"] = serde_json::json!([]);
    Ok(Some(out.to_string()))
}

/// The first message of a thread subscription. `None` when there is no such thread.
pub fn snapshot(
    connection: &Connection,
    thread_id: &str,
    bounded: bool,
) -> Result<Option<(i64, String)>, Failure> {
    let thread: Option<String> = connection
        .prepare_cached(
            "SELECT payload_json FROM orchestration_v2_projection_threads WHERE thread_id = ?1",
        )?
        .query_row([thread_id], |row| row.get(0))
        .optional()?;
    let Some(thread) = thread else {
        return Ok(None);
    };
    let sequence = snapshot_sequence(connection)?;
    let window = read_window(connection, thread_id, None, bounded.then_some(OPENING))?;
    let scope = bounded.then_some(&window);

    let mut out = String::with_capacity(256 * 1024);
    let _ = write!(
        out,
        r#"{{"kind":"snapshot","snapshotSequence":{sequence},"projection":{{"thread":{thread}"#
    );
    let first_turn = match scope {
        Some(window) => first_turn(connection, window)?,
        None => None,
    };
    for (name, sql) in RECORDS {
        let _ = write!(out, r#","{name}":"#);
        write_list(&mut out, payloads(connection, sql, thread_id, first_turn)?);
    }
    out.push_str(r#","messages":"#);
    write_list(&mut out, messages(connection, thread_id, scope)?);
    out.push_str(r#","plans":"#);
    write_list(
        &mut out,
        match scope {
            Some(window) => plans(connection, thread_id, window)?,
            None => payloads(
                connection,
                "SELECT payload_json FROM orchestration_v2_projection_plans WHERE thread_id = ?1 AND ?2 IS ?2 ORDER BY plan_id",
                thread_id,
                None,
            )?,
        },
    );
    out.push_str(r#","contextHandoffs":"#);
    write_list(&mut out, handoffs(connection, thread_id, scope)?);
    out.push_str(r#","turnItems":"#);
    let local = window.rows.iter().filter(|row| row.visibility == "local");
    write_list(&mut out, local.map(|row| row.json.clone()));
    out.push_str(r#","visibleTurnItems":"#);
    window.write_visible(&mut out);
    let updated_at = wire::Fields::parse(&thread)?
        .raw("updatedAt")
        .unwrap_or("null");
    let _ = write!(out, r#","updatedAt":{updated_at}}}"#);
    if bounded {
        let latest: Option<i64> = connection
            .prepare_cached(
                "SELECT max(ordinal) FROM orchestration_v2_projection_turn_items WHERE thread_id = ?1",
            )?
            .query_row([thread_id], |row| row.get(0))?;
        let _ = write!(
            out,
            r#","historyCursor":{},"hasMoreHistory":{},"latestLocalTurnOrdinal":{}"#,
            window.cursor(sequence),
            window.has_more,
            latest.map_or("null".to_owned(), |ordinal| ordinal.to_string())
        );
    }
    out.push('}');
    Ok(Some((sequence, out)))
}

/// An older page. `None` when the cursor is not one of ours.
pub fn history_page(
    connection: &Connection,
    thread_id: &str,
    cursor: &str,
) -> Result<Option<String>, Failure> {
    let cursor: Option<Cursor> = URL_SAFE_NO_PAD
        .decode(cursor)
        .ok()
        .and_then(|json| serde_json::from_slice(&json).ok());
    let Some(cursor) = cursor else {
        return Ok(None);
    };
    let sequence = snapshot_sequence(connection)?;
    let window = read_window(connection, thread_id, Some(&cursor), Some(OLDER))?;
    let ids: Vec<_> = window
        .rows
        .iter()
        .filter_map(|row| row.message_id.as_ref())
        .collect();
    let mut out = format!(r#"{{"snapshotSequence":{sequence},"items":"#);
    window.write_visible(&mut out);
    let _ = write!(
        out,
        r#","nextCursor":{},"hasMoreHistory":{},"messages":"#,
        window.cursor(sequence),
        window.has_more
    );
    let mut statement = connection.prepare_cached(
        "SELECT payload_json FROM orchestration_v2_projection_messages
         WHERE message_id IN (SELECT value FROM json_each(?1))",
    )?;
    let rows = statement.query_map([serde_json::json!(ids).to_string()], |row| row.get(0))?;
    write_list(&mut out, rows.collect::<Result<Vec<String>, _>>()?);
    out.push('}');
    Ok(Some(out))
}

/// One whole item, which the client asks for when a person opens it.
pub fn turn_item(
    connection: &Connection,
    thread_id: &str,
    item_id: &str,
) -> Result<Option<String>, Failure> {
    Ok(connection
        .prepare_cached(
            "SELECT payload_json FROM orchestration_v2_projection_turn_items
             WHERE thread_id = ?1 AND turn_item_id = ?2",
        )?
        .query_row([thread_id, item_id], |row| row.get(0))
        .optional()?)
}

/// The worktree a thread works in, when it has one of its own.
pub fn worktree(connection: &Connection, thread_id: &str) -> Result<Option<String>, Failure> {
    let path: Option<Option<String>> = connection
        .prepare_cached(
            "SELECT json_extract(payload_json, '$.worktreePath')
             FROM orchestration_v2_projection_threads WHERE thread_id = ?1",
        )?
        .query_row([thread_id], |row| row.get(0))
        .optional()?;
    Ok(path.flatten())
}

/// The thread's events after a sequence, as the client's stream items, with the last sequence.
/// Consecutive updates of one record inside a batch collapse into the newest, as the original's
/// 50 ms coalescing does.
pub fn events_after(
    connection: &Connection,
    thread_id: &str,
    after: i64,
    limit: usize,
) -> Result<(i64, Vec<String>), Failure> {
    let mut statement = connection.prepare_cached(
        "SELECT sequence, event_id, event_type, occurred_at, payload_json, metadata_json
         FROM orchestration_events INDEXED BY idx_orchestration_events_agent_stream_sequence
         WHERE stream_id = ?1 AND sequence > ?2
           AND application_event_version = 2 AND aggregate_kind = 'thread'
         ORDER BY sequence LIMIT ?3",
    )?;
    let mut rows = statement.query(params![thread_id, after, limit as i64])?;
    let mut last = after;
    let mut items: Vec<Option<String>> = Vec::new();
    let mut newest: HashMap<String, usize> = HashMap::new();
    while let Some(row) = rows.next()? {
        last = row.get(0)?;
        let kind = row.get_ref(2)?.as_str()?;
        let mut payload: String = row.get(4)?;
        if kind.ends_with(".updated") && kind != "thread.metadata-updated" {
            let fields = wire::Fields::parse(&payload)?;
            if let Some(id) = fields.text("id")
                && let Some(older) = newest.insert(format!("{kind} {id}"), items.len())
            {
                items[older] = None;
            }
            if kind == "turn-item.updated" {
                let item_type = fields.text("type").unwrap_or_default().to_owned();
                payload = wire::turn_item(&item_type, payload)?;
            }
        }
        if kind == "context-handoff.updated" {
            payload = wire::context_handoff(&payload)?;
        }
        let metadata = wire::Fields::parse(row.get_ref(5)?.as_str()?)?;
        let known = [
            "runId",
            "nodeId",
            "driver",
            "providerInstanceId",
            "rawEventId",
            "cleanup",
        ];
        let mut event = format!(
            r#"{{"kind":"event","sequence":{last},"event":{{"id":{},"threadId":{},"type":"{kind}","occurredAt":"{}""#,
            quote(row.get_ref(1)?.as_str()?),
            quote(thread_id),
            row.get_ref(3)?.as_str()?,
        );
        for name in known {
            if let Some(raw) = metadata.raw(name) {
                let _ = write!(event, r#","{name}":{raw}"#);
            }
        }
        let _ = write!(event, r#","payload":{payload}}}}}"#);
        items.push(Some(event));
    }
    Ok((last, items.into_iter().flatten().collect()))
}

/// Whether the log still has every event after a sequence: the original removes old ones.
pub fn holds(connection: &Connection, after: i64) -> Result<bool, Failure> {
    let removed: Option<i64> = connection
        .prepare_cached(
            "SELECT last_sequence FROM orchestration_v2_projection_metadata
             WHERE projection_name = 'event-log-prune-mark'",
        )?
        .query_row([], |row| row.get(0))
        .optional()?;
    Ok(after >= removed.unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history(turns: i64) -> Connection {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE orchestration_v2_projection_threads (thread_id, payload_json, fork_run_ids_json);
                 CREATE TABLE orchestration_v2_projection_runs (run_id, thread_id, ordinal, status, payload_json);
                 CREATE TABLE orchestration_v2_projection_turn_items (turn_item_id, thread_id, run_id, ordinal, type, status, payload_json);",
            )
            .unwrap();
        for turn in 0..turns {
            connection
                .execute(
                    "INSERT INTO orchestration_v2_projection_runs VALUES ('r' || ?1, 't', ?1, 'completed', '{}')",
                    [turn],
                )
                .unwrap();
            for (offset, kind, json) in [
                (
                    0,
                    "user_message",
                    r#"{"createdBy":"user","inputIntent":"turn_start","messageId":"m"}"#,
                ),
                (1, "assistant_message", r#"{"messageId":"a"}"#),
            ] {
                connection
                    .execute(
                        "INSERT INTO orchestration_v2_projection_turn_items
                         VALUES ('i' || ?1, 't', 'r' || ?2, ?1, ?3, 'completed', ?4)",
                        params![turn * 2 + offset, turn, kind, json],
                    )
                    .unwrap();
            }
        }
        connection
    }

    #[test]
    fn pages_join_into_the_whole_history() {
        let connection = history(65);
        let mut window = read_window(&connection, "t", None, Some(OPENING)).unwrap();
        assert_eq!(window.rows.len(), 20);
        assert_eq!(window.rows[0].ordinal, 110);
        let mut seen: Vec<i64> = window.rows.iter().map(|row| row.ordinal).rev().collect();
        while window.has_more {
            let text = window.cursor(1);
            let json = URL_SAFE_NO_PAD.decode(text.trim_matches('"')).unwrap();
            let cursor: Cursor = serde_json::from_slice(&json).unwrap();
            window = read_window(&connection, "t", Some(&cursor), Some(OLDER)).unwrap();
            seen.extend(window.rows.iter().map(|row| row.ordinal).rev());
        }
        assert_eq!(seen, (0..130).rev().collect::<Vec<_>>());
        assert_eq!(window.cursor(1), "null");
    }
}
