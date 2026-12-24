//! Writes down the checkpoint of each run: the state of the project's files, which `checkpoints.rs`
//! keeps in hidden Git commits.

use crate::App;
use crate::db::Failure;
use crate::events::{self, Event, record, text};
use crate::time::{self, part};
use crate::turn::{Write, merge};
use crate::{branches, checkpoints, commands};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A project too large for this gets no checkpoint, and the thread goes on.
const LIMIT: Duration = Duration::from_secs(60);
/// The agent waits for the first one, so it may not take long.
const FIRST_LIMIT: Duration = Duration::from_secs(5);

async fn folder(app: &App, scope_id: &str) -> Result<Option<String>, Failure> {
    let id = scope_id.to_owned();
    app.db
        .read(move |connection| {
            let Some(scope) = record(connection, "checkpoint_scopes", &id)? else {
                return Ok(None);
            };
            if let Some(cwd) = scope["cwd"].as_str() {
                return Ok(Some(cwd.to_owned()));
            }
            Ok(connection
                .query_row(
                    "SELECT coalesce(json_extract(t.payload_json, '$.worktreePath'), p.workspace_root)
                     FROM orchestration_v2_projection_threads t JOIN projection_projects p USING (project_id)
                     WHERE t.thread_id = ?1",
                    [text(&scope, "threadId")],
                    |row| row.get(0),
                )
                .ok())
        })
        .await
}

fn checkpoint(
    scope: &commands::ScopeOf,
    ordinal: i64,
    status: &str,
    files: Vec<Value>,
    now: &str,
) -> Value {
    let id = |ordinal: i64| format!("checkpoint:scope:{}:name:{ordinal}", part(&scope.id));
    json!({
        "id": id(ordinal), "threadId": scope.thread, "scopeId": scope.id,
        "runId": if ordinal == 0 { Value::Null } else { scope.run.as_str().into() }, "nodeId": scope.node,
        "parentCheckpointId": if ordinal == 0 { Value::Null } else { id(ordinal - 1).into() },
        "ordinalWithinScope": ordinal, "appRunOrdinal": if ordinal == 0 { Value::Null } else { ordinal.into() },
        "ref": checkpoints::reference(&scope.id, ordinal), "status": status, "files": files, "capturedAt": now,
    })
}

/// Before the first turn: what the files were before the agent touched them.
pub async fn baseline(thread: &str, cwd: &str) {
    let scope = format!("checkpoint-scope:thread:{thread}:name:root");
    let path = Path::new(cwd);
    if !checkpoints::has(path, &scope, 0).await {
        let _ = tokio::time::timeout(FIRST_LIMIT, checkpoints::capture(path, &scope, 0)).await;
    }
}

/// After a run: keeps the files and writes down which ones the run changed.
pub async fn capture(app: &App, thread: &str, run_id: &str) -> Result<(), Failure> {
    let scope_id = format!("checkpoint-scope:thread:{thread}:name:root");
    let id = run_id.to_owned();
    let Some(stored) = app
        .db
        .read(move |connection| record(connection, "runs", &id))
        .await?
    else {
        return Ok(());
    };
    let ordinal = stored["ordinal"].as_i64().unwrap_or_default();
    let cwd = folder(app, &scope_id).await?.unwrap_or_default();
    let path = PathBuf::from(&cwd);
    let taken = if path.is_dir() {
        tokio::time::timeout(LIMIT, checkpoints::capture(&path, &scope_id, ordinal)).await
    } else {
        Ok(Err("The folder is gone".into()))
    };
    let (kept, files) = match taken {
        Ok(Ok(taken)) => (taken.status == "ready", taken.files),
        Ok(Err(error)) => {
            eprintln!("A checkpoint could not be taken: {error}");
            (false, Vec::new())
        }
        Err(_) => {
            eprintln!("A checkpoint took too long, so this turn has none.");
            (false, Vec::new())
        }
    };
    let first = kept && checkpoints::has(&path, &scope_id, 0).await;
    app.shared::<branches::Changed>().tell();
    let (thread, run_id) = (thread.to_owned(), run_id.to_owned());
    app.db
        .write(move |transaction| {
            let (Some(run), Some(owner)) = (record(transaction, "runs", &run_id)?, record(transaction, "threads", &thread)?) else {
                return Ok(());
            };
            let Some(scope) = commands::scope(transaction, &run)? else {
                return Ok(());
            };
            if !owner["deletedAt"].is_null() {
                return Ok(());
            }
            let command = format!("command:effect:checkpoint.capture:{run_id}");
            if events::receipt(transaction, &command)?.is_some() {
                return Ok(());
            }
            let now = time::now();
            let of = commands::ScopeOf { id: scope_id, thread: thread.clone(), run: run_id.clone(), node: scope.root.clone() };
            let mut out: Vec<Event> = Vec::new();
            let zero = checkpoint(&of, 0, if first { "ready" } else { "missing" }, Vec::new(), &now);
            let known = record(transaction, "checkpoints", text(&zero, "id"))?;
            if known.as_ref().is_none_or(|known| known["status"] != "ready") {
                let mut event = scope.event("checkpoint.captured", Some(&scope.root), zero);
                event.run = None;
                out.push(event);
            }
            let this = checkpoint(&of, ordinal, if kept { "ready" } else { "missing" }, files.clone(), &now);
            let this_id = text(&this, "id").to_owned();
            out.push(scope.event("checkpoint.captured", Some(&scope.root), this));
            let mut item = json!({
                "id": format!("turn-item:provider:{}:native-item:{}", scope.driver, part(&format!("checkpoint:{this_id}"))),
                "threadId": thread, "runId": run_id, "nodeId": scope.root, "providerThreadId": scope.provider_thread,
                "providerTurnId": null, "nativeItemRef": null, "parentItemId": null, "ordinal": 0, "status": "completed",
                "title": null, "startedAt": now, "completedAt": now, "updatedAt": now, "type": "checkpoint",
                "checkpointId": this_id, "scopeId": of.id,
            });
            merge(&mut item, &json!({ "files": files }));
            out.push(scope.event("turn-item.updated", Some(&scope.root), item));
            let done: Write = scope.patch("run.updated", &run_id, json!({ "checkpointId": this_id }));
            out.extend(scope.resolve(transaction, vec![done])?);
            let sequence = events::store(transaction, Some(&command), out)?;
            events::accept(transaction, &command, "checkpoint.capture", ("thread", &thread), Ok(sequence))
        })
        .await
}
