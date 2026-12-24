//! Going back to an earlier point of a thread, with "Edit from here". The turns after it are marked
//! as taken back, and the files of the thread's own worktree can go back with them. The rules are
//! those of `Orchestrator.ts`, `CheckpointRollbackService.ts` and `CheckpointRestoreSafety.ts`.
//!
//! The original lets the agent take back its own conversation. Here a new one starts with what was
//! said up to that point, as after a change of agent (`prompt::earlier`).

use super::commands::Then;
use super::events::{self, Event, Table, get, get_of, list};
use super::runs::{self, text};
use super::turn::merge;
use super::{Core, recovery};
use crate::App;
use crate::db::Failure;
use crate::extra::checkpoints::service::Checkpoints;
use crate::paths;
use crate::time;
use rusqlite::{Connection, Transaction, params};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const WORK: &str = "provider-thread.rollback";
const SHARED: &str = "File restore requires an isolated worktree. This workspace may contain changes from another thread or a side chat. Rewind the conversation without restoring files instead, or delete side chats you no longer need.";
const FAILED: &str = "The provider could not roll back this conversation. Try again; if it keeps failing, check the provider and server logs.";

type Decided = Result<(Vec<Event>, Vec<Then>), String>;

/// Writes down that a thread goes back. `carry_out` does it.
pub fn decide(tx: &Transaction, thread: &Value, command: &Value) -> Result<Decided, Failure> {
    let (id, request) = (text(thread, "id"), text(command, "commandId"));
    let active = text(thread, "activeProviderThreadId");
    if get(tx, Table::ProviderThreads, active)?.is_none() {
        return Ok(Err(
            "No active provider thread exists for rollback.".to_owned()
        ));
    }
    let wanted = text(command, "checkpointId");
    let Some(checkpoint) = get_of(tx, Table::Checkpoints, id, wanted)? else {
        return Ok(Err(format!("Checkpoint {wanted} was not found.")));
    };
    let files = command["restoreFiles"] != false;
    let ordinal = ordinal_of(&checkpoint);
    let between = checkpoint["appRunOrdinal"].is_null() && checkpoint["runId"].is_null();
    if between && ordinal > 0 {
        return Ok(Err(if files {
            "The preceding run has no file checkpoint. Rewind the conversation and keep file changes."
        } else {
            "The provider conversation cannot be restored to the start of this handoff."
        }
        .to_owned()));
    }
    let status = text(&checkpoint, "status");
    if status != "ready" && (files || !matches!(status, "error" | "missing")) {
        return Ok(Err(format!(
            "Checkpoint {wanted} is {status} and cannot be restored."
        )));
    }
    let scope_id = text(&checkpoint, "scopeId");
    let Some(scope) = get_of(tx, Table::Scopes, id, scope_id)? else {
        return Ok(Err(format!("Checkpoint scope {scope_id} was not found.")));
    };
    if command["scopeId"] != scope_id {
        return Ok(Err(format!(
            "Checkpoint {wanted} belongs to scope {scope_id}, not {}.",
            text(command, "scopeId")
        )));
    }
    if scope["repositoryPath"].is_string() {
        return Ok(Err(format!(
            "Checkpoint {wanted} belongs to a tracked repository; roll back to the thread's own checkpoint instead."
        )));
    }
    if files && !is_alone(tx, thread, text(&scope, "cwd"))? {
        return Ok(Err(SHARED.to_owned()));
    }
    if ordinal > 0 {
        let runs = list(tx, Table::Runs, id, "AND status <> 'rolled_back'")?;
        if !runs.iter().any(|run| run["ordinal"] == ordinal) {
            return Ok(Err(format!(
                "Cannot roll back to checkpoint {wanted}: its provider turn is unavailable."
            )));
        }
    }
    let now = time::now();
    let meta = json!({ "providerInstanceId": thread["providerInstanceId"] });
    let mut changed = thread.clone();
    merge(
        &mut changed,
        &json!({
            "rollbackRequestId": request, "rollbackFailure": null, "rollbackUnrestored": null, "updatedAt": now,
        }),
    );
    let asked = json!({ "scopeId": scope_id, "checkpointId": wanted, "requestedAt": now });
    let work = json!({
        "type": WORK, "restoreFiles": files, "providerThreadId": active, "checkpointId": wanted, "scopeId": scope_id,
    });
    tx.execute(
        "INSERT INTO orchestration_v2_effect_outbox (effect_id, command_id, thread_id, effect_type,
           payload_json, status, attempt_count, available_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'pending', 0, ?6, ?6, ?6) ON CONFLICT(effect_id) DO NOTHING",
        params![
            format!("effect:{request}:{WORK}:{active}:{wanted}"),
            request,
            id,
            WORK,
            work.to_string(),
            now
        ],
    )?;
    Ok(Ok((
        vec![
            Event::new("thread.metadata-updated", changed, meta.clone()),
            Event::new("checkpoint.rollback-requested", asked, meta),
        ],
        vec![Then::Rewind(request.to_owned())],
    )))
}

/// The number of the run after which a snapshot was taken. The one from before the first run is 0.
fn ordinal_of(checkpoint: &Value) -> i64 {
    let own = checkpoint["appRunOrdinal"].as_i64();
    own.or(checkpoint["ordinalWithinScope"].as_i64())
        .unwrap_or(0)
}

/// The real place of a folder. When it is gone, the real place of what is left of its path.
fn place(folder: &str) -> Option<PathBuf> {
    let folder = paths::tidy(&paths::from_client(folder));
    // To look there would sign in on another computer, and nobody knows who else uses it.
    if paths::is_network(&folder.to_string_lossy()) {
        return None;
    }
    let mut rest = Vec::new();
    let mut known = folder.as_path();
    loop {
        if let Some(real) = paths::real(known) {
            return Some(rest.iter().rev().fold(real, |path, name| path.join(name)));
        }
        rest.push(known.file_name()?.to_owned());
        known = known.parent()?;
    }
}

/// Whether a thread is the only one that works in its folder. Putting files back would undo what
/// another one did there, so every doubt is a no.
fn is_alone(tx: &Connection, thread: &Value, cwd: &str) -> Result<bool, Failure> {
    let Some(own) = thread["worktreePath"].as_str().and_then(place) else {
        return Ok(false);
    };
    if place(cwd).as_ref() != Some(&own) {
        return Ok(false);
    }
    let mut others = tx.prepare_cached(
        "SELECT t.thread_id, json_extract(t.payload_json, '$.worktreePath'), p.workspace_root,
           json_extract(t.payload_json, '$.lineage.sideChat') IS 1
             AND NOT EXISTS (SELECT 1 FROM orchestration_v2_projection_runs r WHERE r.thread_id = t.thread_id
               AND r.status IN ('queued', 'preparing', 'starting', 'running', 'waiting'))
             AND NOT EXISTS (SELECT 1 FROM orchestration_v2_projection_turn_items i WHERE i.thread_id = t.thread_id
               AND i.type IN ('command_execution', 'file_change', 'dynamic_tool'))
         FROM orchestration_v2_projection_threads t
         LEFT JOIN projection_projects p ON p.project_id = t.project_id
         WHERE t.deleted_at IS NULL AND t.thread_id <> ?1",
    )?;
    let mut scopes = tx.prepare_cached(
        "SELECT json_extract(payload_json, '$.cwd') FROM orchestration_v2_projection_checkpoint_scopes
         WHERE thread_id = ?1",
    )?;
    let mut rows = others.query([text(thread, "id")])?;
    while let Some(row) = rows.next()? {
        let worktree: Option<String> = row.get(1)?;
        // A side chat that only answered questions never changed a file.
        if row.get(3)? && worktree.as_deref() == thread["worktreePath"].as_str() {
            continue;
        }
        let mut folders: Vec<Option<String>> = scopes
            .query_map([row.get::<_, String>(0)?], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        folders.push(worktree.or(row.get(2)?));
        if folders.last().is_none_or(Option::is_none) {
            return Ok(false);
        }
        for folder in folders.into_iter().flatten() {
            let Some(folder) = place(&folder) else {
                return Ok(false);
            };
            if folder.starts_with(&own) || own.starts_with(&folder) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Everything that is taken back.
struct Back {
    thread: Value,
    ordinal: i64,
    cwd: String,
    files: bool,
}

fn read(tx: &Connection, id: &str, work: &Value) -> Result<Result<Option<Back>, String>, Failure> {
    let failed = || Ok(Err(FAILED.to_owned()));
    let Some(thread) = get(tx, Table::Threads, id)?.filter(|it| it["deletedAt"].is_null()) else {
        return Ok(Ok(None));
    };
    let (Some(checkpoint), Some(scope)) = (
        get_of(tx, Table::Checkpoints, id, text(work, "checkpointId"))?,
        get_of(tx, Table::Scopes, id, text(work, "scopeId"))?,
    ) else {
        return failed();
    };
    let busy = list(tx, Table::Runs, id, "")?.iter().any(runs::is_active);
    // Another account since then has a conversation of its own.
    if busy
        || checkpoint["status"] == "stale"
        || thread["activeProviderThreadId"] != work["providerThreadId"]
    {
        return failed();
    }
    let cwd = text(&scope, "cwd").to_owned();
    let files = work["restoreFiles"] != false;
    if files && !is_alone(tx, &thread, &cwd)? {
        return Ok(Err(SHARED.to_owned()));
    }
    let ordinal = ordinal_of(&checkpoint);
    Ok(Ok(Some(Back {
        thread,
        ordinal,
        cwd,
        files,
    })))
}

/// Does what `decide` wrote down. It returns at once.
pub fn carry_out(app: &App, thread: &str, request: &str) {
    let (app, thread, request) = (app.clone(), thread.to_owned(), request.to_owned());
    tokio::spawn(async move {
        let failure = match go_back(&app, &thread, &request).await {
            Ok(Ok(())) => None,
            Ok(Err(message)) => Some(message),
            Err(error) => {
                eprintln!("a thread could not go back: {error}");
                Some(FAILED.to_owned())
            }
        };
        if let Err(error) = finish(&app, &thread, &request, failure).await {
            eprintln!("the end of going back could not be stored: {error}");
        }
        if let Err(error) = runs::next(&app, &thread).await {
            eprintln!("the next message could not start: {error}");
        }
    });
}

async fn go_back(app: &App, thread: &str, request: &str) -> Result<Result<(), String>, Failure> {
    let slot = app.shared::<Core>().slot(thread);
    // Held to the end, so that no turn begins while its files change.
    let mut agent = slot.lock().await;
    let (id, command) = (thread.to_owned(), request.to_owned());
    let (work, open) = app
        .db
        .read(move |tx| {
            let work: String = tx.query_row(
                "SELECT payload_json FROM orchestration_v2_effect_outbox WHERE command_id = ?1 AND effect_type = ?2",
                [&command, WORK],
                |row| row.get(0),
            )?;
            Ok((
                serde_json::from_str::<Value>(&work)?,
                recovery::open_captures(tx, Some(&id))?,
            ))
        })
        .await?;
    for turn in open {
        runs::capture(app, &turn).await;
    }
    let (id, asked) = (thread.to_owned(), work.clone());
    let back = match app.db.read(move |tx| read(tx, &id, &asked)).await? {
        Ok(Some(back)) => back,
        Ok(None) => return Ok(Ok(())),
        Err(message) => return Ok(Err(message)),
    };
    // What it still runs could change the files again.
    if let Some(agent) = agent.take() {
        agent.close().await;
        super::commands::closed(app, thread).await;
    }
    let (checkpoints, cwd) = (app.shared::<Checkpoints>(), PathBuf::from(&back.cwd));
    if back.files {
        checkpoints.go_back(thread, &cwd, back.ordinal).await?;
    }
    let (id, ordinal) = (thread.to_owned(), back.ordinal);
    let old = back.thread["activeProviderThreadId"].clone();
    let numbers = app
        .db
        .write(move |tx| take_back(tx, &id, old.as_str().unwrap_or_default(), ordinal))
        .await?;
    if Path::new(&cwd).is_dir() {
        // The next turn takes a new snapshot of how the files are now.
        checkpoints.forget(thread, &cwd, &numbers).await;
    }
    app.shared::<crate::branches::Changed>().tell();
    Ok(Ok(()))
}

/// Marks what came after a point as taken back. Gives the numbers of the snapshots that are not
/// valid any more.
fn take_back(
    tx: &Transaction,
    id: &str,
    conversation: &str,
    ordinal: i64,
) -> Result<Vec<i64>, Failure> {
    let now = time::now();
    let mut events = Vec::new();
    let conversation = get(tx, Table::ProviderThreads, conversation)?.ok_or("no conversation")?;
    let account = json!({ "driver": conversation["driver"], "providerInstanceId": conversation["providerInstanceId"] });
    let mut changed = conversation;
    merge(
        &mut changed,
        &json!({
            "nativeThreadRef": null, "nativeConversationHeadRef": null, "contextUsage": null,
            "status": "not_loaded", "lastRunOrdinal": (ordinal > 0).then_some(ordinal), "updatedAt": now,
        }),
    );
    events.push(Event::new(
        "provider-thread.updated",
        changed,
        account.clone(),
    ));
    let mut numbers = Vec::new();
    for mut stale in list(tx, Table::Checkpoints, id, "AND status <> 'stale'")? {
        if ordinal_of(&stale) <= ordinal {
            continue;
        }
        if stale["status"] != "missing" {
            numbers.push(ordinal_of(&stale));
        }
        let meta = json!({ "providerInstanceId": account["providerInstanceId"], "runId": stale["runId"], "nodeId": stale["nodeId"] });
        stale["status"] = json!("stale");
        events.push(Event::new("checkpoint.captured", stale, meta));
    }
    let ended =
        "AND status IN ('completed', 'interrupted', 'failed', 'cancelled') ORDER BY ordinal";
    let mut back = list(tx, Table::Runs, id, ended)?;
    back.retain(|run| run["ordinal"].as_i64().unwrap_or(0) > ordinal);
    for mut plan in list(tx, Table::Plans, id, "AND status <> 'superseded'")? {
        if back.iter().any(|run| run["id"] == plan["runId"]) {
            let meta = json!({ "providerInstanceId": account["providerInstanceId"], "runId": plan["runId"], "nodeId": plan["nodeId"] });
            plan["status"] = json!("superseded");
            events.push(Event::new("plan.updated", plan, meta));
        }
    }
    let end = json!({ "status": "rolled_back", "completedAt": now });
    for mut run in back {
        let meta = json!({ "providerInstanceId": run["providerInstanceId"], "runId": run["id"], "nodeId": run["rootNodeId"] });
        let node = get(tx, Table::Nodes, text(&run, "rootNodeId"))?;
        merge(&mut run, &end);
        events.push(Event::new("run.updated", run, meta.clone()));
        if let Some(mut node) = node {
            merge(&mut node, &end);
            events.push(Event::new("node.updated", node, meta));
        }
    }
    events::append(tx, id, None, events)?;
    Ok(numbers)
}

async fn finish(
    app: &App,
    thread: &str,
    request: &str,
    failure: Option<String>,
) -> Result<(), Failure> {
    let (id, request) = (thread.to_owned(), request.to_owned());
    app.db
        .write(move |tx| {
            let now = time::now();
            tx.execute(
                "UPDATE orchestration_v2_effect_outbox SET status = ?1, attempt_count = attempt_count + 1,
                   updated_at = ?2, completed_at = ?2, last_error = ?3
                 WHERE command_id = ?4 AND effect_type = ?5 AND status IN ('pending', 'running')",
                params![
                    if failure.is_none() { "succeeded" } else { "failed" },
                    now,
                    failure,
                    request,
                    WORK
                ],
            )?;
            let (Some(message), Some(mut thread)) = (failure, get(tx, Table::Threads, &id)?) else {
                return Ok(());
            };
            if thread["rollbackRequestId"] != request.as_str() || !thread["deletedAt"].is_null() {
                return Ok(());
            }
            merge(
                &mut thread,
                &json!({ "rollbackFailure": { "requestId": request, "message": message }, "updatedAt": now }),
            );
            let meta = json!({ "providerInstanceId": thread["providerInstanceId"] });
            let event = Event::new("thread.metadata-updated", thread, meta);
            events::append(tx, &id, None, vec![event]).map(|_| ())
        })
        .await
}

/// Goes on with what the last stop cut off. Doing it twice gives the same.
pub async fn left_over(app: &App) -> Result<(), Failure> {
    let left: Vec<(String, String)> = app
        .db
        .read(|tx| {
            let mut statement = tx.prepare(
                "SELECT thread_id, command_id FROM orchestration_v2_effect_outbox
                 WHERE status IN ('pending', 'running') AND effect_type = ?1 ORDER BY rowid",
            )?;
            let rows = statement.query_map([WORK], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await?;
    for (thread, request) in left {
        carry_out(app, &thread, &request);
    }
    Ok(())
}
