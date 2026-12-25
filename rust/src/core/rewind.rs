//! Going back to an earlier point of a thread, with "Edit from here". The turns after it are marked
//! as taken back, and the files of the thread's own worktree can go back with them. The rules are
//! those of `Orchestrator.ts`, `CheckpointRollbackService.ts` and `CheckpointRestoreSafety.ts`.
//!
//! Claude goes on in its own conversation after the last message that stays (`point`). Where that is
//! not known, and with Codex, a new one starts with what was said up to that point, as after a
//! change of agent (`prompt::earlier`).

use super::commands::Then;
use super::events::{self, Event, Table, get, get_of, list};
use super::runs::{self, text};
use super::turn::merge;
use super::{Core, recovery};
use crate::App;
use crate::db::Failure;
use crate::extra::checkpoints::service::Checkpoints;
use crate::paths;
use crate::reservations;
use crate::time;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const WORK: &str = "provider-thread.rollback";
const SHARED: &str = "File restore requires an isolated worktree. This workspace may contain changes from another thread or a side chat. Rewind the conversation without restoring files instead, or delete side chats you no longer need.";
/// Said to who wants another account while files and conversation go back.
pub const WAIT: &str = "Wait for the thread to finish rewinding before changing providers.";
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
        let Some((turn, conversation)) = turn_at(tx, id, ordinal)? else {
            return Ok(Err(format!(
                "Cannot roll back to checkpoint {wanted}: its provider turn is unavailable."
            )));
        };
        if conversation != active {
            return Ok(Err(format!(
                "Cannot roll back provider thread {active} to checkpoint {wanted}: target provider turn {turn} belongs to provider thread {conversation}."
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

/// The turn that an agent did for a run that still counts, and the conversation it belongs to.
fn turn_at(
    tx: &Connection,
    thread: &str,
    ordinal: i64,
) -> Result<Option<(String, String)>, Failure> {
    let mut turns = tx.prepare_cached(
        "SELECT t.provider_turn_id, t.provider_thread_id FROM orchestration_v2_projection_runs r
         JOIN orchestration_v2_projection_provider_turns t
           ON t.run_attempt_id = json_extract(r.payload_json, '$.activeAttemptId')
         WHERE r.thread_id = ?1 AND r.ordinal = ?2 AND r.status <> 'rolled_back'
         ORDER BY t.ordinal DESC LIMIT 1",
    )?;
    let found = turns.query_row(params![thread, ordinal], |row| {
        Ok((row.get(0)?, row.get(1)?))
    });
    Ok(found.optional()?)
}

/// Whether a thread still has to go back. With `run`, only when that was asked before its start.
pub fn is_pending(tx: &Connection, thread: &str, run: Option<&str>) -> Result<bool, Failure> {
    Ok(tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM orchestration_v2_effect_outbox
           WHERE thread_id = ?1 AND effect_type = ?2 AND status IN ('pending', 'running')
             AND (?3 IS NULL OR rowid < (SELECT max(rowid) FROM orchestration_v2_effect_outbox
               WHERE thread_id = ?1 AND effect_type = 'provider-turn.start'
                 AND json_extract(payload_json, '$.runId') = ?3)))",
        params![thread, WORK, run],
        |row| row.get(0),
    )?)
}

/// Waits with a start until the thread went back, if that was asked before.
pub async fn done_before(app: &App, thread: &str, run: &str) -> Result<(), Failure> {
    loop {
        let (id, run) = (thread.to_owned(), run.to_owned());
        let mut newest = app.db.events();
        newest.borrow_and_update();
        if !app
            .db
            .read(move |tx| is_pending(tx, &id, Some(&run)))
            .await?
        {
            return Ok(());
        }
        // Its end is not always an event, so it looks again by itself too.
        let _ = tokio::time::timeout(Duration::from_millis(100), newest.changed()).await;
    }
}

/// The number of the run after which a snapshot was taken. The one from before the first run is 0.
fn ordinal_of(checkpoint: &Value) -> i64 {
    let own = checkpoint["appRunOrdinal"].as_i64();
    own.or(checkpoint["ordinalWithinScope"].as_i64())
        .unwrap_or(0)
}

/// Whether a thread is the only one that works in its folder. Putting files back would undo what
/// another one did there, so every doubt is a no.
fn is_alone(tx: &Connection, thread: &Value, cwd: &str) -> Result<bool, Failure> {
    let place = |folder: &str| paths::place(&paths::from_client(folder));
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
    for run in list(tx, Table::Runs, id, "")? {
        // A message that came after this was asked waits for it, see `done_before`.
        let later = run["status"] == "starting" && is_pending(tx, id, Some(text(&run, "id")))?;
        if runs::is_active(&run) && !later {
            return failed();
        }
    }
    let active = text(work, "providerThreadId");
    let conversation = get(tx, Table::ProviderThreads, active)?.unwrap_or_default();
    // Another account since then has a conversation of its own.
    if checkpoint["status"] == "stale"
        || thread["activeProviderThreadId"] != active
        || conversation["providerInstanceId"] != thread["modelSelection"]["instanceId"]
    {
        return failed();
    }
    let ordinal = ordinal_of(&checkpoint);
    if ordinal > 0 && turn_at(tx, id, ordinal)?.is_none_or(|(_, of)| of != active) {
        return failed();
    }
    let cwd = text(&scope, "cwd").to_owned();
    let files = work["restoreFiles"] != false && work["files"] != "restored";
    if files && !is_alone(tx, &thread, &cwd)? {
        return Ok(Err(SHARED.to_owned()));
    }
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
    let (work, open, folder) = app
        .db
        .read(move |tx| {
            let work: String = tx.query_row(
                "SELECT payload_json FROM orchestration_v2_effect_outbox WHERE command_id = ?1 AND effect_type = ?2",
                [&command, WORK],
                |row| row.get(0),
            )?;
            let known = get(tx, Table::Threads, &id)?.unwrap_or_default();
            Ok((
                serde_json::from_str::<Value>(&work)?,
                recovery::open_captures(tx, Some(&id))?,
                known["worktreePath"].as_str().map(paths::from_client),
            ))
        })
        .await?;
    let checkpoints = app.shared::<Checkpoints>();
    if let Some(numbers) = work["forget"].as_array() {
        // The server stopped after everything else was done.
        let numbers: Vec<_> = numbers.iter().filter_map(Value::as_i64).collect();
        let cwd = PathBuf::from(text(&work, "cwd"));
        if cwd.is_dir() {
            checkpoints.forget(thread, &cwd, &numbers).await;
        }
        return Ok(Ok(()));
    }
    for turn in open {
        runs::capture(app, &turn).await;
    }
    // From before the look at who else works there, until the files are back.
    let _alone = match folder.filter(|_| work["restoreFiles"] != false) {
        Some(folder) => Some(reservations::alone(&folder).await),
        None => None,
    };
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
    let cwd = PathBuf::from(&back.cwd);
    if back.files {
        // Written down on both sides, so that a stop in between does not do it twice: the person
        // may have changed files since.
        let again = work["files"] == "restoring";
        note(app, request, json!({ "files": "restoring" })).await?;
        checkpoints
            .go_back(thread, &cwd, back.ordinal, again)
            .await?;
        note(app, request, json!({ "files": "restored" })).await?;
    }
    let (id, ordinal, command) = (thread.to_owned(), back.ordinal, request.to_owned());
    let old = back.thread["activeProviderThreadId"].clone();
    let numbers = app
        .db
        .write(move |tx| {
            let numbers = take_back(tx, &id, old.as_str().unwrap_or_default(), ordinal)?;
            write_note(tx, &command, &json!({ "forget": numbers, "cwd": back.cwd }))?;
            Ok(numbers)
        })
        .await?;
    if Path::new(&cwd).is_dir() {
        // The next turn takes a new snapshot of how the files are now.
        checkpoints.forget(thread, &cwd, &numbers).await;
    }
    app.shared::<crate::branches::Changed>().tell();
    Ok(Ok(()))
}

/// How far it is, in the record of the work itself.
fn write_note(tx: &Transaction, request: &str, more: &Value) -> Result<(), Failure> {
    tx.execute(
        "UPDATE orchestration_v2_effect_outbox SET payload_json = json_patch(payload_json, ?1), updated_at = ?2
         WHERE command_id = ?3 AND effect_type = ?4",
        params![more.to_string(), time::now(), request, WORK],
    )?;
    Ok(())
}

async fn note(app: &App, request: &str, more: Value) -> Result<(), Failure> {
    let request = request.to_owned();
    app.db
        .write(move |tx| write_note(tx, &request, &more))
        .await
}

/// The message of Claude after which its own conversation goes on, as the record of the conversation
/// names it, or nothing there when no turn came later. As `resolveClaudeRollbackResumeSessionAt`.
/// `None` when it needs a new conversation.
fn point(
    tx: &Connection,
    thread: &str,
    conversation: &Value,
    ordinal: i64,
) -> Result<Option<Value>, Failure> {
    if conversation["driver"] != "claudeAgent"
        || conversation["nativeThreadRef"]["nativeId"].is_null()
        || ordinal == 0
    {
        return Ok(None);
    }
    let Some((turn, _)) = turn_at(tx, thread, ordinal)? else {
        return Ok(None);
    };
    let (native, is_last): (Option<String>, bool) = tx.query_row(
        "SELECT json_extract(turn.payload_json, '$.nativeTurnRef.nativeId'),
           NOT EXISTS (SELECT 1 FROM orchestration_v2_projection_provider_turns later
             WHERE later.provider_thread_id = turn.provider_thread_id AND later.ordinal > turn.ordinal)
         FROM orchestration_v2_projection_provider_turns turn WHERE turn.provider_turn_id = ?1",
        [turn],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    // Claude did not name every turn.
    let native = native.filter(|native| !native.starts_with("turn:"));
    Ok(match native {
        Some(native) => {
            Some(json!({ "driver": "claudeAgent", "nativeId": native, "strength": "weak" }))
        }
        None if is_last => Some(Value::Null),
        None => None,
    })
}

/// Claude wrote something after the point it went back to, so its conversation ends there now.
pub async fn went_on(app: &App, thread: &str, conversation: &str) -> Result<(), Failure> {
    let (thread, conversation) = (thread.to_owned(), conversation.to_owned());
    app.db
        .write(move |tx| {
            let Some(mut record) = get(tx, Table::ProviderThreads, &conversation)? else {
                return Ok(());
            };
            record["nativeConversationHeadRef"] = Value::Null;
            record["updatedAt"] = json!(time::now());
            let meta = json!({ "driver": record["driver"], "providerInstanceId": record["providerInstanceId"] });
            let event = Event::new("provider-thread.updated", record, meta);
            events::append(tx, &thread, None, vec![event]).map(|_| ())
        })
        .await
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
    let active = get(tx, Table::ProviderThreads, conversation)?.ok_or("no conversation")?;
    let account =
        json!({ "driver": active["driver"], "providerInstanceId": active["providerInstanceId"] });
    let runs = list(tx, Table::Runs, id, "ORDER BY ordinal")?;
    let mut others = list(tx, Table::ProviderThreads, id, "AND owner_node_id IS NULL")?;
    others.retain(|other| {
        other["id"] != conversation
            && runs.iter().any(|run| {
                run["providerThreadId"] == other["id"] && run["ordinal"].as_i64() > Some(ordinal)
            })
    });
    let point = point(tx, id, &active, ordinal)?;
    // Another account that did a part of what is taken back would remember it, when the person
    // comes back to it.
    for mut changed in std::iter::once(active).chain(others) {
        let last = if changed["id"] == conversation {
            (ordinal > 0).then_some(ordinal)
        } else {
            let own = runs
                .iter()
                .filter(|run| run["providerThreadId"] == changed["id"]);
            own.filter_map(|run| run["ordinal"].as_i64())
                .filter(|own| *own <= ordinal)
                .max()
        };
        let meta = json!({ "driver": changed["driver"], "providerInstanceId": changed["providerInstanceId"] });
        let is_active = changed["id"] == conversation;
        merge(
            &mut changed,
            &json!({
                "contextUsage": null, "status": "not_loaded", "lastRunOrdinal": last, "updatedAt": now,
            }),
        );
        match &point {
            Some(point) if is_active => changed["nativeConversationHeadRef"] = point.clone(),
            _ => merge(
                &mut changed,
                &json!({ "nativeThreadRef": null, "nativeConversationHeadRef": null }),
            ),
        }
        events.push(Event::new("provider-thread.updated", changed, meta));
    }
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

/// Goes on with what the last stop cut off, from where it was.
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
