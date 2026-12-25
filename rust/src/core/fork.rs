//! A new thread that starts from what was said in another one: a fork, or a side chat beside it.
//! And the way back: what was said in a side chat, told to the thread it came from.
//!
//! The original lets the agent copy its own conversation where it can. Here the new agent always
//! reads what was said and done, as after a change of agent (`handoff`).

use super::commands::Then;
use super::events::{self, Event, Table, get, list};
use super::runs::text;
use super::turn::{ended, merge};
use crate::db::Failure;
use crate::time;
use rusqlite::{Connection, OptionalExtension, Transaction};
use serde_json::{Value, json};

type Decided = Result<(Vec<Event>, Vec<Then>), String>;

/// The run that a command names, or the newest that ended well.
fn source_run(tx: &Connection, thread: &str, point: &Value) -> Result<Option<Value>, Failure> {
    let wanted = match text(point, "type") {
        "run" => point["runId"].as_str().map(str::to_owned),
        "checkpoint" => tx
            .query_row(
                "SELECT json_extract(payload_json, '$.runId') FROM orchestration_v2_projection_checkpoints
                 WHERE thread_id = ?1 AND checkpoint_id = ?2",
                [thread, text(point, "checkpointId")],
                |row| row.get(0),
            )
            .optional()?
            .flatten(),
        _ => {
            let runs = list(tx, Table::Runs, thread, "AND status = 'completed' ORDER BY ordinal DESC LIMIT 1")?;
            return Ok(runs.into_iter().next());
        }
    };
    let run = wanted
        .map(|run| get(tx, Table::Runs, &run))
        .transpose()?
        .flatten();
    Ok(run.filter(|run| run["threadId"] == thread))
}

/// Where in the agent's own record the copied part ends.
pub fn point_of(tx: &Connection, thread: &str, run: Option<&Value>) -> Result<Value, Failure> {
    let mut point = json!({ "threadId": thread });
    let Some(run) = run else {
        return Ok(point);
    };
    point["runId"] = run["id"].clone();
    if !run["checkpointId"].is_null() {
        point["checkpointId"] = run["checkpointId"].clone();
    }
    if let Some(conversation) = get(tx, Table::ProviderThreads, text(run, "providerThreadId"))?
        && !conversation["nativeThreadRef"].is_null()
    {
        point["providerThreadRef"] = conversation["nativeThreadRef"].clone();
    }
    let turn: Option<String> = tx
        .query_row(
            "SELECT json_extract(payload_json, '$.nativeTurnRef') FROM orchestration_v2_projection_provider_turns
             WHERE thread_id = ?1 AND run_attempt_id = ?2 ORDER BY ordinal DESC LIMIT 1",
            [thread, text(run, "activeAttemptId")],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    if let Some(turn) = turn {
        point["providerTurnRef"] = serde_json::from_str(&turn)?;
    }
    Ok(point)
}

fn transfer(kind: &str, source: &str, target: &str, now: &str) -> Value {
    json!({
        "id": format!("context-transfer:type:{kind}:source-thread:{source}:target-thread:{target}:{}", time::uuid()),
        "type": kind, "sourceThreadId": source, "targetThreadId": target,
        "sourcePoint": null, "basePoint": null, "sourceProviderInstanceId": null,
        "targetProviderInstanceId": null, "targetRunId": null, "status": "pending", "resolution": null,
        "createdBy": "user", "error": null, "createdAt": now, "updatedAt": now, "consumedAt": null,
    })
}

pub fn fork(tx: &Transaction, command: &Value) -> Result<Decided, Failure> {
    let (source, target) = (
        text(command, "sourceThreadId"),
        text(command, "targetThreadId"),
    );
    let side = command["sideChat"] == true;
    let Some(from) = get(tx, Table::Threads, source)? else {
        return Ok(Err(format!(
            "No orchestration projection exists for thread {source}."
        )));
    };
    if !from["deletedAt"].is_null() {
        return Ok(Err(format!("Thread {source} was deleted.")));
    }
    if get(tx, Table::Threads, target)?.is_some() {
        return Ok(Err(format!("Thread {target} already exists.")));
    }
    let lineage = &from["lineage"];
    if side && lineage["sideChat"] == true {
        return Ok(Err("A side chat cannot start another side chat.".into()));
    }
    if side && lineage["relationshipToParent"] == "subagent" {
        return Ok(Err("A subagent cannot start a side chat.".into()));
    }
    let point = &command["sourcePoint"];
    let run = source_run(tx, source, point)?;
    match &run {
        // A side chat may open during the first turn.
        None if side && point["type"] == "latest_stable" => {}
        None => {
            return Ok(Err(format!(
                "No stable source run was found for fork source {}.",
                text(point, "type")
            )));
        }
        Some(run) if !(ended(text(run, "status")) || run["status"] == "waiting") => {
            return Ok(Err(format!(
                "Fork source run {} is {}; in-progress and rolled-back runs cannot be forked.",
                text(run, "id"),
                text(run, "status")
            )));
        }
        Some(_) => {}
    }
    let now = command["createdAt"]
        .as_str()
        .map_or_else(time::now, str::to_owned);
    let mut thread = from.clone();
    if let Some(thread) = thread.as_object_mut() {
        for name in [
            "delegatedFrom",
            "launchedFrom",
            "workflowRun",
            "handoff",
            "movedSubagentBranches",
            "rollbackRequestId",
            "group",
        ] {
            thread.shift_remove(name);
        }
    }
    let title = command["title"]
        .as_str()
        .map_or_else(|| format!("{} fork", text(&from, "title")), str::to_owned);
    let mut family = json!({
        "parentThreadId": source, "relationshipToParent": "fork",
        "rootThreadId": lineage["rootThreadId"].as_str().unwrap_or(source),
    });
    if side {
        family["sideChat"] = json!(true);
    } else if lineage["sideChat"] == true {
        family["sideChatContextThreadId"] = lineage["parentThreadId"].clone();
    } else if !lineage["sideChatContextThreadId"].is_null() {
        family["sideChatContextThreadId"] = lineage["sideChatContextThreadId"].clone();
    }
    let forked = run
        .as_ref()
        .map(|run| json!({ "type": "run", "threadId": source, "runId": run["id"] }));
    merge(
        &mut thread,
        &json!({
            "createdBy": command["createdBy"].as_str().unwrap_or("user"),
            "creationSource": command["creationSource"].as_str().unwrap_or("web"),
            "id": target, "title": title, "titleRegeneration": null, "lastTitleRegeneration": null,
            "titleRenamed": false, "activeProviderThreadId": null, "lineage": family, "forkedFrom": forked,
            "createdAt": now, "updatedAt": now, "archivedAt": null, "settledOverride": null, "settledAt": null,
            "unsettledAt": null, "snoozedUntil": null, "snoozedAt": null, "lastSnoozeWakeAt": null,
            "limitRecovery": null, "rollbackFailure": null, "rollbackUnrestored": null, "pinnedAt": null,
            "pinOrderKey": null, "activeOrderKey": null, "activeOrderAt": null, "autoSettleDisabledAt": null,
            "guestShare": null, "lastVisitedAt": null, "opens": null, "deletedAt": null,
        }),
    );
    for link in thread["pullRequests"].as_array_mut().into_iter().flatten() {
        if let Some(link) = link.as_object_mut() {
            for name in ["watch", "endedWatch", "reviewTarget"] {
                link.shift_remove(name);
            }
        }
    }
    let mut context = transfer("fork", source, target, &now);
    let instance = run.as_ref().map_or(
        &from["providerInstanceId"],
        |run| &run["providerInstanceId"],
    );
    merge(
        &mut context,
        &json!({ "sourcePoint": point_of(tx, source, run.as_ref())?, "sourceProviderInstanceId": instance }),
    );
    let meta = json!({ "providerInstanceId": thread["providerInstanceId"] });
    let told = json!({ "providerInstanceId": instance });
    Ok(Ok((
        vec![
            Event::new("thread.created", thread, meta),
            Event::new("context-transfer.created", context, told),
        ],
        Vec::new(),
    )))
}

pub fn merge_back(tx: &Transaction, command: &Value) -> Result<Decided, Failure> {
    let (source, target) = (
        text(command, "sourceThreadId"),
        text(command, "targetThreadId"),
    );
    let (Some(from), Some(to)) = (
        get(tx, Table::Threads, source)?,
        get(tx, Table::Threads, target)?,
    ) else {
        return Ok(Err(format!(
            "No orchestration projection exists for thread {source}."
        )));
    };
    if from["lineage"]["relationshipToParent"] != "fork"
        || from["lineage"]["parentThreadId"] != target
    {
        return Ok(Err(format!("Thread {source} is not a fork of {target}.")));
    }
    if !from["deletedAt"].is_null() {
        return Ok(Err(format!("Thread {source} was deleted.")));
    }
    if !to["deletedAt"].is_null() || !to["archivedAt"].is_null() {
        return Ok(Err(format!("Thread {target} is archived or deleted.")));
    }
    let busy = "AND status IN ('preparing', 'starting', 'running', 'waiting', 'queued') LIMIT 1";
    if !list(tx, Table::Runs, target, busy)?.is_empty() {
        return Ok(Err("Finish or stop the target thread's active work and clear its queue before merging back.".into()));
    }
    let open = pending(tx, target)?;
    if open
        .iter()
        .any(|open| open["type"] == "merge_back" && open["sourceThreadId"] != source)
    {
        return Ok(Err(format!(
            "Thread {target} already has pending context from another side chat or fork. Send a message there first."
        )));
    }
    let Some(run) = source_run(tx, source, &command["sourcePoint"])? else {
        return Ok(Err(format!(
            "No stable source run was found for merge-back source {}.",
            text(&command["sourcePoint"], "type")
        )));
    };
    if run["status"] != "completed" && run["status"] != "waiting" {
        return Ok(Err(format!(
            "Merge-back source run {} is {}; only provider-finished runs are supported.",
            text(&run, "id"),
            text(&run, "status")
        )));
    }
    let now = command["createdAt"]
        .as_str()
        .map_or_else(time::now, str::to_owned);
    let instance = &run["providerInstanceId"];
    let meta = json!({ "providerInstanceId": instance });
    let mut events = Vec::new();
    for mut old in open.into_iter().filter(|open| open["type"] == "merge_back") {
        merge(
            &mut old,
            &json!({ "status": "superseded", "updatedAt": now }),
        );
        events.push(Event::new("context-transfer.updated", old, meta.clone()));
    }
    let base: Option<String> = tx
        .query_row(
            "SELECT json_extract(payload_json, '$.sourcePoint') FROM orchestration_v2_projection_context_transfers
             WHERE type = 'fork' AND source_thread_id = ?1 AND target_thread_id = ?2 ORDER BY rowid DESC LIMIT 1",
            [target, source],
            |row| row.get(0),
        )
        .optional()?;
    let Some(base) = base else {
        return Ok(Err(format!(
            "No fork transfer exists between {target} and {source}."
        )));
    };
    let mut context = transfer("merge_back", source, target, &now);
    merge(
        &mut context,
        &json!({
            "sourcePoint": point_of(tx, source, Some(&run))?, "basePoint": serde_json::from_str::<Value>(&base)?,
            "sourceProviderInstanceId": instance, "targetProviderInstanceId": to["modelSelection"]["instanceId"],
        }),
    );
    events.push(Event::new("context-transfer.created", context, meta));
    Ok(Ok((events, Vec::new())))
}

/// What waits to be told to the agent of a thread with its next message.
pub fn pending(tx: &Connection, thread: &str) -> Result<Vec<Value>, Failure> {
    let mut statement = tx.prepare_cached(
        "SELECT payload_json FROM orchestration_v2_projection_context_transfers
         WHERE target_thread_id = ?1 AND status = 'pending' ORDER BY rowid",
    )?;
    let rows = statement.query_map([thread], |row| row.get::<_, String>(0))?;
    rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
}

/// The agent has it now.
pub fn told(
    tx: &Connection,
    thread: &str,
    run: &str,
    instance: &str,
) -> Result<Vec<Event>, Failure> {
    let now = time::now();
    let open = pending(tx, thread)?.into_iter().map(|mut open| {
        let from = text(&open, "sourceProviderInstanceId").to_owned();
        let handoff = format!(
            "context-handoff:thread:{thread}:from-provider-instance:{from}:to-provider-instance:{instance}:{}",
            time::uuid()
        );
        merge(
            &mut open,
            &json!({
                "targetProviderInstanceId": instance, "targetRunId": run, "status": "resolved_portable",
                "resolution": { "strategy": "portable_context", "contextHandoffId": handoff },
                "error": null, "updatedAt": now, "consumedAt": now,
            }),
        );
        Event::new("context-transfer.updated", open, json!({ "providerInstanceId": instance, "runId": run }))
    });
    Ok(open.collect())
}

/// Whether a thread that still exists shows the runs of this one, also through a deleted fork
/// between them.
pub fn has_live_forks(tx: &Connection, thread: &str) -> Result<bool, Failure> {
    Ok(tx.query_row(
        "WITH RECURSIVE
           forks(id, source, deleted) AS MATERIALIZED (
             SELECT thread_id, json_extract(payload_json, '$.forkedFrom.threadId'), deleted_at IS NOT NULL
             FROM orchestration_v2_projection_threads
             WHERE json_extract(payload_json, '$.forkedFrom.threadId') IS NOT NULL
               AND json_extract(payload_json, '$.lineage.sideChat') IS NOT 1),
           showing(id, deleted) AS (
             SELECT id, deleted FROM forks WHERE source = ?1
             UNION SELECT forks.id, forks.deleted FROM forks JOIN showing ON forks.source = showing.id)
         SELECT EXISTS (SELECT 1 FROM showing WHERE NOT deleted)",
        [thread],
        |row| row.get(0),
    )?)
}

/// The threads in which this one was forked from, when they are deleted and no fork needs them.
pub fn left_behind(tx: &Connection, thread: &str) -> Result<Option<String>, Failure> {
    let source = get(tx, Table::Threads, thread)?
        .and_then(|thread| thread["forkedFrom"]["threadId"].as_str().map(str::to_owned));
    let Some(source) = source else {
        return Ok(None);
    };
    let deleted =
        get(tx, Table::Threads, &source)?.is_some_and(|source| !source["deletedAt"].is_null());
    Ok((deleted && !has_live_forks(tx, &source)?).then_some(source))
}

/// Stores a fork or the way back, as the other commands are stored.
pub fn run(tx: &Transaction, command: &Value) -> Result<Result<(i64, Vec<Then>), String>, Failure> {
    let (id, kind) = (text(command, "commandId"), text(command, "type"));
    let target = text(command, "targetThreadId");
    let decided = if kind == "thread.fork" {
        fork(tx, command)?
    } else {
        merge_back(tx, command)?
    };
    Ok(match decided {
        Ok((new, then)) => {
            let sequence = events::append(tx, target, Some(id), new)?;
            events::write_receipt(tx, (id, kind), ("thread", target), Ok(sequence))?;
            Ok((sequence, then))
        }
        Err(message) => {
            events::write_receipt(tx, (id, kind), ("thread", target), Err(&message))?;
            Err(message)
        }
    })
}
