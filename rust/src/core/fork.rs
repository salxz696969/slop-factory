//! A new thread that starts from what was said in another one: a fork, or a side chat beside it.
//! And the way back: what was said in a side chat, told to the thread it came from.
//!
//! The agent copies its own conversation where it can. Where it cannot, the new agent reads what was
//! said and done, as after a change of agent (`handoff`).

use super::commands::Then;
use super::events::{self, Event, Table, get, list};
use super::runs::text;
use super::turn::{ended, merge};
use crate::db::Failure;
use crate::time;
use rusqlite::{Connection, OptionalExtension, Transaction};
use serde_json::{Value, json};

type Decided = Result<(Vec<Event>, Vec<Then>), String>;
/// Who said what.
pub type Said = Vec<(String, String)>;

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

/// How full the memory of the agent was after a run.
fn used_in(tx: &Connection, run: &Value) -> Result<Option<Value>, Failure> {
    let used: Option<Option<String>> = tx
        .query_row(
            "SELECT json_extract(payload_json, '$.tokenUsage') FROM orchestration_v2_projection_provider_turns
             WHERE thread_id = ?1 AND run_attempt_id = ?2 ORDER BY ordinal DESC LIMIT 1",
            [text(run, "threadId"), text(run, "activeAttemptId")],
            |row| row.get(0),
        )
        .optional()?;
    Ok(used
        .flatten()
        .map(|used| serde_json::from_str(&used))
        .transpose()?)
}

/// The conversation that the agent of a new fork can copy by itself.
#[derive(Clone, Debug)]
pub struct Copy {
    /// Its name for the agent.
    pub native: String,
    /// The last turn that belongs to the copy, when it is known.
    pub until: Option<String>,
    /// Where the record of the new conversation says it comes from.
    pub from: Value,
}

/// What the first run of a fork can take over from its source, as `decideForkExecution` has it: with
/// the same account, and only from a turn that ended well.
pub fn to_copy(tx: &Connection, run: &Value) -> Result<Option<Copy>, Failure> {
    let open = pending(tx, text(run, "threadId"))?;
    let Some(open) = open.iter().find(|open| open["type"] == "fork") else {
        return Ok(None);
    };
    let Some(source) = get(tx, Table::Runs, text(&open["sourcePoint"], "runId"))? else {
        return Ok(None);
    };
    let known = get(
        tx,
        Table::ProviderThreads,
        text(&source, "providerThreadId"),
    )?;
    let Some(known) = known.filter(|known| {
        known["nativeThreadRef"]["strength"] == "strong"
            && known["providerInstanceId"] == run["providerInstanceId"]
            && matches!(text(&source, "status"), "completed" | "waiting")
    }) else {
        return Ok(None);
    };
    let turn: Option<(String, Option<String>, bool)> = tx
        .query_row(
            "SELECT provider_turn_id, json_extract(payload_json, '$.nativeTurnRef.nativeId'),
               NOT EXISTS (SELECT 1 FROM orchestration_v2_projection_provider_turns later
                 WHERE later.provider_thread_id = turn.provider_thread_id AND later.ordinal > turn.ordinal)
             FROM orchestration_v2_projection_provider_turns turn
             WHERE thread_id = ?1 AND run_attempt_id = ?2 ORDER BY ordinal DESC LIMIT 1",
            [text(&source, "threadId"), text(&source, "activeAttemptId")],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let mut from = json!({ "providerThreadId": known["id"] });
    let mut until = None;
    if let Some((id, native, is_last)) = turn {
        from["providerTurnId"] = json!(id);
        // Claude did not name every turn. The end of its conversation is one only for the last turn.
        until = native.filter(|native| !native.starts_with("turn:"));
        if until.is_none() {
            if !is_last {
                return Ok(None);
            }
            let head = &known["nativeConversationHeadRef"]["nativeId"];
            until = head.as_str().map(str::to_owned);
        }
    }
    Ok(Some(Copy {
        native: text(&known["nativeThreadRef"], "nativeId").to_owned(),
        until,
        from,
    }))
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
    if let Some(run) = &run {
        let known = get(tx, Table::ProviderThreads, text(run, "providerThreadId"))?;
        if known.is_none_or(|known| known["nativeThreadRef"]["strength"] != "strong") {
            context["error"] =
                json!("Source provider thread does not expose a strong native thread ref.");
        } else if matches!(text(run, "status"), "completed" | "waiting")
            && let Some(used) = used_in(tx, run)?
        {
            context["sourceTokenUsage"] = used;
        }
    }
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

/// What was said in the threads that a fork comes from, up to where it begins, oldest first, and the
/// title of the first of them. `None` for a thread that is no fork.
pub fn said_before(tx: &Connection, thread: &Value) -> Result<Option<(String, Said)>, Failure> {
    let mut out: Option<(String, Said)> = None;
    let mut current = thread.clone();
    let mut seen = vec![text(thread, "id").to_owned()];
    while current["lineage"]["sideChat"] != true
        && let Some(source) = current["forkedFrom"]["threadId"]
            .as_str()
            .map(str::to_owned)
        && !seen.contains(&source)
    {
        let Some(known) = get(tx, Table::Threads, &source)? else {
            break;
        };
        let mut find = tx.prepare_cached(
            "SELECT m.role, json_extract(m.payload_json, '$.text')
             FROM orchestration_v2_projection_threads f
             JOIN json_each(f.fork_run_ids_json) taken
             JOIN orchestration_v2_projection_messages m ON m.run_id = taken.value
             WHERE f.thread_id = ?1 AND m.thread_id = ?2 AND m.role IN ('user', 'assistant')
               AND m.streaming = 0 AND json_extract(m.payload_json, '$.notification') IS NULL
             ORDER BY m.created_at, m.rowid",
        )?;
        let mut said = find
            .query_map([text(&current, "id"), &source], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect::<Result<Said, _>>()?;
        let title = text(&known, "title").to_owned();
        out = Some(match out {
            Some((title, later)) => {
                said.extend(later);
                (title, said)
            }
            None => (title, said),
        });
        seen.push(source);
        current = known;
    }
    Ok(out.filter(|(_, said)| said.iter().any(|(_, text)| !text.trim().is_empty())))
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

/// The agent has it now. `copied` is the name of the conversation that it copied by itself, and
/// `handoff` the record of what it was told instead.
pub fn told(
    tx: &Connection,
    thread: &str,
    run: &str,
    instance: &str,
    copied: Option<&Value>,
    handoff: Option<&str>,
) -> Result<Vec<Event>, Failure> {
    let now = time::now();
    let mut open = pending(tx, thread)?;
    if open.is_empty() && copied.is_none() {
        // Claude says only after it began that it could not copy the conversation.
        let failed = "SELECT payload_json FROM orchestration_v2_projection_context_transfers
             WHERE target_thread_id = ?1 AND type = 'fork'
               AND json_extract(payload_json, '$.targetRunId') = ?2
               AND json_extract(payload_json, '$.resolution.strategy') = 'native_fork'";
        let failed = tx
            .prepare_cached(failed)?
            .query_row([thread, run], |row| row.get::<_, String>(0))
            .optional()?;
        if let Some(failed) = failed {
            open.push(serde_json::from_str(&failed)?);
        }
    }
    let open = open.into_iter().map(|mut open| {
        let copied = copied.filter(|_| open["type"] == "fork");
        let mut resolution = json!({ "contextHandoffId": handoff.map_or_else(
            || {
                let from = text(&open, "sourceProviderInstanceId");
                format!(
                    "context-handoff:thread:{thread}:from-provider-instance:{from}:to-provider-instance:{instance}:{}",
                    time::uuid()
                )
            },
            str::to_owned,
        ) });
        let (status, strategy, consumed) = match copied {
            Some(copied) => {
                resolution = json!({ "providerThreadRef": copied });
                ("consumed", "native_fork", json!(now))
            }
            None if open["type"] == "fork" => {
                ("resolved_portable", "portable_context", Value::Null)
            }
            None => ("consumed", "fork_delta_context", json!(now)),
        };
        resolution["strategy"] = json!(strategy);
        merge(
            &mut open,
            &json!({
                "targetProviderInstanceId": instance, "targetRunId": run, "status": status,
                "resolution": resolution, "error": null, "updatedAt": now, "consumedAt": consumed,
            }),
        );
        Event::new("context-transfer.updated", open, json!({ "providerInstanceId": instance, "runId": run }))
    });
    Ok(open.collect())
}

/// The line in the thread when the agent could not copy its conversation.
pub fn not_copied(plan: &super::runs::Plan, from: &str) -> Event {
    let (turn, now) = (&plan.turn, time::now());
    let why = if turn.driver == "codex" {
        format!("Failed to fork codex provider thread {from}.")
    } else {
        "Claude Agent SDK query failed.".to_owned()
    };
    Event::new(
        "turn-item.updated",
        json!({
            "id": super::ids::signal(&turn.run, "native-fork-fallback"),
            "threadId": turn.thread, "runId": turn.run, "nodeId": turn.node,
            "providerThreadId": turn.provider_thread, "providerTurnId": null, "nativeItemRef": null,
            "parentItemId": null, "ordinal": 0, "status": "completed", "title": "Native fork failed",
            "startedAt": now, "completedAt": now, "updatedAt": now, "type": "system_notice",
            "message": format!("Could not fork the source conversation natively ({why}). Started a fresh session with its history."),
        }),
        turn.meta(&turn.node),
    )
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
