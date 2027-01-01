//! Moves threads to the Archive when nothing happened in them for a while, a week unless the
//! settings say otherwise. The rules are those of `ThreadSettlementService.ts`, without its part
//! about pull requests, which this server does not follow yet.

use super::accounts;
use super::commands::{carry_out, run_command};
use crate::App;
use crate::db::Failure;
use crate::time;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::time::Duration;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const PAUSE: Duration = Duration::from_secs(60);

/// Looks once a minute, as the original does, until the server stops.
pub async fn settle_quiet_threads(app: App) {
    loop {
        if let Err(error) = sweep(&app).await {
            eprintln!("quiet threads could not be archived: {error}");
        }
        tokio::time::sleep(PAUSE).await;
    }
}

/// After how many days, or `None` for never. A project can have its own choice.
fn days(settings: &Value, project: &str) -> Option<i64> {
    let own = settings["projectSettingsOverrides"][project].get("sidebarAutoSettleAfterDays");
    match own.or(settings.get("sidebarAutoSettleAfterDays")) {
        None => Some(7),
        Some(days) => days.as_i64(),
    }
}

struct Quiet {
    thread: String,
    project: String,
    updated_at: Value,
    since: i64,
}

async fn sweep(app: &App) -> Result<(), Failure> {
    let settings = app.settings.get();
    let mut quiet = app.db.read(|tx| quiet(tx, time::now_ms())).await?;
    let now = time::now_ms();
    quiet.retain(|found| {
        days(&settings, &found.project).is_some_and(|days| found.since < now - days * DAY_MS)
    });
    for found in quiet {
        let terminals = app.shared::<crate::terminal::Terminals>();
        let id = found.thread.clone();
        // A program that still runs in its terminal keeps the thread open.
        if tokio::task::spawn_blocking(move || terminals.is_busy(&id)).await? {
            continue;
        }
        let command = json!({
            "type": "thread.auto-settle", "threadId": found.thread,
            "commandId": format!("server:auto-settle:{}:{}", found.thread, time::uuid()),
            "settledAt": time::iso(found.since),
        });
        let (accounts, before) = (accounts::all(&settings), found.updated_at);
        let stored = app
            .db
            .write(move |tx| {
                let id = command["threadId"].as_str().unwrap_or_default();
                let thread = super::events::get(tx, super::events::Table::Threads, id)?;
                // Something happened since it was looked at.
                if thread.is_none_or(|thread| thread["updatedAt"] != before) {
                    return Ok(None);
                }
                Ok(run_command(tx, &command, &accounts)?.ok())
            })
            .await?;
        if let Some((_, then)) = stored {
            let _ = carry_out(app, &found.thread, then).await;
        }
    }
    Ok(())
}

// An old provider thread can retain its last task list after its session stops.
// Keep blocking if the session record is missing and we cannot tell whether it stopped.
pub(super) const BACKGROUND_WORK: &str =
    "SELECT 1 FROM orchestration_v2_projection_provider_threads p
     WHERE json_array_length(json_extract(p.payload_json, '$.pendingBackgroundTasks')) > 0
       AND NOT EXISTS (SELECT 1 FROM orchestration_v2_projection_provider_sessions s
         WHERE s.provider_session_id = p.provider_session_id AND s.status = 'stopped')";

/// Threads that wait for nothing, with the last moment that something happened.
fn quiet(tx: &Connection, now: i64) -> Result<Vec<Quiet>, Failure> {
    let mut statement = tx.prepare_cached(&format!(
        "SELECT t.thread_id, t.project_id, t.payload_json,
           (SELECT max(m.created_at) FROM orchestration_v2_projection_messages m
             WHERE m.thread_id = t.thread_id AND m.role = 'user'),
           (SELECT max(max(r.requested_at, coalesce(r.completed_at, ''),
               coalesce(json_extract(r.payload_json, '$.startedAt'), '')))
             FROM orchestration_v2_projection_runs r WHERE r.thread_id = t.thread_id)
         FROM orchestration_v2_projection_threads t
         WHERE t.archived_at IS NULL AND t.deleted_at IS NULL
           AND coalesce(json_extract(t.payload_json, '$.settledOverride'), '') <> 'settled'
           AND json_extract(t.payload_json, '$.pinnedAt') IS NULL
           AND json_extract(t.payload_json, '$.autoSettleDisabledAt') IS NULL
           AND coalesce(json_extract(t.payload_json, '$.lineage.relationshipToParent'), '') <> 'subagent'
           AND NOT EXISTS (SELECT 1 FROM orchestration_v2_projection_runs r WHERE r.thread_id = t.thread_id
             AND r.status IN ('preparing', 'starting', 'running', 'waiting', 'queued'))
           AND NOT EXISTS (SELECT 1 FROM orchestration_v2_projection_runtime_requests q
             WHERE q.thread_id = t.thread_id AND q.status = 'pending')
           AND NOT EXISTS ({BACKGROUND_WORK} AND p.thread_id = t.thread_id)"
    ))?;
    let mut rows = statement.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let thread: Value = serde_json::from_str(&row.get::<_, String>(2)?)?;
        let at = |value: &Value| value.as_str().and_then(time::millis);
        let snoozed = at(&thread["snoozedUntil"]);
        // "active" means that a person took it out of the Archive.
        if snoozed.is_some_and(|until| until > now) || thread["settledOverride"] == "active" {
            continue;
        }
        let moment = |column: usize| -> Result<Option<i64>, Failure> {
            Ok(row
                .get::<_, Option<String>>(column)?
                .as_deref()
                .and_then(time::millis))
        };
        let active = moment(3)?.max(moment(4)?).or(at(&thread["createdAt"]));
        let Some(since) = active.max(at(&thread["lastSnoozeWakeAt"])).max(snoozed) else {
            continue;
        };
        out.push(Quiet {
            thread: row.get(0)?,
            project: row.get(1)?,
            updated_at: thread["updatedAt"].clone(),
            since,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_can_have_its_own_choice() {
        let settings = json!({ "projectSettingsOverrides": {
            "never": { "sidebarAutoSettleAfterDays": null }, "soon": { "sidebarAutoSettleAfterDays": 1 }, "other": {},
        }});
        assert_eq!(days(&settings, "never"), None);
        assert_eq!(days(&settings, "soon"), Some(1));
        assert_eq!(
            (days(&settings, "other"), days(&settings, "x")),
            (Some(7), Some(7))
        );
        assert_eq!(
            days(&json!({ "sidebarAutoSettleAfterDays": null }), "x"),
            None
        );
    }
}
