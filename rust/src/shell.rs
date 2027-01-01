//! The thread list: every project and thread with the state its row shows.

use crate::db::Failure;
use crate::{thread, wire::Fields};
use rusqlite::{Connection, OptionalExtension, Row};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// With more events than this after its place in the log, an app only catches up when few rows
/// changed. Else the whole list is less work.
const MAX_MISSED_EVENTS: i64 = 1_000;
const MAX_MISSED_ROWS: i64 = 50;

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
        "SELECT t.payload_json, t.thread_id,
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
           (SELECT json_object(
              'model', coalesce(json_extract(pt.payload_json, '$.model'), json_extract(latest.payload_json, '$.modelSelection.model')),
              'instance', json_extract(latest.payload_json, '$.modelSelection.instanceId'),
              'driver', json_extract(pt.payload_json, '$.nativeTurnRef.driver'),
              'usage', json_extract(pt.payload_json, '$.tokenUsage'))
            FROM orchestration_v2_projection_provider_turns pt
            WHERE pt.run_attempt_id = json_extract(latest.payload_json, '$.activeAttemptId')
              AND pt.thread_id = t.thread_id
            ORDER BY pt.ordinal DESC LIMIT 1),
           (SELECT json_group_array(json(work.value))
            -- Written like its index, or every conversation would be read.
            FROM orchestration_v2_projection_provider_threads p,
              json_each(p.payload_json, '$.pendingBackgroundTasks') work
            WHERE p.thread_id = t.thread_id
              AND CASE WHEN json_valid(p.payload_json)
                THEN json_array_length(p.payload_json, '$.pendingBackgroundTasks') > 0 ELSE 0 END
              AND NOT EXISTS (SELECT 1 FROM orchestration_v2_projection_provider_sessions s
                WHERE s.provider_session_id = p.provider_session_id AND s.status = 'stopped'))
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
const ONLY_WHEN_SET: [&str; 5] = ["activeOrderKey", "group", "tags", "handoff", "ending"];

struct ShellThread {
    id: String,
    /// Another thread's helper, a side chat or a step: no row of its own, but it can show its
    /// state at the thread above it.
    parent: Option<String>,
    root: String,
    is_subagent: bool,
    /// It works, or waits for a person.
    live: bool,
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
    if let Some(cache) = row.get::<_, Option<String>>(19)? {
        let _ = write!(out, r#""lastProviderUsage":{cache},"#);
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
    let lineage: serde_json::Value = thread
        .raw("lineage")
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default();
    let is_subagent = lineage["relationshipToParent"] == "subagent";
    let hidden = is_subagent || lineage["sideChat"] == true || lineage["workflowStep"] == true;
    let latest = row.get::<_, Option<String>>(3)?;
    let runs = matches!(
        latest.as_deref(),
        Some("queued" | "preparing" | "starting" | "running" | "waiting")
    );
    let live = runs
        || row.get::<_, Option<String>>(9)?.is_some()
        || row.get::<_, Option<String>>(12)?.is_some();
    let _ = write!(
        out,
        r#""latestRunId":{},"status":"{}","latestRunRequestedAt":{},"latestRunStartedAt":{},"latestRunCompletedAt":{},"latestRunStopRequested":{},"latestRunBackgroundWake":false,"latestRunQuiet":false,"activeRunId":{},"activityRunStatus":{},"activityRunStartedAt":{},"blockedOnThreadWait":false,"lastError":{},"lastErrorClass":{},"lastErrorCode":{},"usageLimitResetAt":{reset_at},"pendingRuntimeRequest":{},"pendingGuestMessageCount":0,"latestVisibleMessage":null,"latestUserMessageAt":{},"latestUserAuthoredMessageAt":{},"hasActionableProposedPlan":{},"pendingBackgroundTasks":{},"providerInstanceHistory":{},"goal":null,"itemCount":{count},"visibleItemCount":{count}}}"#,
        text(row.get(2)?),
        latest.as_deref().unwrap_or("idle"),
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
        raw(row.get(20)?),
        raw(row.get(16)?),
    );
    Ok(ShellThread {
        id: row.get(1)?,
        parent: lineage["parentThreadId"]
            .as_str()
            .filter(|_| hidden)
            .map(str::to_owned),
        root: lineage["rootThreadId"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        is_subagent,
        live,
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

pub fn projects(connection: &Connection) -> Result<Vec<String>, Failure> {
    let mut statement =
        connection.prepare_cached(&format!("{PROJECTS} ORDER BY created_at, project_id"))?;
    let mut rows = statement.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(project(row)?);
    }
    Ok(out)
}

/// The rows of the threads that a condition on `t` picks, for the modules in `extra`.
pub fn threads(
    connection: &Connection,
    condition: &str,
    parameters: &[&dyn rusqlite::ToSql],
) -> Result<Vec<String>, Failure> {
    let sql = format!("{} {condition}", threads_sql());
    let mut statement = connection.prepare_cached(&sql)?;
    let mut rows = statement.query(parameters)?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(thread_shell(row)?.json);
    }
    Ok(out)
}

/// Leaves out the helpers that rest. Those above one that works stay, so that the app finds the
/// way from it to the row in the list.
fn without_idle_subagents(threads: &mut Vec<ShellThread>) {
    let parents: HashMap<&str, &str> = threads
        .iter()
        .filter(|thread| thread.is_subagent)
        .map(|thread| (thread.id.as_str(), thread.parent.as_deref().unwrap_or("")))
        .collect();
    let mut kept = HashSet::new();
    for thread in threads
        .iter()
        .filter(|thread| thread.is_subagent && thread.live)
    {
        let mut id = thread.id.as_str();
        while let Some(parent) = parents.get(id)
            && kept.insert(id.to_owned())
        {
            id = parent;
        }
    }
    threads.retain(|thread| !thread.is_subagent || kept.contains(&thread.id));
}

/// The rows that an app has, when it asked for the list without helpers that rest. One that starts
/// to work again needs the rows above it, or the app cannot find the way to the row in the list.
#[derive(Default)]
struct Held {
    /// Each row with the one above it, until a row that is in the list by itself.
    above: HashMap<String, Option<String>>,
    /// Whether these are all the rows, as after a snapshot.
    complete: bool,
    /// Archived or deleted ones, which another snapshot would not have either.
    absent: HashSet<String>,
}

impl Held {
    fn all(threads: &[ShellThread]) -> Self {
        let above = threads
            .iter()
            .map(|thread| (thread.id.clone(), thread.parent.clone()));
        let mut held = Held {
            above: above.collect(),
            complete: true,
            absent: HashSet::new(),
        };
        let missing = threads.iter().filter_map(|thread| held.missing(thread));
        held.absent = missing.collect();
        held
    }

    /// The first row above a working thread that the app does not have.
    fn missing(&self, thread: &ShellThread) -> Option<String> {
        let mut seen = HashSet::new();
        let mut above = thread.parent.as_ref().filter(|_| thread.live);
        while let Some(id) = above
            && seen.insert(id)
        {
            let Some(next) = self.above.get(id) else {
                // After changes alone only the rows that changed are known here.
                let known = !self.complete && *id == thread.root;
                return (!known && !self.absent.contains(id)).then(|| id.clone());
            };
            above = next.as_ref();
        }
        None
    }
}

/// What an app wants to do without, because it asks for it when somebody looks.
#[derive(Clone, Copy, Default)]
pub struct Without {
    /// Helpers that rest.
    pub idle: bool,
    /// Threads that went to the Archive before the newest there.
    pub older: bool,
}

/// This many of the Archive come with the list.
const NEWEST_SETTLED: usize = 25;

#[derive(Default)]
struct Older {
    /// The ids to leave out, as a list in JSON.
    left_out: String,
    before: String,
    /// All of them in each project, also those that stay for another reason.
    counts: Vec<(String, i64)>,
}

/// The older threads of the Archive, as `omitOlderSettledShells` picks them. Those stay that are
/// pinned, asleep or at work, and those above a side chat or a helper that is in the list.
fn older(connection: &Connection, now: &str) -> Result<Older, Failure> {
    let mut busy = connection.prepare_cached(
        "SELECT thread_id FROM orchestration_v2_projection_runs
         WHERE status IN ('queued', 'preparing', 'starting', 'running', 'waiting')
         UNION SELECT thread_id FROM orchestration_v2_projection_runtime_requests WHERE status = 'pending'",
    )?;
    let busy: HashSet<String> = busy
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let mut all = connection.prepare_cached(
        "SELECT t.thread_id, t.project_id, json_extract(t.payload_json, '$.lineage', '$.settledOverride',
           '$.settledAt', '$.pinnedAt', '$.snoozedUntil', '$.delegatedFrom')
         FROM orchestration_v2_projection_threads t WHERE t.deleted_at IS NULL AND t.archived_at IS NULL",
    )?;
    let mut rows = all.query([])?;
    let mut settled: Vec<((String, String), String, bool, bool)> = Vec::new();
    let mut helpers: HashMap<String, (Option<String>, String)> = HashMap::new();
    let mut above: HashSet<String> = HashSet::new();
    while let Some(row) = rows.next()? {
        let (id, project): (String, String) = (row.get(0)?, row.get(1)?);
        let fields: serde_json::Value = serde_json::from_str(row.get_ref(2)?.as_str()?)?;
        let lineage = &fields[0];
        let of = |name: &str| lineage[name].as_str().map(str::to_owned);
        if lineage["relationshipToParent"] == "subagent" {
            let root = of("rootThreadId").unwrap_or_default();
            helpers.insert(id, (of("parentThreadId"), root));
        } else if lineage["sideChat"] == true || lineage["workflowStep"] == true {
            above.extend(of("parentThreadId"));
            above.extend(of("rootThreadId"));
        } else if fields[1] == "settled"
            && let Some(at) = fields[2].as_str()
        {
            let stays = !fields[3].is_null()
                || fields[4].as_str().is_some_and(|until| until > now)
                || busy.contains(&id);
            // One that came from another computer never counts: only the app knows its place.
            let foreign = !fields[5].is_null();
            settled.push(((id, project), at.to_owned(), stays, foreign));
        }
    }
    let parents: HashSet<&String> = helpers
        .values()
        .filter_map(|(parent, _)| parent.as_ref())
        .collect();
    for (id, (parent, root)) in &helpers {
        if busy.contains(id) || parents.contains(id) {
            above.extend(parent.clone());
            above.insert(root.clone());
        }
    }
    settled.sort_by(|a, b| b.1.cmp(&a.1));
    let cut = settled.get(NEWEST_SETTLED - 1).or(settled.last());
    let before = cut.map_or_else(|| now.to_owned(), |cut| cut.1.clone());
    let mut found = Older {
        before,
        ..Older::default()
    };
    let mut left_out = Vec::new();
    for ((id, project), at, stays, foreign) in settled {
        if at >= found.before || foreign {
            continue;
        }
        match found.counts.iter_mut().find(|(known, _)| *known == project) {
            Some((_, count)) => *count += 1,
            None => found.counts.push((project, 1)),
        }
        if !stays && !above.contains(&id) {
            left_out.push(id);
        }
    }
    found.left_out = serde_json::Value::from(left_out).to_string();
    Ok(found)
}

/// The thread list as one app follows it.
pub struct Follower {
    /// The app knows everything up to here.
    pub last: i64,
    event_log_id: String,
    held: Option<Held>,
    without_older: bool,
}

impl Follower {
    /// What an app gets first, and whether that is only what it missed since `after`.
    pub fn open(
        connection: &Connection,
        event_log_id: &str,
        after: Option<i64>,
        without: Without,
    ) -> Result<(Self, Vec<String>, bool), Failure> {
        let mut follower = Follower {
            last: 0,
            event_log_id: event_log_id.to_owned(),
            held: without.idle.then(Held::default),
            without_older: without.older,
        };
        if let Some(after) = after
            && can_catch_up(connection, after)?
        {
            follower.last = after;
            let items = follower.changes(connection)?;
            return Ok((follower, items, true));
        }
        let first = follower.snapshot(connection)?;
        Ok((follower, vec![first], false))
    }

    /// The whole list. Archived threads are in a list of their own.
    fn snapshot(&mut self, connection: &Connection) -> Result<String, Failure> {
        self.last = thread::snapshot_sequence(connection)?;
        let older = if self.without_older {
            Some(older(connection, &crate::time::now())?)
        } else {
            None
        };
        let sql = threads_sql()
            + " AND t.archived_at IS NULL AND t.thread_id NOT IN (SELECT value FROM json_each(?1))
               ORDER BY t.updated_at, t.thread_id";
        let mut statement = connection.prepare_cached(&sql)?;
        let left_out = older.as_ref().map_or("[]", |older| older.left_out.as_str());
        let mut rows = statement.query([left_out])?;
        let mut threads = Vec::new();
        while let Some(row) = rows.next()? {
            threads.push(thread_shell(row)?);
        }
        if let Some(held) = &mut self.held {
            without_idle_subagents(&mut threads);
            *held = Held::all(&threads);
        }
        let threads: Vec<_> = threads.into_iter().map(|thread| thread.json).collect();
        let counted = older.map_or_else(String::new, |older| {
            let counts = older.counts.iter().map(
                |(project, count)| serde_json::json!({ "projectId": project, "count": count }),
            );
            let counts: Vec<_> = counts.collect();
            let older = serde_json::json!({
                "before": older.before, "asOfSequence": self.last, "counts": counts,
            });
            format!(r#","olderSettled":{older}"#)
        });
        Ok(format!(
            r#"{{"kind":"snapshot","snapshot":{{"schemaVersion":2,"snapshotSequence":{},"threads":[{}],"archivedThreads":[],"eventLogId":"{}","projects":[{}]{counted}}}}}"#,
            self.last,
            threads.join(","),
            self.event_log_id,
            projects(connection)?.join(",")
        ))
    }

    /// What changed since the last time.
    pub fn changes(&mut self, connection: &Connection) -> Result<Vec<String>, Failure> {
        let after = self.last;
        self.last = thread::snapshot_sequence(connection)?;
        let mut statement = connection.prepare_cached(
            "SELECT aggregate_kind, stream_id, max(sequence) FROM orchestration_events
             WHERE sequence > ?1 AND sequence <= ?2
               AND (aggregate_kind = 'project'
                 OR (application_event_version = 2 AND aggregate_kind = 'thread'))
             GROUP BY aggregate_kind, stream_id ORDER BY 3",
        )?;
        let changed: Vec<(String, String, i64)> = statement
            .query_map([after, self.last], |row| {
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
            let sql = threads_sql() + " AND t.archived_at IS NULL AND t.thread_id = ?1";
            let found = connection
                .prepare_cached(&sql)?
                .query_row([&id], |row| Ok(thread_shell(row)))
                .optional()?
                .transpose()?;
            let Some(thread) = found else {
                if let Some(held) = &mut self.held {
                    held.above.remove(&id);
                }
                items.push(format!(
                    r#"{{"kind":"thread.removed","sequence":{sequence},"location":"active","threadId":{quoted}}}"#
                ));
                continue;
            };
            if let Some(held) = &mut self.held {
                if held.missing(&thread).is_some() {
                    // It has every row there is now, so the changes are not needed as well.
                    return Ok(vec![self.snapshot(connection)?]);
                }
                held.above.insert(id, thread.parent);
            }
            items.push(format!(
                r#"{{"kind":"thread.updated","sequence":{sequence},"location":"active","thread":{}}}"#,
                thread.json
            ));
        }
        Ok(items)
    }
}

/// Whether the changes after a place in the log are all there, and less work than the whole list.
fn can_catch_up(connection: &Connection, after: i64) -> Result<bool, Failure> {
    let last = thread::snapshot_sequence(connection)?;
    if after >= last {
        return Ok(after == last);
    }
    if !thread::holds(connection, after)? {
        return Ok(false);
    }
    if last - after <= MAX_MISSED_EVENTS {
        return Ok(true);
    }
    let changed: i64 = connection
        .prepare_cached(
            "SELECT count(DISTINCT aggregate_kind || stream_id) FROM orchestration_events
             WHERE sequence > ?1 AND (aggregate_kind = 'project'
               OR (application_event_version = 2 AND aggregate_kind = 'thread'))",
        )?
        .query_row([after], |row| row.get(0))?;
    Ok(changed <= MAX_MISSED_ROWS)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// An empty database as the server makes it.
    pub fn database() -> (std::path::PathBuf, Connection) {
        let folder = std::env::temp_dir().join(crate::time::uuid());
        std::fs::create_dir(&folder).unwrap();
        crate::home::prepare(&folder).unwrap();
        let connection = Connection::open(folder.join("statev2.sqlite")).unwrap();
        (folder, connection)
    }

    /// Stores an event as it is in the log, and gives back its sequence.
    pub fn event(connection: &Connection, thread: &str, kind: &str, payload: &Value) -> i64 {
        connection
            .execute(
                "INSERT INTO orchestration_events (event_id, aggregate_kind, stream_id,
                   stream_version, event_type, occurred_at, actor_kind, payload_json,
                   metadata_json, application_event_version)
                 VALUES (?1, 'thread', ?2, (SELECT count(*) FROM orchestration_events), ?3, 'a',
                   'server', ?4, '{\"runId\":\"r\"}', 2)",
                [&crate::time::uuid(), thread, kind, &payload.to_string()],
            )
            .unwrap();
        connection.last_insert_rowid()
    }

    pub fn thread(connection: &Connection, id: &str, parent: Option<&str>) {
        let kind = parent.map(|_| "subagent");
        let payload = json!({
            "id": id, "title": id, "updatedAt": "a", "lineage": {
                "parentThreadId": parent, "relationshipToParent": kind, "rootThreadId": "top",
            },
        });
        connection
            .execute(
                "INSERT INTO orchestration_v2_projection_threads (thread_id, project_id, title,
                   default_provider, runtime_mode, interaction_mode, created_at, updated_at,
                   payload_json)
                 VALUES (?1, 'p', ?1, '', '', '', 'a', 'a', ?2)",
                [id, &payload.to_string()],
            )
            .unwrap();
        event(connection, id, "thread.created", &payload);
    }

    fn run(connection: &Connection, thread: &str, status: &str) {
        connection
            .execute(
                "INSERT OR REPLACE INTO orchestration_v2_projection_runs (run_id, thread_id,
                   ordinal, provider, status, requested_at, payload_json)
                 VALUES (?1, ?1, 1, '', ?2, 'a', '{}')",
                [thread, status],
            )
            .unwrap();
        event(connection, thread, "run.updated", &json!({}));
    }

    /// The kind of each item and the threads in it.
    fn seen(items: &[String]) -> Vec<(String, Vec<String>)> {
        let id = |thread: &Value| thread["id"].as_str().unwrap().to_owned();
        let read = |item: &String| {
            let item: Value = serde_json::from_str(item).unwrap();
            let threads = match &item["snapshot"]["threads"] {
                Value::Array(threads) => threads.iter().map(id).collect(),
                _ if item["thread"].is_object() => vec![id(&item["thread"])],
                _ => vec![item["threadId"].as_str().unwrap().to_owned()],
            };
            (item["kind"].as_str().unwrap().to_owned(), threads)
        };
        items.iter().map(read).collect()
    }

    fn item(kind: &str, threads: &[&str]) -> (String, Vec<String>) {
        let threads = threads.iter().map(|&thread| thread.to_owned());
        (kind.to_owned(), threads.collect())
    }

    #[test]
    fn an_app_that_comes_back_gets_only_what_it_missed() {
        let (folder, connection) = database();
        thread(&connection, "top", None);
        thread(&connection, "other", None);
        let open = |after| Follower::open(&connection, "log", after, Without::default()).unwrap();
        let (mut follower, first, resumed) = open(None);
        assert!(!resumed);
        assert_eq!(seen(&first), [item("snapshot", &["other", "top"])]);
        let place = follower.last;
        let (_, nothing, resumed) = open(Some(place));
        assert!(nothing.is_empty() && resumed);
        connection
            .execute(
                "UPDATE orchestration_v2_projection_threads SET archived_at = 'b' WHERE thread_id = 'other'",
                [],
            )
            .unwrap();
        event(&connection, "other", "thread.archived", &json!({}));
        event(&connection, "top", "thread.metadata-updated", &json!({}));
        let changes = [
            item("thread.removed", &["other"]),
            item("thread.updated", &["top"]),
        ];
        assert_eq!(seen(&follower.changes(&connection).unwrap()), changes);
        let (_, missed, resumed) = open(Some(place));
        assert!(resumed);
        assert_eq!(seen(&missed), changes);
        // An archived thread is in a list of its own.
        assert_eq!(seen(&open(None).1), [item("snapshot", &["top"])]);

        // Events that were removed from the log cannot be caught up with.
        connection
            .execute(
                "INSERT INTO orchestration_v2_projection_metadata (projection_name, last_sequence, updated_at, schema_version)
                 VALUES ('event-log-pruned-through', ?1, 'a', 2)",
                [place + 1],
            )
            .unwrap();
        assert!(!open(Some(place)).2);
        drop(connection);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn older_threads_of_the_archive_are_counted_and_left_out() {
        let (folder, connection) = database();
        thread(&connection, "open", None);
        for number in 10..40 {
            let id = format!("t{number}");
            thread(&connection, &id, None);
            let change = format!(
                "UPDATE orchestration_v2_projection_threads SET payload_json = json_set(payload_json,
                   '$.settledOverride', 'settled', '$.settledAt', '2026-01-{number}') WHERE thread_id = ?1"
            );
            connection.execute(&change, [&id]).unwrap();
        }
        // Pinned, at work, and above a helper that works.
        connection
            .execute(
                "UPDATE orchestration_v2_projection_threads
                 SET payload_json = json_set(payload_json, '$.pinnedAt', 'a') WHERE thread_id = 't10'",
                [],
            )
            .unwrap();
        run(&connection, "t11", "running");
        thread(&connection, "helper", Some("t12"));
        run(&connection, "helper", "running");
        let without = Without {
            idle: true,
            older: true,
        };
        let (_, first, _) = Follower::open(&connection, "log", None, without).unwrap();
        let ids = &seen(&first)[0].1;
        // 25 of 30, the three above, the open one and the helper.
        assert_eq!(ids.len(), 30);
        for id in ["t10", "t11", "t12", "t15", "open", "helper"] {
            assert!(ids.iter().any(|one| one == id), "{id}");
        }
        assert!(!ids.iter().any(|one| one == "t13" || one == "t14"));
        let snapshot: Value = serde_json::from_str(&first[0]).unwrap();
        let older = &snapshot["snapshot"]["olderSettled"];
        assert_eq!(older["before"], "2026-01-15");
        assert_eq!(older["counts"], json!([{ "projectId": "p", "count": 5 }]));
        drop(connection);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_resting_helper_comes_with_those_above_it_when_it_works() {
        let (folder, connection) = database();
        thread(&connection, "top", None);
        thread(&connection, "helper", Some("top"));
        thread(&connection, "deep", Some("helper"));
        let without = Without {
            idle: true,
            older: false,
        };
        let (mut follower, first, _) = Follower::open(&connection, "log", None, without).unwrap();
        assert_eq!(seen(&first), [item("snapshot", &["top"])]);
        run(&connection, "deep", "running");
        // The app does not have the one between them.
        let whole = [item("snapshot", &["deep", "helper", "top"])];
        assert_eq!(seen(&follower.changes(&connection).unwrap()), whole);
        run(&connection, "deep", "completed");
        run(&connection, "deep", "running");
        let one = [item("thread.updated", &["deep"])];
        assert_eq!(seen(&follower.changes(&connection).unwrap()), one);
        drop(connection);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_thread_shows_what_its_agent_left_running_until_that_agent_ends() {
        let (folder, connection) = database();
        thread(&connection, "one", None);
        let tasks = json!([{ "taskId": "t", "kind": "command", "description": "Dev server" }]);
        let conversation = json!({ "id": "p", "pendingBackgroundTasks": tasks });
        connection
            .execute(
                "INSERT INTO orchestration_v2_projection_provider_threads
                   (provider_thread_id, thread_id, provider, driver, provider_instance_id,
                    provider_session_id, status, updated_at, payload_json)
                 VALUES ('p', 'one', 'c', 'claudeAgent', 'c', 's', 'idle', 'a', ?1)",
                [conversation.to_string()],
            )
            .unwrap();
        let shown = || {
            let rows = threads(&connection, "", &[]).unwrap();
            let row: Value = serde_json::from_str(&rows[0]).unwrap();
            row["pendingBackgroundTasks"].clone()
        };
        assert_eq!(shown(), tasks);
        connection
            .execute(
                "INSERT INTO orchestration_v2_projection_provider_sessions
                   (provider_session_id, provider, driver, provider_instance_id, status, updated_at, payload_json)
                 VALUES ('s', 'c', 'claudeAgent', 'c', 'stopped', 'a', '{}')",
                [],
            )
            .unwrap();
        assert_eq!(shown(), json!([]));
        drop(connection);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
