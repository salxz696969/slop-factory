//! The thread list: every project and thread with the state its row shows.

use crate::db::Failure;
use crate::{thread, wire::Fields};
use rusqlite::{Connection, OptionalExtension, Row};
use std::fmt::Write;

const PROJECTS: &str = "
    SELECT project_id, title, has_custom_title, workspace_root, default_model_selection_json,
      default_thread_env_mode, auto_pull, favicon_path, project_icon_json, scripts_json,
      tracked_folders_json, pinned_at, archived_at, created_at, updated_at
    FROM projection_projects WHERE deleted_at IS NULL";

/// Runs that only compact an idle thread, which the row does not show.
fn silent(run: &str) -> String {
    format!(
        "({run}.status <> 'failed' AND EXISTS (
           SELECT 1 FROM orchestration_v2_projection_messages prompt
           WHERE prompt.message_id = json_extract({run}.payload_json, '$.userMessageId')
             AND json_extract(prompt.payload_json, '$.idleCompaction') IS NOT NULL))"
    )
}

fn threads_sql() -> String {
    let newest = |run: &str, statuses: &str| {
        format!(
            "LEFT JOIN orchestration_v2_projection_runs {run} ON {run}.run_id = (
               SELECT r.run_id FROM orchestration_v2_projection_runs r
               WHERE r.thread_id = t.thread_id AND r.status IN ({statuses}) AND NOT {}
               ORDER BY r.ordinal DESC LIMIT 1)",
            silent("r")
        )
    };
    let user_message = |extra: &str| {
        format!(
            "(SELECT m.updated_at FROM orchestration_v2_projection_messages m
              WHERE m.thread_id = t.thread_id AND m.role = 'user'
                AND json_extract(m.payload_json, '$.idleCompaction') IS NULL {extra}
              ORDER BY m.updated_at DESC LIMIT 1)"
        )
    };
    format!(
        "SELECT t.payload_json, t.archived_at IS NOT NULL,
           latest.run_id, latest.status, latest.requested_at,
           json_extract(latest.payload_json, '$.startedAt'), latest.completed_at,
           EXISTS (SELECT 1 FROM orchestration_v2_projection_turn_items stop
             WHERE stop.thread_id = t.thread_id AND stop.run_id = latest.run_id
               AND stop.type = 'run_interrupt_request' AND stop.status <> 'cancelled'),
           active.run_id, activity.status,
           coalesce(json_extract(activity.payload_json, '$.workStartedAt'),
             json_extract(activity.payload_json, '$.startedAt'), activity.requested_at),
           (SELECT json_extract(item.payload_json, '$.failure')
             FROM orchestration_v2_projection_turn_items item
             WHERE latest.status = 'failed' AND item.thread_id = t.thread_id
               AND item.run_id = latest.run_id AND item.type = 'error' AND item.status = 'failed'
             ORDER BY item.updated_at DESC, item.ordinal DESC LIMIT 1),
           (SELECT json_object('id', json_extract(request.payload_json, '$.id'),
               'kind', request.kind, 'createdAt', request.created_at, 'blocking',
               json(iif(json_extract(request.payload_json, '$.responseCapability.type') = 'message', 'false', 'true')))
             FROM orchestration_v2_projection_runtime_requests request
             WHERE request.thread_id = t.thread_id AND request.status = 'pending'
             ORDER BY (request.kind = 'user_input'), request.created_at DESC LIMIT 1),
           {last}, {authored},
           EXISTS (SELECT 1 FROM orchestration_v2_projection_plans plan
             WHERE plan.thread_id = t.thread_id AND plan.kind = 'proposed_plan' AND plan.status = 'active'),
           (SELECT json_group_array(instance) FROM (
             SELECT p.provider_instance_id AS instance
             FROM orchestration_v2_projection_provider_threads p
             WHERE p.thread_id = t.thread_id AND p.owner_node_id IS NULL
             GROUP BY p.provider_instance_id
             ORDER BY min(json_extract(p.payload_json, '$.createdAt')))),
           coalesce((SELECT item_count FROM orchestration_v2_projection_thread_item_counts c
             WHERE c.thread_id = t.thread_id), 0),
           (SELECT json_extract(session.payload_json, '$.lastError')
             -- CROSS JOIN keeps the bindings first: one account can hold every session.
             FROM orchestration_v2_projection_provider_session_bindings b
             CROSS JOIN orchestration_v2_projection_provider_sessions session USING (provider_session_id)
             WHERE b.thread_id = t.thread_id AND session.provider_instance_id = t.provider_instance_id
             ORDER BY session.updated_at DESC LIMIT 1),
           t.thread_id
         FROM orchestration_v2_projection_threads t
         LEFT JOIN orchestration_v2_projection_runs latest ON latest.run_id = (
           SELECT r.run_id FROM orchestration_v2_projection_runs r
           WHERE r.thread_id = t.thread_id
             AND NOT (r.status = 'queued' AND json_extract(r.payload_json, '$.queueHeld') IS 1)
             AND NOT (r.status = 'cancelled' AND json_extract(r.payload_json, '$.startedAt') IS NULL)
             AND NOT {silent}
           ORDER BY r.ordinal DESC LIMIT 1)
         {active} {activity}
         WHERE t.deleted_at IS NULL",
        last = user_message(""),
        authored = user_message(
            "AND json_extract(m.payload_json, '$.createdBy') = 'user'
             AND json_extract(m.payload_json, '$.scheduledTaskId') IS NULL"
        ),
        silent = silent("r"),
        active = newest("active", "'preparing', 'starting', 'running'"),
        activity = newest("activity", "'preparing', 'starting', 'running', 'waiting'"),
    )
}

fn text(value: Option<String>) -> String {
    value.map_or("null".to_owned(), |value| {
        serde_json::Value::from(value).to_string()
    })
}

fn raw(value: Option<String>) -> String {
    value.unwrap_or_else(|| "null".to_owned())
}

/// Fields the row takes from the thread as they are stored, with what an absent one means.
const FROM_THREAD: [(&str, &str); 32] = [
    ("createdBy", "\"user\""),
    ("creationSource", "\"web\""),
    ("id", "null"),
    ("projectId", "null"),
    ("title", "\"\""),
    ("providerInstanceId", "null"),
    ("modelSelection", "null"),
    ("runtimeMode", "null"),
    ("interactionMode", "null"),
    ("branch", "null"),
    ("worktreePath", "null"),
    ("pullRequests", "[]"),
    ("lineage", "null"),
    ("forkedFrom", "null"),
    ("activeProviderThreadId", "null"),
    ("createdAt", "null"),
    ("updatedAt", "null"),
    ("archivedAt", "null"),
    ("settledOverride", "null"),
    ("settledAt", "null"),
    ("unsettledAt", "null"),
    ("snoozedUntil", "null"),
    ("snoozedAt", "null"),
    ("limitRecovery", "null"),
    ("pinnedAt", "null"),
    ("autoSettleDisabledAt", "null"),
    ("pinOrderKey", "null"),
    ("lastVisitedAt", "null"),
    ("opens", "null"),
    ("titleRegeneration", "null"),
    ("lastTitleRegeneration", "null"),
    ("deletedAt", "null"),
];
const ONLY_WHEN_SET: [&str; 4] = ["activeOrderKey", "group", "tags", "handoff"];

struct ShellThread {
    archived: bool,
    json: String,
}

fn thread_shell(row: &Row) -> Result<ShellThread, Failure> {
    let payload = row.get_ref(0)?.as_str()?;
    let thread = Fields::parse(payload)?;
    let mut out = String::with_capacity(payload.len() + 1200);
    out.push('{');
    for (name, absent) in FROM_THREAD {
        let _ = write!(out, r#""{name}":{},"#, thread.raw(name).unwrap_or(absent));
    }
    for name in ONLY_WHEN_SET {
        if let Some(value) = thread.raw(name) {
            let _ = write!(out, r#""{name}":{value},"#);
        }
    }
    let failure: Option<String> = row.get(11)?;
    let session_error: Option<String> = row.get(18)?;
    let failure: serde_json::Value = failure
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default();
    let message = failure["message"].as_str().map(str::to_owned);
    // A newer session error replaces the run's own failure, so its class no longer applies.
    let current = session_error.is_none() || session_error == message;
    let of_failure = |name: &str| {
        if current {
            failure[name].to_string()
        } else {
            "null".to_owned()
        }
    };
    let reset_at = if of_failure("class") == "\"usage_limit\"" {
        of_failure("resetAt")
    } else {
        "null".to_owned()
    };
    let count: i64 = row.get(17)?;
    let _ = write!(
        out,
        r#""latestRunId":{},"status":"{}","latestRunRequestedAt":{},"latestRunStartedAt":{},"latestRunCompletedAt":{},"latestRunStopRequested":{},"latestRunBackgroundWake":false,"latestRunQuiet":false,"activeRunId":{},"activityRunStatus":{},"activityRunStartedAt":{},"blockedOnThreadWait":false,"lastError":{},"lastErrorClass":{},"lastErrorCode":{},"usageLimitResetAt":{reset_at},"pendingRuntimeRequest":{},"pendingGuestMessageCount":0,"latestVisibleMessage":null,"latestUserMessageAt":{},"latestUserAuthoredMessageAt":{},"hasActionableProposedPlan":{},"pendingBackgroundTasks":[],"providerInstanceHistory":{},"goal":null,"itemCount":{count},"visibleItemCount":{count}}}"#,
        text(row.get(2)?),
        row.get::<_, Option<String>>(3)?
            .as_deref()
            .unwrap_or("idle"),
        text(row.get(4)?),
        text(row.get(5)?),
        text(row.get(6)?),
        row.get::<_, bool>(7)?,
        text(row.get(8)?),
        text(row.get(9)?),
        text(row.get(10)?),
        text(session_error.or(message)),
        of_failure("class"),
        of_failure("code"),
        raw(row.get(12)?),
        text(row.get(13)?),
        text(row.get(14)?),
        row.get::<_, bool>(15)?,
        raw(row.get(16)?),
    );
    Ok(ShellThread {
        archived: row.get(1)?,
        json: out,
    })
}

fn project(row: &Row) -> Result<String, Failure> {
    Ok(format!(
        r#"{{"id":{},"title":{},"hasCustomTitle":{},"workspaceRoot":{},"repositoryIdentity":null,"defaultModelSelection":{},"defaultThreadEnvMode":{},"autoPull":{},"faviconPath":{},"projectIcon":{},"scripts":{},"trackedFolders":{},"pinnedAt":{},"archivedAt":{},"createdAt":{},"updatedAt":{}}}"#,
        text(row.get(0)?),
        text(row.get(1)?),
        row.get::<_, bool>(2)?,
        text(row.get(3)?),
        raw(row.get(4)?),
        text(row.get(5)?),
        row.get::<_, bool>(6)?,
        text(row.get(7)?),
        raw(row.get(8)?),
        row.get::<_, String>(9)?,
        row.get::<_, String>(10)?,
        text(row.get(11)?),
        text(row.get(12)?),
        text(row.get(13)?),
        text(row.get(14)?),
    ))
}

fn projects(connection: &Connection) -> Result<Vec<String>, Failure> {
    let mut statement =
        connection.prepare_cached(&format!("{PROJECTS} ORDER BY created_at, project_id"))?;
    let mut rows = statement.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(project(row)?);
    }
    Ok(out)
}

/// The sequence it is from, and the stream item.
pub fn snapshot(connection: &Connection, event_log_id: &str) -> Result<(i64, String), Failure> {
    let sequence = thread::snapshot_sequence(connection)?;
    let (mut active, mut archived) = (Vec::new(), Vec::new());
    let sql = threads_sql() + " ORDER BY t.updated_at, t.thread_id";
    let mut statement = connection.prepare_cached(&sql)?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let shell = thread_shell(row)?;
        if shell.archived {
            &mut archived
        } else {
            &mut active
        }
        .push(shell.json);
    }
    let item = format!(
        r#"{{"kind":"snapshot","snapshot":{{"schemaVersion":2,"snapshotSequence":{sequence},"threads":[{}],"archivedThreads":[{}],"eventLogId":"{event_log_id}","projects":[{}]}}}}"#,
        active.join(","),
        archived.join(","),
        projects(connection)?.join(",")
    );
    Ok((sequence, item))
}

/// The archived threads by themselves, with all projects.
pub fn archive(connection: &Connection) -> Result<String, Failure> {
    let sequence = thread::snapshot_sequence(connection)?;
    let sql = threads_sql() + " AND t.archived_at IS NOT NULL ORDER BY t.updated_at, t.thread_id";
    let mut statement = connection.prepare_cached(&sql)?;
    let mut rows = statement.query([])?;
    let mut threads = Vec::new();
    while let Some(row) = rows.next()? {
        threads.push(thread_shell(row)?.json);
    }
    Ok(format!(
        r#"{{"schemaVersion":2,"snapshotSequence":{sequence},"projects":[{}],"threads":[{}]}}"#,
        projects(connection)?.join(","),
        threads.join(",")
    ))
}

/// What changed in the list after a sequence, with the newest sequence.
pub fn changes_after(connection: &Connection, after: i64) -> Result<(i64, Vec<String>), Failure> {
    let last = thread::snapshot_sequence(connection)?;
    let mut statement = connection.prepare_cached(
        "SELECT aggregate_kind, stream_id, max(sequence) FROM orchestration_events
         WHERE sequence > ?1 AND sequence <= ?2
           AND (aggregate_kind = 'project'
             OR (application_event_version = 2 AND aggregate_kind = 'thread'))
         GROUP BY aggregate_kind, stream_id ORDER BY 3",
    )?;
    let changed: Vec<(String, String, i64)> = statement
        .query_map([after, last], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<Result<_, _>>()?;
    let mut items = Vec::new();
    for (kind, id, sequence) in changed {
        let quoted = serde_json::Value::from(id.as_str());
        if kind == "project" {
            let found = connection
                .prepare_cached(&format!("{PROJECTS} AND project_id = ?1"))?
                .query_row([&id], |row| Ok(project(row)))
                .optional()?
                .transpose()?;
            items.push(match found {
                Some(json) => format!(
                    r#"{{"kind":"project.updated","sequence":{sequence},"project":{json}}}"#
                ),
                None => format!(
                    r#"{{"kind":"project.removed","sequence":{sequence},"projectId":{quoted}}}"#
                ),
            });
            continue;
        }
        let sql = threads_sql() + " AND t.thread_id = ?1";
        let found = connection
            .prepare_cached(&sql)?
            .query_row([&id], |row| Ok(thread_shell(row)))
            .optional()?
            .transpose()?;
        items.push(match found {
            Some(shell) => format!(
                r#"{{"kind":"thread.updated","sequence":{sequence},"location":"{}","thread":{}}}"#,
                if shell.archived { "archive" } else { "active" },
                shell.json
            ),
            None => format!(
                r#"{{"kind":"thread.removed","sequence":{sequence},"location":"active","threadId":{quoted}}}"#
            ),
        });
    }
    Ok((last, items))
}
