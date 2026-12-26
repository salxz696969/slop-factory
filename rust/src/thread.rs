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
    phone: bool,
}

const OPENING: Limits = Limits {
    user_turns: 10,
    items: 75,
    turn_items: 500,
    raw_turns: 150,
    bytes: 1_048_576,
    phone: false,
};
const PHONE_OPENING: Limits = Limits {
    phone: true,
    ..OPENING
};
const OLDER: Limits = Limits {
    user_turns: 40,
    items: 150,
    turn_items: 1_000,
    raw_turns: 300,
    bytes: 2 * 1_048_576,
    phone: false,
};
const PHONE_OLDER: Limits = Limits {
    phone: true,
    ..OLDER
};
/// On the way to one entry only the size counts: the app shows nothing until the entry is there.
const JUMP: Limits = Limits {
    user_turns: usize::MAX,
    items: 4_000,
    turn_items: 4_000,
    raw_turns: usize::MAX,
    bytes: 8 * 1_048_576,
    phone: false,
};
/// A page around one entry that is far back.
const DETACHED: Limits = Limits {
    user_turns: 20,
    items: 500,
    turn_items: 500,
    raw_turns: 150,
    bytes: 1_048_576,
    phone: false,
};
/// An entry closer than this many rows loads with everything before it.
const DETACH_FROM: i64 = 1_000;
/// How far past the entry its page goes, in rows and in turns, and how far when that is too much.
const LEAD: i64 = 350;
const LEAD_TURNS: usize = 17;
const SHORT_LEAD: i64 = 30;

/// Work steps, which the view with only the conversation leaves out.
const WORK: [&str; 4] = [
    "command_execution",
    "reasoning",
    "file_change",
    "dynamic_tool",
];

/// What an app may have missed. More than this and it gets a new snapshot instead.
const REPLAY_LIMIT: usize = 128;
const REPLAY_BYTES: usize = 1_048_576;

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
    is_work: bool,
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
                is_work: false,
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

/// Walks the history from its end, or from a cursor, until a limit is reached. With `through`, an
/// entry that is there, it goes on to the start of the turn that holds the entry.
fn read_window(
    connection: &Connection,
    thread_id: &str,
    cursor: Option<&Cursor>,
    limits: Option<Limits>,
    through: Option<&str>,
) -> Result<Window, Failure> {
    let segments = segments(connection, thread_id)?;
    let phone = limits.is_some_and(|limits| limits.phone);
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
           AND (NOT ?5 OR item.type <> 'checkpoint')
         ORDER BY item.ordinal DESC, item.turn_item_id DESC"
    ))?;
    let mut rows: Vec<Row> = Vec::new();
    let mut bytes = 0;
    let (mut user_turns, mut raw_turns) = (0, 0);
    let mut reached = cursor.is_none();
    let (mut found_entry, mut whole_turn) = (false, false);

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
        let mut found = statement.query(params![
            segment.thread_id,
            ordinal,
            id,
            segment.fork_id,
            phone
        ])?;
        while let Some(row) = found.next()? {
            if let Some(limits) = limits
                && !rows.is_empty()
                && (rows.len() >= max_items
                    || whole_turn
                    || (has_user_turn
                        && (user_turns >= limits.user_turns || raw_turns >= limits.raw_turns)))
            {
                return Ok(finish(rows, true));
            }
            let kind = row.get_ref(2)?.as_str()?;
            let json = wire::turn_item(kind, row.get(3)?)?;
            let local = segment.fork_id.is_none();
            // The opening sends a local row twice: in the timeline and in the thread's own records.
            let twice = local && cursor.is_none();
            let cost = json.len() * if twice { 2 } else { 1 } + 300;
            if limits.is_some_and(|limits| !rows.is_empty() && bytes + cost > limits.bytes) {
                return Ok(finish(rows, true));
            }
            bytes += cost;
            let mut message_id = None;
            let mut starts_turn = false;
            if matches!(kind, "user_message" | "assistant_message") {
                let fields = wire::Fields::parse(&json)?;
                message_id = fields.text("messageId").map(str::to_owned);
                let starts = kind == "user_message"
                    && matches!(
                        fields.text("inputIntent"),
                        Some("turn_start" | "queued_turn")
                    );
                raw_turns += usize::from(starts);
                starts_turn = starts && fields.text("createdBy") == Some("user");
                user_turns += usize::from(starts_turn);
            }
            let id: String = row.get(0)?;
            let entry = message_id.as_ref().unwrap_or(&id);
            found_entry |= through == Some(entry.as_str());
            whole_turn |= found_entry && starts_turn;
            rows.push(Row {
                source_thread_id: segment.thread_id.clone(),
                id,
                ordinal: row.get(1)?,
                visibility: if local { "local" } else { "inherited" },
                run_id: row.get(4)?,
                message_id,
                is_work: WORK.contains(&kind),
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

/// The entry with this id, or the message with it, if it is older than a cursor.
fn is_older(
    connection: &Connection,
    thread_id: &str,
    cursor: &Cursor,
    entry: &str,
) -> Result<bool, Failure> {
    let mut statement = connection.prepare_cached(&format!(
        "SELECT EXISTS (SELECT 1 FROM orchestration_v2_projection_turn_items item
         WHERE item.thread_id = ?1 AND (item.ordinal, item.turn_item_id) < (?2, ?3)
           AND iif(item.type IN ('user_message', 'assistant_message'),
             json_extract(item.payload_json, '$.messageId'), item.turn_item_id) = ?5 {VISIBLE})"
    ))?;
    let mut reached = false;
    for segment in segments(connection, thread_id)? {
        let here = !reached && cursor.st == segment.thread_id;
        reached |= here;
        if !reached {
            continue;
        }
        let whole = !here || cursor.si.starts_with("turn-item:fork:");
        let (ordinal, id) = if whole {
            (i64::MAX, "")
        } else {
            (cursor.o.unwrap_or(i64::MAX), cursor.si.as_str())
        };
        let found: bool = statement.query_row(
            params![segment.thread_id, ordinal, id, segment.fork_id, entry],
            |row| row.get(0),
        )?;
        if found {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The oldest entry of the history, or of the conversation in it.
fn first_entry(
    connection: &Connection,
    thread_id: &str,
    conversation: bool,
) -> Result<Option<String>, Failure> {
    let mut statement = connection.prepare_cached(&format!(
        "SELECT item.turn_item_id FROM orchestration_v2_projection_turn_items item
         WHERE item.thread_id = ?1
           AND (?2 = 0 OR item.type IN ('user_message', 'assistant_message', 'proposed_plan'))
           {VISIBLE}
         ORDER BY item.ordinal, item.turn_item_id LIMIT ?3"
    ))?;
    for segment in segments(connection, thread_id)?.into_iter().rev() {
        let found = statement
            .query_row(
                params![segment.thread_id, conversation, 1, segment.fork_id],
                |row| row.get(0),
            )
            .optional()?;
        let marker = segment.marker.filter(|_| !conversation);
        if let Some(id) = found.or(marker.map(|marker| marker.id)) {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// The page around an entry far before a cursor, for an app that can show a gap in the history.
/// Nothing when the entry is near, absent, or in a thread that shows rows of another one.
fn page_around(
    connection: &Connection,
    thread_id: &str,
    cursor: &Cursor,
    entry: &str,
) -> Result<Option<Window>, Failure> {
    if cursor.st != thread_id || segments(connection, thread_id)?.len() > 1 {
        return Ok(None);
    }
    let one = |sql: &str, wanted: &str| -> Result<Option<i64>, Failure> {
        let mut statement = connection.prepare_cached(sql)?;
        let found = statement.query_row([thread_id, wanted], |row| row.get(0));
        Ok(found.optional()?)
    };
    const ITEM: &str = "SELECT ordinal FROM orchestration_v2_projection_turn_items
         WHERE thread_id = ?1 AND turn_item_id = ?2";
    const MESSAGE: &str = "SELECT ordinal FROM orchestration_v2_projection_turn_items
           INDEXED BY orchestration_v2_projection_turn_items_message_ordinal_idx
         WHERE thread_id = ?1 AND json_extract(payload_json, '$.messageId') = ?2
           AND type IN ('user_message', 'assistant_message') AND json_valid(payload_json)
         ORDER BY ordinal LIMIT 1";
    let from = one(ITEM, &cursor.si)?.or(cursor.o);
    let target = match one(MESSAGE, entry)? {
        Some(found) => Some(found),
        None => one(ITEM, entry)?,
    };
    let (Some(from), Some(target)) = (from, target) else {
        return Ok(None);
    };
    let row_past = |rows: i64| -> Result<Option<(String, i64)>, Failure> {
        let mut statement = connection.prepare_cached(
            "SELECT turn_item_id, ordinal FROM orchestration_v2_projection_turn_items
             WHERE thread_id = ?1 AND ordinal > ?2 AND ordinal < ?3
             ORDER BY ordinal LIMIT 1 OFFSET ?4",
        )?;
        let found = statement.query_row(params![thread_id, target, from, rows], |row| {
            Ok((row.get(0)?, row.get(1)?))
        });
        Ok(found.optional()?)
    };
    if row_past(DETACH_FROM)?.is_none() {
        return Ok(None);
    }
    let (Some(lead), near) = (row_past(LEAD)?, row_past(SHORT_LEAD)?) else {
        return Ok(None);
    };
    // Ending where a turn starts keeps the gap between turns.
    let turns: Vec<(String, i64)> = connection
        .prepare_cached(
            "SELECT turn_item_id, ordinal FROM orchestration_v2_projection_turn_items
             WHERE thread_id = ?1 AND type = 'user_message' AND ordinal > ?2 AND ordinal <= ?3
               AND json_extract(payload_json, '$.createdBy') = 'user'
               AND json_extract(payload_json, '$.inputIntent') IN ('turn_start', 'queued_turn')
             ORDER BY ordinal LIMIT ?4",
        )?
        .query_map(
            params![thread_id, target, lead.1, LEAD_TURNS as i64],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?
        .collect::<Result<_, _>>()?;
    let many = turns.len() == LEAD_TURNS;
    let far_enough = |ordinal: i64| -> Result<bool, Failure> {
        let rows: i64 = connection
            .prepare_cached(
                "SELECT count(*) FROM orchestration_v2_projection_turn_items
                 WHERE thread_id = ?1 AND ordinal > ?2 AND ordinal < ?3",
            )?
            .query_row(params![thread_id, target, ordinal], |row| row.get(0))?;
        Ok(rows * 2 >= LEAD)
    };
    let first = match turns.into_iter().next_back() {
        Some(turn) if many || far_enough(turn.1)? => turn,
        _ => lead,
    };
    // A page can be full before it reaches the entry, and then one that ends closer to it is tried.
    let near = near.filter(|near| near.0 != first.0);
    for (id, ordinal) in std::iter::once(first).chain(near) {
        let end = Cursor {
            v: 1,
            seq: 0,
            st: thread_id.to_owned(),
            si: id,
            p: 0,
            o: Some(ordinal),
        };
        let window = read_window(connection, thread_id, Some(&end), Some(DETACHED), None)?;
        let holds = |row: &Row| row.id == entry || row.message_id.as_deref() == Some(entry);
        if window.rows.iter().any(holds) {
            return Ok(Some(window));
        }
    }
    Ok(None)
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

/// Some parts of a thread, which the app asks for when it lacks them. The others come empty.
pub fn parts(
    connection: &Connection,
    thread_id: &str,
    wanted: &[&str],
) -> Result<Option<String>, Failure> {
    let Some((_, item)) = snapshot(connection, thread_id, true, false)? else {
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

/// The first message of a thread subscription. `None` when there is no such thread, or when it was
/// deleted: its records stay for the threads that were forked from it.
pub fn snapshot(
    connection: &Connection,
    thread_id: &str,
    bounded: bool,
    phone: bool,
) -> Result<Option<(i64, String)>, Failure> {
    let sequence = snapshot_sequence(connection)?;
    let start = format!(r#""kind":"snapshot","snapshotSequence":{sequence}"#);
    let found = opening(
        connection, thread_id, bounded, phone, phone, sequence, &start,
    )?;
    Ok(found.map(|snapshot| (sequence, snapshot)))
}

/// The same opening for a plain request. It counts only the thread's own events, so it stays the
/// same while other threads go on. With `compact`, items that the timeline has are not repeated.
pub fn bounded(
    connection: &Connection,
    thread_id: &str,
    compact: bool,
) -> Result<Option<String>, Failure> {
    let sequence: i64 = connection
        .prepare_cached(
            "SELECT coalesce(max(sequence), 0) FROM orchestration_events
             WHERE application_event_version = 2 AND aggregate_kind = 'thread' AND stream_id = ?1",
        )?
        .query_row([thread_id], |row| row.get(0))?;
    let start = format!(r#""snapshotSequence":{sequence}"#);
    opening(
        connection, thread_id, true, compact, false, sequence, &start,
    )
}

fn opening(
    connection: &Connection,
    thread_id: &str,
    bounded: bool,
    compact: bool,
    phone: bool,
    sequence: i64,
    start: &str,
) -> Result<Option<String>, Failure> {
    let thread: Option<String> = connection
        .prepare_cached(
            "SELECT payload_json FROM orchestration_v2_projection_threads
             WHERE thread_id = ?1 AND deleted_at IS NULL",
        )?
        .query_row([thread_id], |row| row.get(0))
        .optional()?;
    let Some(thread) = thread else {
        return Ok(None);
    };
    let window = read_window(
        connection,
        thread_id,
        None,
        bounded.then_some(if phone { PHONE_OPENING } else { OPENING }),
        None,
    )?;
    let scope = bounded.then_some(&window);

    let mut out = String::with_capacity(256 * 1024);
    let _ = write!(out, r#"{{{start},"projection":{{"thread":{thread}"#);
    let first_turn = match scope {
        Some(window) => first_turn(connection, window)?,
        None => None,
    };
    for (name, sql) in RECORDS {
        if phone && !matches!(name, "runs" | "runtimeRequests") {
            continue;
        }
        let _ = write!(out, r#","{name}":"#);
        write_list(&mut out, payloads(connection, sql, thread_id, first_turn)?);
    }
    out.push_str(r#","messages":"#);
    write_list(&mut out, messages(connection, thread_id, scope)?);
    if !phone {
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
    }
    out.push_str(r#","turnItems":"#);
    let is_local = |row: &&Row| row.visibility == "local";
    let omits_local = compact && window.rows.iter().any(|row| is_local(&row));
    let local = window.rows.iter().filter(is_local);
    let local = local.filter(|_| !omits_local);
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
    if omits_local {
        out.push_str(r#","turnItemsOmitLocalVisible":true"#);
    }
    out.push('}');
    Ok(Some(out))
}

/// What the app asks of the older part of a history.
#[derive(Default)]
pub struct Asked {
    pub cursor: String,
    /// An entry or a message that the page should go back to.
    pub through: Option<String>,
    /// Go back to the first entry of all.
    pub to_start: bool,
    /// The app can show a gap, so a page around the entry is enough.
    pub detach: bool,
    /// Only what was said, without the work steps.
    pub conversation: bool,
    pub phone: bool,
}

pub enum History {
    Page(String),
    NoThread,
    WrongCursor,
}

/// An older page.
pub fn history_page(
    connection: &Connection,
    thread_id: &str,
    asked: &Asked,
) -> Result<History, Failure> {
    let there: bool = connection
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM orchestration_v2_projection_threads
             WHERE thread_id = ?1 AND deleted_at IS NULL)",
        )?
        .query_row([thread_id], |row| row.get(0))?;
    let cursor: Option<Cursor> = URL_SAFE_NO_PAD
        .decode(&asked.cursor)
        .ok()
        .and_then(|json| serde_json::from_slice(&json).ok());
    let Some(cursor) = cursor.filter(|cursor| cursor.v == 1) else {
        return Ok(History::WrongCursor);
    };
    if !there {
        return Ok(History::NoThread);
    }
    let sequence = snapshot_sequence(connection)?;
    let first = if asked.to_start {
        first_entry(connection, thread_id, asked.conversation)?
    } else {
        None
    };
    let through = first.as_deref().or(asked.through.as_deref());
    let around = match through {
        Some(entry) if asked.detach => page_around(connection, thread_id, &cursor, entry)?,
        _ => None,
    };
    let detached = around.is_some();
    let mut window = match (around, through) {
        (Some(window), _) => window,
        (None, Some(entry)) if is_older(connection, thread_id, &cursor, entry)? => read_window(
            connection,
            thread_id,
            Some(&cursor),
            Some(JUMP),
            Some(entry),
        )?,
        _ => read_window(
            connection,
            thread_id,
            Some(&cursor),
            Some(if asked.phone { PHONE_OLDER } else { OLDER }),
            None,
        )?,
    };
    // Made before rows are left out, so that the next page goes on where this one ended.
    let next = window.cursor(sequence);
    if asked.conversation {
        window.rows.retain(|row| !row.is_work);
    }
    let ids: Vec<_> = window
        .rows
        .iter()
        .filter_map(|row| row.message_id.as_ref())
        .collect();
    let mut out = format!(r#"{{"snapshotSequence":{sequence},"items":"#);
    window.write_visible(&mut out);
    let _ = write!(
        out,
        r#","nextCursor":{next},"hasMoreHistory":{}{},"messages":"#,
        window.has_more,
        if detached { r#","detached":true"# } else { "" }
    );
    let mut statement = connection.prepare_cached(
        "SELECT payload_json FROM orchestration_v2_projection_messages
         WHERE message_id IN (SELECT value FROM json_each(?1))",
    )?;
    let rows = statement.query_map([serde_json::json!(ids).to_string()], |row| row.get(0))?;
    write_list(&mut out, rows.collect::<Result<Vec<String>, _>>()?);
    out.push('}');
    Ok(History::Page(out))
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

/// Which updates of one record a newer one replaces, as `ThreadLiveEventCoalescer.ts` decides it:
/// only those that come again and again while something runs. All others stay, in their order.
fn update_key(kind: &str, payload: &wire::Fields, run: Option<&str>) -> Option<String> {
    let streaming = payload.raw("streaming") == Some("true");
    let id = payload.text("id")?;
    let run = run.unwrap_or_default();
    match kind {
        "message.updated" => (payload.text("role") == Some("assistant") && streaming)
            .then(|| format!("{run} {kind} {id}")),
        "turn-item.updated" if payload.text("status") == Some("running") => {
            let item = payload.text("type")?;
            let repeats = match item {
                "assistant_message" | "reasoning" => streaming,
                "command_execution" | "file_change" | "file_search" | "web_search"
                | "dynamic_tool" => true,
                _ => false,
            };
            repeats.then(|| format!("{run} {kind} {item} {id}"))
        }
        _ => None,
    }
}

/// Some events of a thread, as the client's stream items.
#[derive(Default)]
pub struct Events {
    /// The sequence of the last one that was read, or the one they were asked after.
    pub last: i64,
    pub items: Vec<String>,
    read: usize,
    payload_bytes: usize,
    has_created: bool,
    /// The place of the last deletion in `items`.
    deleted_at: Option<usize>,
}

/// The thread's events after a sequence.
pub fn events_after(
    connection: &Connection,
    thread_id: &str,
    after: i64,
    limit: usize,
) -> Result<Events, Failure> {
    let mut statement = connection.prepare_cached(
        "SELECT sequence, event_id, event_type, occurred_at, payload_json, metadata_json
         FROM orchestration_events INDEXED BY idx_orchestration_events_agent_stream_sequence
         WHERE stream_id = ?1 AND sequence > ?2
           AND application_event_version = 2 AND aggregate_kind = 'thread'
         ORDER BY sequence LIMIT ?3",
    )?;
    let mut rows = statement.query(params![thread_id, after, limit as i64])?;
    let mut found = Events {
        last: after,
        ..Events::default()
    };
    let mut items: Vec<Option<String>> = Vec::new();
    let mut newest: HashMap<String, usize> = HashMap::new();
    let mut last_keys: HashMap<String, String> = HashMap::new();
    while let Some(row) = rows.next()? {
        let sequence: i64 = row.get(0)?;
        found.last = sequence;
        let kind = row.get_ref(2)?.as_str()?;
        let mut payload: String = row.get(4)?;
        found.read += 1;
        found.payload_bytes += payload.len();
        found.has_created |= kind == "thread.created";
        let metadata = wire::Fields::parse(row.get_ref(5)?.as_str()?)?;
        let key = match kind {
            "message.updated" | "turn-item.updated" => {
                let fields = wire::Fields::parse(&payload)?;
                update_key(kind, &fields, metadata.text("runId"))
            }
            _ => None,
        };
        match key {
            Some(key) => {
                let before = last_keys.insert(kind.to_owned(), key.clone());
                if before.is_some_and(|before| before != key) {
                    newest.clear();
                }
                if let Some(older) = newest.insert(key, items.len()) {
                    items[older] = None;
                }
            }
            None => {
                newest.clear();
                last_keys.clear();
            }
        }
        if kind == "turn-item.updated" {
            let fields = wire::Fields::parse(&payload)?;
            let item_type = fields.text("type").unwrap_or_default().to_owned();
            payload = wire::turn_item(&item_type, payload)?;
        }
        if kind == "context-handoff.updated" {
            payload = wire::context_handoff(&payload)?;
        }
        let known = [
            "runId",
            "nodeId",
            "driver",
            "providerInstanceId",
            "rawEventId",
            "cleanup",
        ];
        let mut event = format!(
            r#"{{"kind":"event","sequence":{sequence},"event":{{"id":{},"threadId":{},"type":"{kind}","occurredAt":"{}""#,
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
        if kind == "thread.deleted" {
            // No later event takes one of these away, because a deletion is never joined.
            found.deleted_at = Some(items.iter().flatten().count());
        }
        items.push(Some(event));
    }
    found.items = items.into_iter().flatten().collect();
    Ok(found)
}

/// Everything that an app missed after a sequence, or nothing when it needs a new snapshot: when
/// the log no longer holds it, when it is too much, or when the thread was made in it.
pub fn missed(
    connection: &Connection,
    thread_id: &str,
    after: i64,
) -> Result<Option<Events>, Failure> {
    // Counted before updates are joined, so that the end of the log is surely reached.
    let mut events = events_after(connection, thread_id, after, REPLAY_LIMIT + 1)?;
    if events.read == 0 {
        return Ok(Some(events));
    }
    if events.read > REPLAY_LIMIT
        || events.payload_bytes > REPLAY_BYTES
        || !holds(connection, after)?
    {
        return Ok(None);
    }
    if events.has_created {
        let there: bool = connection
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM orchestration_v2_projection_threads
                 WHERE thread_id = ?1 AND deleted_at IS NULL)",
            )?
            .query_row([thread_id], |row| row.get(0))?;
        if there {
            return Ok(None);
        }
    }
    if let Some(at) = events.deleted_at {
        // The thread is gone, and nothing from before matters.
        events.items.drain(..at);
    }
    let size: usize = events.items.iter().map(String::len).sum();
    Ok((size <= REPLAY_BYTES).then_some(events))
}

/// Whether the log still has every event after a sequence: the original removes old ones.
pub fn holds(connection: &Connection, after: i64) -> Result<bool, Failure> {
    let removed: Option<i64> = connection
        .prepare_cached(
            "SELECT last_sequence FROM orchestration_v2_projection_metadata
             WHERE projection_name = 'event-log-pruned-through'",
        )?
        .query_row([], |row| row.get(0))
        .optional()?;
    Ok(after >= removed.unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tests::{database, event, thread};
    use serde_json::{Value, json};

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
        let mut window = read_window(&connection, "t", None, Some(OPENING), None).unwrap();
        assert_eq!(window.rows.len(), 20);
        assert_eq!(window.rows[0].ordinal, 110);
        let mut seen: Vec<i64> = window.rows.iter().map(|row| row.ordinal).rev().collect();
        while window.has_more {
            let text = window.cursor(1);
            let json = URL_SAFE_NO_PAD.decode(text.trim_matches('"')).unwrap();
            let cursor: Cursor = serde_json::from_slice(&json).unwrap();
            window = read_window(&connection, "t", Some(&cursor), Some(OLDER), None).unwrap();
            seen.extend(window.rows.iter().map(|row| row.ordinal).rev());
        }
        assert_eq!(seen, (0..130).rev().collect::<Vec<_>>());
        assert_eq!(window.cursor(1), "null");
    }

    #[test]
    fn a_page_goes_back_to_the_entry_that_was_asked_for() {
        let (folder, connection) = database();
        thread(&connection, "t", None);
        for ordinal in 0..3_000_i64 {
            let (kind, json) = match ordinal % 30 {
                0 => (
                    "user_message",
                    json!({ "createdBy": "user", "inputIntent": "turn_start" }),
                ),
                29 => ("assistant_message", json!({})),
                _ => ("command_execution", json!({})),
            };
            let mut json = json;
            let id = format!("i{ordinal}");
            json["id"] = id.as_str().into();
            json["messageId"] = format!("m{ordinal}").into();
            connection
                .execute(
                    "INSERT INTO orchestration_v2_projection_turn_items (turn_item_id, thread_id,
                       ordinal, type, status, updated_at, payload_json)
                     VALUES (?1, 't', ?2, ?3, 'completed', 'a', ?4)",
                    params![id, ordinal, kind, json.to_string()],
                )
                .unwrap();
        }
        let window = read_window(&connection, "t", None, Some(OPENING), None).unwrap();
        let cursor = window.cursor(1).trim_matches('"').to_owned();
        let page = |asked: Asked| -> Value {
            match history_page(&connection, "t", &asked).unwrap() {
                History::Page(page) => serde_json::from_str(&page).unwrap(),
                _ => panic!("no page"),
            }
        };
        let ids = |page: &Value| -> Vec<String> {
            let items = page["items"].as_array().unwrap().iter();
            items
                .map(|item| item["sourceItemId"].as_str().unwrap().to_owned())
                .collect()
        };
        let asked = |through: Option<&str>| Asked {
            cursor: cursor.clone(),
            through: through.map(str::to_owned),
            ..Asked::default()
        };
        let usual = ids(&page(asked(None)));
        assert_eq!((usual.len(), usual[999].as_str()), (1_000, "i2699"));
        // Everything on the way, back to the message that began the turn.
        let far = page(asked(Some("m569")));
        assert_eq!(ids(&far)[0], "i540");
        assert_eq!(ids(&far).len(), 2_160);
        assert_eq!(ids(&page(asked(Some("i571"))))[0], "i570");
        // One that is not there changes nothing.
        assert_eq!(ids(&page(asked(Some("gone")))), usual);
        let around = page(Asked {
            detach: true,
            ..asked(Some("m569"))
        });
        assert_eq!(around["detached"], true);
        let near = ids(&around);
        assert!(near.contains(&"i569".to_owned()) && near.len() <= DETACHED.turn_items);
        let start = page(Asked {
            detach: true,
            to_start: true,
            ..asked(None)
        });
        assert_eq!(
            (ids(&start)[0].as_str(), &start["detached"]),
            ("i0", &json!(true))
        );
        let said = page(Asked {
            conversation: true,
            ..asked(None)
        });
        assert_eq!(said["nextCursor"], page(asked(None))["nextCursor"]);
        assert!(said["items"].as_array().unwrap().len() < 100);

        // The same thread over a plain request, whole and without what stands in it twice.
        let opened = |compact| -> Value {
            let body = bounded(&connection, "t", compact).unwrap().unwrap();
            serde_json::from_str(&body).unwrap()
        };
        let (whole, compact) = (opened(false), opened(true));
        let (_, first) = snapshot(&connection, "t", true, false).unwrap().unwrap();
        let mut first: Value = serde_json::from_str(&first).unwrap();
        first.as_object_mut().unwrap().remove("kind");
        assert_eq!(whole, first);
        assert_eq!(compact["turnItemsOmitLocalVisible"], true);
        assert_eq!(compact["projection"]["turnItems"], json!([]));
        let shown = compact["projection"]["visibleTurnItems"]
            .as_array()
            .unwrap();
        let shown: Vec<_> = shown.iter().map(|row| row["item"].clone()).collect();
        assert_eq!(whole["projection"]["turnItems"], json!(shown));
        connection
            .execute(
                "INSERT INTO orchestration_v2_projection_turn_items
                 (turn_item_id, thread_id, ordinal, type, status, updated_at, payload_json)
                 VALUES ('checkpoint', 't', 99999, 'checkpoint', 'completed', '', ?1)",
                [json!({ "id": "checkpoint", "type": "checkpoint", "files": ["x".repeat(1_048_576)] })
                    .to_string()],
            )
            .unwrap();
        let (_, phone) = snapshot(&connection, "t", true, true).unwrap().unwrap();
        let phone: Value = serde_json::from_str(&phone).unwrap();
        let phone = &phone["projection"];
        assert!(phone.get("checkpoints").is_none());
        assert_eq!(phone["turnItems"], json!([]));
        assert_eq!(
            phone["visibleTurnItems"],
            compact["projection"]["visibleTurnItems"]
        );
        connection
            .execute(
                "DELETE FROM orchestration_v2_projection_turn_items WHERE turn_item_id = 'checkpoint'",
                [],
            )
            .unwrap();
        // It stays the same while another thread goes on.
        thread(&connection, "other", None);
        assert_eq!(opened(false), whole);

        let wrong = Asked {
            cursor: "x".into(),
            ..Asked::default()
        };
        let answer = history_page(&connection, "t", &wrong).unwrap();
        assert!(matches!(answer, History::WrongCursor));
        // The records of a deleted thread stay, but it cannot be opened any more.
        assert!(snapshot(&connection, "t", true, false).unwrap().is_some());
        connection
            .execute(
                "UPDATE orchestration_v2_projection_threads SET deleted_at = 'b'",
                [],
            )
            .unwrap();
        assert!(snapshot(&connection, "t", true, false).unwrap().is_none());
        assert!(bounded(&connection, "t", true).unwrap().is_none());
        let answer = history_page(&connection, "t", &asked(None)).unwrap();
        assert!(matches!(answer, History::NoThread));
        drop(connection);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn joins_only_updates_that_repeat() {
        let (folder, connection) = database();
        let text = |id: &str, streaming: bool| {
            let kind = "message.updated";
            let payload = json!({ "id": id, "role": "assistant", "streaming": streaming });
            event(&connection, "t", kind, &payload)
        };
        let tool = |id: &str, status: &str| {
            let payload = json!({ "id": id, "type": "command_execution", "status": status });
            event(&connection, "t", "turn-item.updated", &payload)
        };
        let run = |status: &str| {
            let payload = json!({ "id": "r", "status": status });
            event(&connection, "t", "run.updated", &payload)
        };
        let left = |after: i64| -> Vec<i64> {
            let events = events_after(&connection, "t", after, 500).unwrap();
            let sequence = |item: &String| {
                let item: Value = serde_json::from_str(item).unwrap();
                item["sequence"].as_i64().unwrap()
            };
            events.items.iter().map(sequence).collect()
        };
        // A message and a tool that both go on are joined each by itself.
        text("a", true);
        tool("x", "running");
        let (a, x) = (text("a", true), tool("x", "running"));
        assert_eq!(left(0), [a, x]);
        // Every state of a run counts, and what came before one is not joined with what follows.
        let more = [
            run("running"),
            run("waiting"),
            run("running"),
            text("a", true),
        ];
        assert_eq!(left(x), more);
        // The end of a tool stays when it starts again.
        let ends = [tool("y", "completed"), tool("y", "running")];
        assert_eq!(left(more[3]), ends);
        // Another message in between keeps the order.
        let mixed = [text("a", true), text("b", true), text("a", true)];
        assert_eq!(left(ends[1]), mixed);
        drop(connection);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_app_catches_up_completely_or_starts_again() {
        let (folder, connection) = database();
        thread(&connection, "t", None);
        let start = snapshot_sequence(&connection).unwrap();
        let write = || {
            let payload = json!({ "id": "a", "role": "assistant", "streaming": true });
            event(&connection, "t", "message.updated", &payload)
        };
        let end = (1..REPLAY_LIMIT).fold(write(), |_, _| write());
        let events = missed(&connection, "t", start).unwrap().unwrap();
        assert_eq!((events.last, events.items.len()), (end, 1));
        // One event too many counts, also when all of them join into one.
        let end = write();
        assert!(missed(&connection, "t", start).unwrap().is_none());
        assert_eq!(missed(&connection, "t", end).unwrap().unwrap().last, end);
        // The thread was made in what was missed.
        assert!(missed(&connection, "t", end - 1).unwrap().is_some());
        let made = thread_again(&connection);
        assert!(missed(&connection, "t", made - 1).unwrap().is_none());
        event(&connection, "t", "run.updated", &json!({ "id": "r" }));
        let gone = event(&connection, "t", "thread.deleted", &json!({}));
        connection
            .execute(
                "UPDATE orchestration_v2_projection_threads SET deleted_at = 'b'",
                [],
            )
            .unwrap();
        let events = missed(&connection, "t", made - 1).unwrap().unwrap();
        assert_eq!((events.last, events.items.len()), (gone, 1));
        drop(connection);
        std::fs::remove_dir_all(folder).unwrap();
    }

    fn thread_again(connection: &Connection) -> i64 {
        event(connection, "t", "thread.created", &json!({ "id": "t" }))
    }
}
