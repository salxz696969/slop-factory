//! What the app asks for. A command reads the thread, decides, and stores events and its receipt
//! in one transaction. The rules and texts are those of `Orchestrator.ts`.

use super::accounts::Account;
use super::events::{self, Event, Receipt, Table, get, get_of, leave_work, list};
use super::runs::{self, text};
use super::turn::merge;
use super::{Core, fork, ids, prompt, rewind, titles};
use crate::App;
use crate::db::Failure;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::{defect, failed};
use crate::time;
use rusqlite::Transaction;
use serde_json::{Value, json};

/// What must happen outside the database once a command is stored.
pub enum Then {
    Start(String),
    Steer {
        run: String,
        message: Value,
    },
    /// The agent reads at once what waits for its next step.
    ReadNow,
    /// Drops a steer the agent has not read. `message` is the id of that message.
    Withdraw {
        message: String,
    },
    Stop {
        run: String,
    },
    Answer {
        request: String,
        answer: Value,
    },
    /// Ends the agent of the thread. Its records say so afterwards.
    Close,
    Next,
    /// Makes the title that the command with this id asked for.
    Title(String),
    /// Tells the agent that the thread has another name.
    Renamed(String),
    CloseTerminals,
    /// Ends every terminal of the thread, busy or not, and forgets what they printed.
    DeleteTerminals,
    /// Goes back to an earlier point, as the command with this id asked.
    Rewind(String),
    Purge,
}

/// `Err` is a refusal with the text for the person.
type Decision = Result<Vec<Then>, String>;

struct Deciding<'a> {
    tx: &'a Transaction<'a>,
    id: &'a str,
    command: &'a Value,
    accounts: &'a [Account],
    thread: Value,
    now: String,
    events: Vec<Event>,
}

pub fn register(registry: &mut Registry) {
    registry.lasting(
        "orchestration.dispatchCommand",
        "orchestration:operate",
        |call| async move { dispatch(call).await },
    );
    registry.lasting(
        "orchestration.forceStopThread",
        "orchestration:operate",
        |call| async move { force_stop(call).await },
    );
}

/// Ends the agent at once, but only while the run that the person saw is still the last one.
async fn force_stop(call: Call) -> Outcome {
    let (app, thread) = (call.app.clone(), call.text("threadId"));
    let slot = app.shared::<Core>().slot(&thread);
    // Held from the look to the end, so no newer run can begin in between.
    let mut agent = slot.lock().await;
    let id = thread.clone();
    let target = app
        .db
        .read(move |tx| {
            let rest = "AND status <> 'queued' ORDER BY ordinal DESC";
            let runs = list(tx, Table::Runs, &id, rest)?;
            let active = runs.iter().find(|run| runs::is_active(run));
            Ok(active.or(runs.first()).cloned())
        })
        .await?;
    let target_id = target.as_ref().map(|run| text(run, "id"));
    if let Some(wanted) = call.payload["runId"].as_str()
        && target_id != Some(wanted)
    {
        return Ok(Err(failed(json!({
            "_tag": "OrchestrationV2ForceStopThreadError", "threadId": thread, "reason": "superseded",
        }))));
    }
    if let Some(agent) = agent.take() {
        agent.close().await;
    }
    closed(&app, &thread).await;
    drop(agent);
    if let Some(run) = target_id {
        super::recovery::end_run(&app, &thread, run, "interrupted").await?;
    }
    Ok(Ok("null".to_owned()))
}

fn refused(command: &Value, message: &str) -> Value {
    failed(json!({
        "_tag": "OrchestrationV2DispatchCommandError",
        "commandId": command["commandId"],
        "commandType": command["type"],
        "message": message,
        "detail": message,
    }))
}

async fn dispatch(call: Call) -> Outcome {
    let (app, mut command) = (call.app, call.payload);
    let (thread, id, kind) = (
        // A fork belongs to the thread that it makes.
        command["threadId"]
            .as_str()
            .or(command["targetThreadId"].as_str())
            .unwrap_or_default()
            .to_owned(),
        text(&command, "commandId").to_owned(),
        text(&command, "type").to_owned(),
    );
    if thread.is_empty() || id.is_empty() || !KNOWN.contains(&kind.as_str()) {
        return Ok(Err(defect(&format!(
            "The Rust server does not do this yet: {kind}."
        ))));
    }
    // Attachments are copied before the transaction, and given back when the command is refused or
    // was stored before.
    let asked = id.clone();
    let known = app
        .db
        .read(move |tx| Ok(events::receipt(tx, &asked)?.is_some()))
        .await?;
    let files = if known {
        Vec::new()
    } else {
        match claim_files(&app, &thread, &mut command).await? {
            Ok(files) => files,
            Err(message) => return Ok(Err(refused(&command, &message))),
        }
    };
    let asked = command.clone();
    let accounts = super::accounts::all(&app.settings.get());
    let result = app
        .db
        .write(move |tx| {
            let again = events::receipt(tx, text(&asked, "commandId"))?.is_some();
            let stored = run_command(tx, &asked, &accounts)?;
            let beside = match &stored {
                Ok(_) => side_chats(tx, &asked, &accounts)?,
                Err(_) => Vec::new(),
            };
            Ok(stored.map(|(sequence, then)| (sequence, then, beside, again)))
        })
        .await?;
    match result {
        Ok((sequence, then, beside, again)) => {
            if again {
                crate::attachments::release(&files);
            }
            if let Err(message) = carry_out(&app, &thread, then).await {
                return Ok(Err(refused(&command, &message)));
            }
            for (thread, then) in beside {
                let _ = carry_out(&app, &thread, then).await;
            }
            Ok(Ok(json!({ "sequence": sequence }).to_string()))
        }
        Err(message) => {
            crate::attachments::release(&files);
            Ok(Err(refused(&command, &message)))
        }
    }
}

/// Gives the uploads that a command names to its thread, and puts their new names in the command.
async fn claim_files(
    app: &App,
    thread: &str,
    command: &mut Value,
) -> Result<Result<Vec<std::path::PathBuf>, String>, Failure> {
    // An answer has its files by question.
    let questions = command["attachmentsByQuestionId"].as_object().cloned();
    let before: Vec<Value> = match &questions {
        Some(questions) => questions
            .values()
            .filter_map(Value::as_array)
            .flatten()
            .cloned()
            .collect(),
        None => command["attachments"]
            .as_array()
            .cloned()
            .unwrap_or_default(),
    };
    if before.is_empty() {
        return Ok(Ok(Vec::new()));
    }
    let (folder, owner, asked) = (
        app.identity.data_dir.clone(),
        thread.to_owned(),
        before.clone(),
    );
    let claimed =
        tokio::task::spawn_blocking(move || crate::attachments::claim(&folder, &owner, &asked))
            .await?;
    let claimed = match claimed {
        Ok(claimed) => claimed,
        Err(message) => return Ok(Err(message)),
    };
    let Some(questions) = questions else {
        crate::attachments::follow_ids(command, &before, &claimed.attachments);
        command["attachments"] = claimed.attachments.into();
        return Ok(Ok(claimed.files));
    };
    let mut rest = claimed.attachments.into_iter();
    let given: serde_json::Map<String, Value> = questions
        .into_iter()
        .map(|(question, files)| {
            let count = files.as_array().map_or(0, Vec::len);
            (question, rest.by_ref().take(count).collect())
        })
        .collect();
    let request = text(command, "requestId").to_owned();
    let request = app
        .db
        .read(move |tx| get(tx, Table::Requests, &request))
        .await?;
    // Only a waiting agent reads its answer as text. A message carries the files itself.
    let by_message = request.is_some_and(|it| it["responseCapability"]["type"] == "message");
    if !by_message {
        match prompt::answers_with_files(&app.identity.data_dir, &command["answers"], &given) {
            Ok(answers) => command["answers"] = answers,
            Err(message) => {
                crate::attachments::release(&claimed.files);
                return Ok(Err(message));
            }
        }
    }
    command["attachmentsByQuestionId"] = given.into();
    Ok(Ok(claimed.files))
}

/// Side chats are deleted, archived and brought back with the thread they stand beside.
fn side_chats(
    tx: &Transaction,
    command: &Value,
    accounts: &[Account],
) -> Result<Vec<(String, Vec<Then>)>, Failure> {
    let kind = text(command, "type");
    let state = match kind {
        "thread.delete" => "deleted_at IS NULL",
        "thread.archive" => "deleted_at IS NULL AND archived_at IS NULL",
        "thread.unarchive" => "deleted_at IS NULL AND archived_at IS NOT NULL",
        _ => return Ok(Vec::new()),
    };
    let mut statement = tx.prepare(&format!(
        "SELECT thread_id FROM orchestration_v2_projection_threads WHERE {state}
           AND json_extract(payload_json, '$.lineage.sideChat') = 1
           AND json_extract(payload_json, '$.lineage.parentThreadId') = ?1"
    ))?;
    let beside = statement
        .query_map([text(command, "threadId")], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    let mut out = Vec::new();
    for thread in beside {
        let id = format!("{}:side-chat:{thread}", text(command, "commandId"));
        let command = json!({ "type": kind, "commandId": id, "threadId": thread });
        if let Ok((_, then)) = run_command(tx, &command, accounts)? {
            out.push((thread, then));
        }
    }
    Ok(out)
}

type Stored = Result<(i64, Vec<Then>), String>;

/// Decides one command and stores what follows. A command that was stored before gives the same
/// answer again and does nothing.
pub fn run_command(
    tx: &Transaction,
    command: &Value,
    accounts: &[Account],
) -> Result<Stored, Failure> {
    let (id, kind) = (text(command, "commandId"), text(command, "type"));
    let thread_id = text(command, "threadId");
    match events::receipt(tx, id)? {
        Some(Receipt::Accepted(sequence)) => return Ok(Ok((sequence, Vec::new()))),
        Some(Receipt::Rejected(message)) => return Ok(Err(message)),
        None => {}
    }
    if matches!(kind, "thread.fork" | "thread.merge_back") {
        return fork::run(tx, command);
    }
    let Some(thread) = get(tx, Table::Threads, thread_id)? else {
        return Ok(Err(format!(
            "No orchestration projection exists for thread {thread_id}."
        )));
    };
    let mut deciding = Deciding {
        tx,
        id,
        command,
        accounts,
        thread,
        now: time::now(),
        events: Vec::new(),
    };
    let decision = deciding.decide(kind)?;
    let of = ("thread", thread_id);
    Ok(match decision {
        Ok(then) => {
            let sequence = events::append(tx, thread_id, Some(id), deciding.events)?;
            events::write_receipt(tx, (id, kind), of, Ok(sequence))?;
            let sequence = match sequence {
                0 => crate::thread::snapshot_sequence(tx)?,
                sequence => sequence,
            };
            Ok((sequence, then))
        }
        Err(message) => {
            events::write_receipt(tx, (id, kind), of, Err(&message))?;
            Err(message)
        }
    })
}

/// Does what a stored command leads to. `Err` is the text for the person.
pub async fn carry_out(app: &App, thread: &str, then: Vec<Then>) -> Result<(), String> {
    for then in then {
        match then {
            Then::Start(run) => runs::start(app, thread, &run),
            Then::Next => {
                if let Err(error) = runs::next(app, thread).await {
                    eprintln!("the next message could not start: {error}");
                }
            }
            Then::Title(command) => titles::make(app, thread, &command),
            Then::Renamed(title) => {
                let (app, thread) = (app.clone(), thread.to_owned());
                tokio::spawn(async move { tell_title(&app, &thread, &title).await });
            }
            Then::Close => {
                let (app, thread) = (app.clone(), thread.to_owned());
                tokio::spawn(async move { close_agent(&app, &thread).await });
            }
            Then::Purge => {
                let (app, thread) = (app.clone(), thread.to_owned());
                tokio::spawn(async move {
                    close_agent(&app, &thread).await;
                    app.shared::<Core>().forget(&thread);
                    let id = thread.clone();
                    if let Err(error) = app.db.write(move |tx| purge_unless_shown(tx, &id)).await {
                        eprintln!("a deleted thread could not be emptied: {error}");
                    }
                });
            }
            Then::CloseTerminals => {
                let terminals = app.shared::<crate::terminal::Terminals>();
                let thread = thread.to_owned();
                tokio::task::spawn_blocking(move || terminals.close_on_settle(&thread));
            }
            Then::Rewind(request) => rewind::carry_out(app, thread, &request),
            Then::DeleteTerminals => {
                app.shared::<crate::previews::Tabs>().close_thread(thread);
                let terminals = app.shared::<crate::terminal::Terminals>();
                let thread = thread.to_owned();
                tokio::task::spawn_blocking(move || terminals.close_for_good(&thread));
            }
            Then::Steer { run, message } => {
                let (app, thread) = (app.clone(), thread.to_owned());
                tokio::spawn(async move {
                    if let Err(error) = steer(&app, &thread, &run, &message).await {
                        eprintln!("a message could not reach a running agent: {error}");
                    }
                });
            }
            Then::ReadNow => {
                let (app, thread) = (app.clone(), thread.to_owned());
                tokio::spawn(async move {
                    let slot = app.shared::<Core>().slot(&thread);
                    let agent = slot.lock().await.clone();
                    if let Some(agent) = agent {
                        agent.read_now().await;
                    }
                });
            }
            Then::Withdraw { message } => withdraw_steer(app, thread, &message).await?,
            Then::Stop { run } => {
                let (app, thread) = (app.clone(), thread.to_owned());
                tokio::spawn(async move { stop(&app, &thread, &run).await });
            }
            Then::Answer { request, answer } => {
                let (app, thread) = (app.clone(), thread.to_owned());
                tokio::spawn(async move {
                    let slot = app.shared::<Core>().slot(&thread);
                    let agent = slot.lock().await.clone();
                    let told = match agent {
                        Some(agent) => agent.answer(&request, &answer).await,
                        None => false,
                    };
                    if !told && let Err(error) = answer_lost(&app, &thread, &request).await {
                        eprintln!("a lost answer could not be stored: {error}");
                    }
                });
            }
        }
    }
    Ok(())
}

/// The answer is stored already, so the thread says that the agent may not have it.
async fn answer_lost(app: &App, thread: &str, request: &str) -> Result<(), Failure> {
    let (thread, request) = (thread.to_owned(), request.to_owned());
    app.db
        .write(move |tx| {
            let Some(known) = get_of(tx, Table::Requests, &thread, &request)? else {
                return Ok(());
            };
            let node = get_of(tx, Table::Nodes, &thread, text(&known, "nodeId"))?;
            let Some(node) = node else { return Ok(()) };
            let now = time::now();
            let item = json!({
                "id": format!("turn-item:runtime-request-delivery-failure:{request}"),
                "threadId": thread, "runId": node["runId"], "nodeId": node["id"],
                "providerThreadId": node["providerThreadId"], "providerTurnId": node["providerTurnId"],
                "nativeItemRef": null, "parentItemId": null, "ordinal": 0, "status": "failed",
                "title": "Answer delivery not confirmed", "startedAt": now, "completedAt": now,
                "updatedAt": now, "type": "error",
                "failure": super::turn::failure("transport_error", None, "Slop Factory could not confirm that your answer reached the agent. If the run stays stuck, stop it and try again."),
            });
            let meta = json!({ "runId": node["runId"], "nodeId": node["id"] });
            let event = Event::new("turn-item.updated", item, meta);
            events::append(tx, &thread, None, vec![event]).map(|_| ())
        })
        .await
}

/// The agent's own list of conversations shows the same name.
pub async fn tell_title(app: &App, thread: &str, title: &str) {
    let slot = app.shared::<Core>().slot(thread);
    let agent = slot.lock().await.clone();
    if let Some(agent) = agent {
        agent.rename(title).await;
    }
}

async fn steer(app: &App, thread: &str, run: &str, message: &Value) -> Result<(), Failure> {
    let slot = app.shared::<Core>().slot(thread);
    let agent = slot.lock().await.clone();
    if let Some(agent) = agent
        && agent.steer(app, message).await?
    {
        return Ok(());
    }
    // The turn ended just before, or it is being stopped. While the run is still open, its end
    // takes care of the messages that were not read.
    let (id, run) = (thread.to_owned(), run.to_owned());
    app.db
        .write(
            move |tx| match get(tx, Table::Runs, &run)?.filter(|run| !runs::is_active(run)) {
                Some(run) => super::recovery::place_unread(tx, &id, &run),
                None => Ok(()),
            },
        )
        .await?;
    runs::next(app, thread).await
}

/// Hands over the messages that a person sent while the run was still starting.
pub async fn hand_over_parked(app: &App, thread: &str, run: &str) -> Result<(), Failure> {
    let (id, target) = (thread.to_owned(), run.to_owned());
    let accounts = super::accounts::all(&app.settings.get());
    let then = app
        .db
        .write(move |tx| {
            let mut then = Vec::new();
            let mut parked = list(tx, Table::Runs, &id, "AND status = 'queued'")?;
            parked.retain(|run| run["steerWhenReadyRunId"] == target.as_str());
            parked.sort_by_key(|run| run["queuePosition"].as_i64());
            for run in parked {
                let run = text(&run, "id");
                let command = json!({
                    "type": "queued-message.promote-to-steer", "threadId": id, "queuedRunId": run,
                    "targetRunId": target, "commandId": format!("command:deferred-steer:{run}:{target}"),
                });
                if let Ok((_, more)) = run_command(tx, &command, &accounts)? {
                    then.extend(more);
                }
            }
            Ok(then)
        })
        .await?;
    let _ = carry_out(app, thread, then).await;
    Ok(())
}

/// Drops a steer the agent has not read, and hides it only after the agent confirms.
async fn withdraw_steer(app: &App, thread: &str, message: &str) -> Result<(), String> {
    let slot = app.shared::<Core>().slot(thread);
    let agent = slot.lock().await.clone();
    // No agent means the steer was never handed over. The row stays pending until the mark below.
    if let Some(agent) = agent {
        match agent.withdraw(app, message).await {
            Ok(true) => {}
            Ok(false) => return Err("The agent already read it.".to_owned()),
            Err(error) => return Err(crate::db::reason(&error)),
        }
    }
    let (thread, message) = (thread.to_owned(), message.to_owned());
    app.db
        .write(move |tx| mark_withdrawn(tx, &thread, &message))
        .await
        .map_err(|error| crate::db::reason(&error))
}

fn mark_withdrawn(tx: &Transaction, thread: &str, message: &str) -> Result<(), Failure> {
    let Some(mut row) = get(tx, Table::Items, &ids::message_item(message))? else {
        return Ok(());
    };
    let intent = row["inputIntent"].as_str().unwrap_or_default();
    let unread =
        row["status"] == "pending" && matches!(intent, "steer" | "promoted_queued_to_steer");
    if row["threadId"] != thread || !unread {
        return Err("The agent already read it.".into());
    }
    let now = time::now();
    merge(
        &mut row,
        &json!({ "status": "withdrawn", "completedAt": now, "updatedAt": now }),
    );
    let meta = json!({
        "providerInstanceId": row["providerInstanceId"],
        "runId": row["runId"],
        "nodeId": row["nodeId"],
    });
    events::append(
        tx,
        thread,
        None,
        vec![Event::new("turn-item.updated", row, meta)],
    )
    .map(|_| ())
}

async fn stop(app: &App, thread: &str, run: &str) {
    let slot = app.shared::<Core>().slot(thread);
    // Held until the agent stopped, so that no newer run begins and is stopped instead.
    let agent = slot.lock().await;
    let id = run.to_owned();
    let open = app
        .db
        .read(move |tx| Ok(get(tx, Table::Runs, &id)?.is_some_and(|run| runs::is_active(&run))))
        .await;
    if matches!(open, Ok(false)) {
        return;
    }
    // One that did not confirm it may still work, and the thread must not say otherwise. Its end
    // closes the run, or the person ends it with "Force stop".
    let stopped = match agent.as_ref() {
        Some(agent) => agent.stop(app).await,
        None => true,
    };
    drop(agent);
    if stopped && let Err(error) = super::recovery::end_run(app, thread, run, "interrupted").await {
        eprintln!("a stopped run could not be closed: {error}");
    }
    // What it had left running ended with it.
    if stopped {
        let id = thread.to_owned();
        let emptied = app.db.write(move |tx| {
            let events = super::background::left_nothing(tx, &id)?;
            events::append(tx, &id, None, events).map(|_| ())
        });
        if let Err(error) = emptied.await {
            eprintln!("the end of background work could not be stored: {error}");
        }
    }
}

/// Stops what a thread is doing and ends its agent, because its account changes.
pub async fn leave(app: &App, thread: &str) {
    let id = thread.to_owned();
    let busy = "AND status IN ('starting', 'running', 'waiting')";
    let runs = app
        .db
        .read(move |tx| list(tx, Table::Runs, &id, busy))
        .await
        .unwrap_or_default();
    for run in runs {
        stop(app, thread, text(&run, "id")).await;
    }
    close_agent(app, thread).await;
}

/// Ends the agent of a thread and says so in the thread.
async fn close_agent(app: &App, thread: &str) {
    let slot = app.shared::<Core>().slot(thread);
    // Held until it is written down, so a new agent cannot start in between.
    let mut agent = slot.lock().await;
    if let Some(agent) = agent.take() {
        agent.close().await;
    }
    closed(app, thread).await;
}

/// Writes down that a thread has no agent any more.
pub async fn closed(app: &App, thread: &str) {
    let id = thread.to_owned();
    let stored = app
        .db
        .write(move |tx| {
            let mut events = Vec::new();
            let mut statement = tx.prepare(
                "SELECT s.payload_json FROM orchestration_v2_projection_provider_sessions s
                 WHERE s.thread_id = ?1 AND s.status <> 'stopped'",
            )?;
            let sessions: Vec<String> = statement
                .query_map([&id], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            for session in sessions {
                let mut session: Value = serde_json::from_str(&session)?;
                // The one program of all Codex threads goes on for the others.
                let shared = text(&session, "id").ends_with(":shared");
                let now = time::now();
                let meta = json!({ "driver": session["driver"], "providerInstanceId": session["providerInstanceId"] });
                let detached = json!({ "providerSessionId": session["id"], "detachedAt": now });
                if !shared {
                    merge(&mut session, &json!({ "status": "stopped", "updatedAt": now }));
                    if let Some(session) = session.as_object_mut() {
                        session.remove("startupPhase");
                    }
                    events.push(Event::new("provider-session.updated", session, meta.clone()));
                }
                events.push(Event::new("provider-session.detached", detached, meta));
            }
            events.extend(super::background::left_nothing(tx, &id)?);
            events::append(tx, &id, None, events).map(|_| ())
        })
        .await;
    if let Err(error) = stored {
        eprintln!("the end of an agent could not be stored: {error}");
    }
}

/// A fork shows what was said in its source, so that stays as long as one is there.
fn purge_unless_shown(tx: &Transaction, thread: &str) -> Result<(), Failure> {
    let mut next = Some(thread.to_owned());
    while let Some(thread) = next {
        if fork::has_live_forks(tx, &thread)? {
            return Ok(());
        }
        next = fork::left_behind(tx, &thread)?;
        purge(tx, &thread)?;
    }
    Ok(())
}

/// Removes what was said in a deleted thread. Its entry stays, without its title.
fn purge(tx: &Transaction, thread: &str) -> Result<(), Failure> {
    for table in [
        "messages",
        "turn_items",
        "nodes",
        "runs",
        "run_attempts",
        "provider_turns",
        "runtime_requests",
        "plans",
        "checkpoints",
        "checkpoint_scopes",
        "subagents",
        "context_handoffs",
    ] {
        tx.execute(
            &format!("DELETE FROM orchestration_v2_projection_{table} WHERE thread_id = ?1"),
            [thread],
        )?;
    }
    tx.execute(
        "DELETE FROM orchestration_v2_turn_item_positions WHERE thread_id = ?1",
        [thread],
    )?;
    tx.execute(
        "DELETE FROM orchestration_events WHERE stream_id = ?1 AND aggregate_kind = 'thread'
           AND event_type NOT IN ('thread.created', 'thread.deleted')",
        [thread],
    )?;
    tx.execute(
        "UPDATE orchestration_events SET payload_json = json_set(payload_json, '$.title', 'Deleted thread')
         WHERE stream_id = ?1 AND aggregate_kind = 'thread'",
        [thread],
    )?;
    if let Some(mut payload) = get(tx, Table::Threads, thread)? {
        merge(
            &mut payload,
            &json!({ "title": "Deleted thread", "updatedAt": time::now() }),
        );
        let meta = json!({ "providerInstanceId": payload["providerInstanceId"] });
        events::append(
            tx,
            thread,
            None,
            vec![Event::new("thread.deleted", payload, meta)],
        )?;
    }
    Ok(())
}

/// A run that does not exist yet.
pub struct NewRun<'a> {
    pub thread: &'a str,
    pub ordinal: i64,
    pub selection: &'a Value,
    pub instance: &'a str,
    pub conversation: &'a str,
    pub message: &'a str,
    pub status: &'a str,
    pub queue_position: Option<i64>,
    pub now: &'a str,
}

impl NewRun<'_> {
    /// Its records, its id and the short name that its other ids share. The run comes first.
    pub fn events(
        &self,
        tx: &Transaction,
        cwd: &str,
    ) -> Result<(Vec<Event>, String, String), Failure> {
        let (id, name) = (ids::run(self.thread, self.ordinal), ids::short());
        let (node, attempt) = (format!("node:run:{name}"), format!("run-attempt:{name}:1"));
        let scope = crate::extra::checkpoints::service::scope_id(self.thread);
        let cwd = if cwd.is_empty() {
            use rusqlite::OptionalExtension;
            tx.query_row(
                "SELECT json_extract(payload_json, '$.cwd')
                 FROM orchestration_v2_projection_checkpoint_scopes WHERE scope_id = ?1",
                [&scope],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten()
        } else {
            Some(cwd.to_owned())
        };
        let meta = json!({ "providerInstanceId": self.instance, "runId": id, "nodeId": node });
        let mut out = vec![
            Event::new(
                "run.created",
                json!({
                    "id": id, "threadId": self.thread, "ordinal": self.ordinal,
                    "providerInstanceId": self.instance, "modelSelection": self.selection,
                    "providerThreadId": self.conversation, "userMessageId": self.message,
                    "rootNodeId": node, "activeAttemptId": attempt, "status": self.status,
                    "queuePosition": self.queue_position, "requestedAt": self.now, "startedAt": null,
                    "completedAt": null, "checkpointId": null, "contextHandoffId": null,
                }),
                meta.clone(),
            ),
            Event::new(
                "run-attempt.created",
                json!({
                    "id": attempt, "runId": id, "attemptOrdinal": 1, "rootNodeId": node,
                    "providerInstanceId": self.instance, "providerThreadId": self.conversation,
                    "providerTurnId": null, "reason": "initial", "status": "pending",
                    "startedAt": null, "completedAt": null,
                }),
                meta.clone(),
            ),
            Event::new(
                "node.updated",
                json!({
                    "id": node, "threadId": self.thread, "runId": id, "parentNodeId": null,
                    "rootNodeId": node, "kind": "root_turn", "status": "pending", "countsForRun": true,
                    "providerThreadId": self.conversation, "providerTurnId": null, "nativeItemRef": null,
                    "runtimeRequestId": null, "checkpointScopeId": scope, "startedAt": null,
                    "completedAt": null,
                }),
                meta.clone(),
            ),
        ];
        if let Some(cwd) = cwd {
            out.push(Event::new(
                "checkpoint-scope.created",
                json!({
                    "id": scope, "threadId": self.thread, "runId": id, "nodeId": node,
                    "parentScopeId": null, "providerThreadId": self.conversation, "kind": "root_run",
                    "cwd": cwd, "ordinalWithinParent": 0, "advancesAppRunCount": true,
                    "createdAt": self.now,
                }),
                meta,
            ));
        }
        Ok((out, id, name))
    }
}

/// The row of a person's message in the timeline.
pub fn message_row(
    message: &Value,
    run: &Value,
    intent: &str,
    status: &str,
    turn: Option<&str>,
) -> Value {
    let now = time::now();
    let mut row = json!({
        "id": ids::message_item(text(message, "id")),
        "threadId": message["threadId"],
        "runId": run["id"],
        "nodeId": run["rootNodeId"],
        "providerThreadId": run["providerThreadId"],
        "providerTurnId": turn,
        "nativeItemRef": null,
        "parentItemId": null,
        "ordinal": 0,
        "status": status,
        "title": null,
        "startedAt": now,
        "completedAt": (status == "completed").then_some(&now),
        "updatedAt": now,
        "type": "user_message",
        "messageId": message["id"],
        "inputIntent": intent,
        "text": message["text"],
        "attachments": message["attachments"],
        "createdBy": message["createdBy"],
        "creationSource": message["creationSource"],
    });
    if let Some(context) = message.get("context") {
        row["context"] = context.clone();
    }
    row
}

/// A new conversation with an agent, before the agent knows about it.
pub fn new_conversation(
    thread: &str,
    instance: &str,
    driver: &str,
    ordinal: i64,
    now: &str,
) -> Value {
    let session = if driver == "codex" {
        format!(
            "provider-session:provider-instance:{}:shared",
            ids::part(instance)
        )
    } else {
        format!(
            "provider-session:provider-instance:{}:thread:{}:{}",
            ids::part(instance),
            ids::part(thread),
            time::uuid()
        )
    };
    json!({
        "id": format!("provider-thread:{}", ids::short()),
        "driver": driver, "providerInstanceId": instance, "providerSessionId": session,
        "appThreadId": thread, "ownerNodeId": null, "nativeThreadRef": null,
        "nativeConversationHeadRef": null, "status": "not_loaded", "firstRunOrdinal": ordinal,
        "lastRunOrdinal": ordinal, "handoffIds": [], "forkedFrom": null,
        "createdAt": now, "updatedAt": now,
    })
}

/// Why a thread cannot go on in another project now.
pub fn cannot_move(tx: &Transaction, command: &Value) -> Result<Result<(), String>, Failure> {
    let id = text(command, "threadId");
    let refuse = |message: &str| Ok(Err(message.to_owned()));
    let known = get(tx, Table::Threads, id)?;
    let Some(thread) =
        known.filter(|known| known["deletedAt"].is_null() && known["archivedAt"].is_null())
    else {
        return refuse("Thread is unavailable.");
    };
    if thread["projectId"] != command["expectedProjectId"]
        || thread["worktreePath"] != command["expectedWorktreePath"]
    {
        return refuse("The thread's workspace changed. Try again.");
    }
    if thread["lineage"]["sideChat"] == true {
        return refuse("Side chats cannot change projects.");
    }
    if thread["lineage"]["relationshipToParent"] == "subagent"
        || matches!(
            text(&thread["handoff"], "state"),
            "pending" | "departing" | "departed"
        )
    {
        return refuse("This thread cannot change workspace.");
    }
    let open = "AND status IN ('queued', 'preparing', 'starting', 'running', 'waiting') LIMIT 1";
    if !list(tx, Table::Runs, id, open)?.is_empty()
        || !list(tx, Table::Requests, id, "AND status = 'pending' LIMIT 1")?.is_empty()
        || rewind::is_pending(tx, id, None)?
    {
        return refuse("Finish or stop the thread's current work before moving it.");
    }
    if !super::recovery::open_captures(tx, Some(id))?.is_empty() {
        return refuse("This thread is still saving a checkpoint. Try again after it finishes.");
    }
    Ok(Ok(()))
}

const KNOWN: [&str; 36] = [
    "checkpoint.rollback",
    "thread.fork",
    "thread.merge_back",
    "thread.user-input.dismiss",
    "thread.stop",
    "thread.archive",
    "thread.unarchive",
    "thread.delete",
    "thread.settle",
    "thread.auto-settle",
    "thread.unsettle",
    "thread.snooze",
    "thread.unsnooze",
    "thread.auto-settle.set",
    "thread.pin",
    "thread.unpin",
    "thread.pin.reorder",
    "thread.active.reorder",
    "thread.visit",
    "thread.mark-unread",
    "thread.metadata.update",
    "thread.runtime-mode.set",
    "thread.interaction-mode.set",
    "thread.model-selection.set",
    "provider-session.detach",
    "message.dispatch",
    "run.interrupt",
    "run.read-now",
    "steer.withdraw",
    "queued-message.promote-to-steer",
    "queue.resume",
    "queued-run.start",
    "queued-run.reorder",
    "queued-run.cancel",
    "queued-run.edit",
    "runtime-request.respond",
];

impl Deciding<'_> {
    fn asked(&self, name: &str) -> &Value {
        &self.command[name]
    }

    fn name(&self) -> String {
        text(&self.thread, "id").to_owned()
    }

    fn is(&self, name: &str) -> bool {
        !self.thread[name].is_null()
    }

    /// An event of the thread itself, with these fields changed. `touch` moves it up in the list.
    fn change(&mut self, kind: &'static str, fields: &Value, touch: bool) {
        merge(&mut self.thread, fields);
        if touch {
            self.thread["updatedAt"] = json!(self.now);
        }
        let meta = json!({ "providerInstanceId": self.thread["providerInstanceId"] });
        self.events
            .push(Event::new(kind, self.thread.clone(), meta));
    }

    fn runs(&self, rest: &str) -> Result<Vec<Value>, Failure> {
        list(self.tx, Table::Runs, text(&self.thread, "id"), rest)
    }

    fn active_run(&self) -> Result<Option<Value>, Failure> {
        Ok(self
            .runs("AND status IN ('preparing', 'starting', 'running', 'waiting') ORDER BY ordinal DESC LIMIT 1")?
            .pop())
    }

    fn queued(&self) -> Result<Vec<Value>, Failure> {
        let mut runs = self.runs("AND status = 'queued'")?;
        runs.sort_by_key(|run| run["queuePosition"].as_i64());
        Ok(runs)
    }

    fn run_event(&mut self, run: Value) {
        let meta = json!({ "providerInstanceId": run["providerInstanceId"], "runId": run["id"], "nodeId": run["rootNodeId"] });
        self.events.push(Event::new("run.updated", run, meta));
    }

    fn close_agent(&mut self, reason: &str, then: &mut Vec<Then>) -> Result<(), Failure> {
        let mut statement = self.tx.prepare_cached(
            "SELECT s.payload_json FROM orchestration_v2_projection_provider_session_bindings b
             JOIN orchestration_v2_projection_provider_sessions s USING (provider_session_id)
             WHERE b.thread_id = ?1",
        )?;
        let sessions: Vec<String> = statement
            .query_map([text(&self.thread, "id")], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for session in &sessions {
            let session: Value = serde_json::from_str(session)?;
            self.events.push(Event::new(
                "provider-session.detached",
                json!({ "providerSessionId": session["id"], "detachedAt": self.now, "reason": reason }),
                json!({ "driver": session["driver"], "providerInstanceId": session["providerInstanceId"] }),
            ));
        }
        if !sessions.is_empty() {
            then.push(Then::Close);
        }
        Ok(())
    }

    fn decide(&mut self, kind: &str) -> Result<Decision, Failure> {
        let id = self.name();
        let mut then = Vec::new();
        if self.is("archivedAt")
            && matches!(
                kind,
                "message.dispatch"
                    | "thread.settle"
                    | "thread.snooze"
                    | "thread.pin"
                    | "queue.resume"
                    | "queued-run.start"
                    | "checkpoint.rollback"
            )
        {
            return Ok(Err(format!("Thread {id} is archived.")));
        }
        if self.is("deletedAt") && kind != "thread.delete" {
            return Ok(Err(format!("Thread {id} is deleted.")));
        }
        let now = json!(self.now);
        match kind {
            "message.dispatch" => return self.message(),
            "checkpoint.rollback" => {
                return Ok(match rewind::decide(self.tx, &self.thread, self.command)? {
                    Ok((mut events, then)) => {
                        self.events.append(&mut events);
                        Ok(then)
                    }
                    Err(message) => Err(message),
                });
            }
            "thread.stop" => return self.stop(None, "Stopped by user", true),
            "run.interrupt" => {
                let run = self.asked("runId").as_str().unwrap_or_default().to_owned();
                let reason = self
                    .asked("reason")
                    .as_str()
                    .unwrap_or("Stopped by user")
                    .to_owned();
                let hold = *self.asked("holdQueue") == true;
                return self.stop(Some(&run), &reason, hold);
            }
            // Only the window of this app asks for it.
            "run.read-now" => {
                let run = self.asked("runId").as_str().unwrap_or_default().to_owned();
                let open = self.active_run()?;
                if !open.is_some_and(|open| open["id"] == run && open["status"] == "running") {
                    return Ok(Err(format!("Run {run} is not running.")));
                }
                return Ok(Ok(vec![Then::ReadNow]));
            }
            "steer.withdraw" => {
                let message = self.asked("messageId").as_str().unwrap_or_default();
                if message.is_empty() {
                    return Ok(Err("That steer is gone.".to_owned()));
                }
                let Some(row) = get(self.tx, Table::Items, &ids::message_item(message))? else {
                    return Ok(Err("That steer is gone.".to_owned()));
                };
                let intent = row["inputIntent"].as_str().unwrap_or_default();
                let unread = row["status"] == "pending"
                    && matches!(intent, "steer" | "promoted_queued_to_steer");
                if row["threadId"] != self.thread["id"] || !unread {
                    return Ok(Err("The agent already read it.".to_owned()));
                }
                return Ok(Ok(vec![Then::Withdraw {
                    message: message.to_owned(),
                }]));
            }
            "runtime-request.respond" | "thread.user-input.dismiss" => return self.respond(),
            kind if kind.starts_with("queue") => return self.queue(kind),
            "thread.archive" => {
                if self.is("archivedAt") {
                    return Ok(Err(format!("Thread {id} is already archived.")));
                }
                self.unwatch_pull_requests();
                self.change(
                    "thread.archived",
                    &json!({ "archivedAt": now, "guestShare": null, "titleRegeneration": null }),
                    true,
                );
                // What waits is not started by surprise when the thread comes back.
                for run in self.runs("AND status IN ('queued', 'preparing')")? {
                    self.cancel(run)?;
                }
                self.close_requests("The thread was archived.")?;
                then.extend([Then::CloseTerminals, Then::Close]);
            }
            "thread.unarchive" => {
                if !self.is("archivedAt") {
                    return Ok(Err(format!("Thread {id} is not archived.")));
                }
                self.change("thread.unarchived", &json!({ "archivedAt": null }), true);
                then.push(Then::Next);
            }
            "thread.delete" => {
                if self.is("deletedAt")
                    || (*self.asked("onlyIfUnused") == true && !self.runs("LIMIT 1")?.is_empty())
                {
                    return Ok(Ok(then));
                }
                self.change(
                    "thread.deleted",
                    &json!({ "deletedAt": now, "titleRegeneration": null }),
                    true,
                );
                then.extend([Then::DeleteTerminals, Then::Purge]);
            }
            "thread.settle" | "thread.auto-settle" => {
                if let Some(blocker) = self.keeps_open()? {
                    return Ok(Err(format!("Thread {id} {blocker}")));
                }
                for request in self.pending_requests()? {
                    self.dismiss(text(&request, "id"))?;
                }
                for run in self.queued()? {
                    self.cancel(run)?;
                }
                let done = self.thread["settledOverride"] == "settled"
                    && self.is("settledAt")
                    && !self.is("pinnedAt");
                let at = if done {
                    self.thread["settledAt"].clone()
                } else {
                    self.asked("settledAt").as_str().map_or(now, |at| json!(at))
                };
                let before = if self.is("activeOrderKey") {
                    Value::Null
                } else {
                    self.thread["unsettledAt"].clone()
                };
                let touch = !done || self.is("snoozedUntil") || self.is("snoozedAt");
                if self.thread["limitRecovery"].is_object() {
                    merge(
                        &mut self.thread["limitRecovery"],
                        &json!({ "autoResume": false, "snooze": false }),
                    );
                }
                self.unwatch_pull_requests();
                self.change(
                    "thread.settled",
                    &json!({
                        "settledOverride": "settled", "settledAt": at, "unsettledAt": before,
                        "pinnedAt": null, "pinOrderKey": null, "activeOrderKey": null,
                        "activeOrderAt": null, "snoozedUntil": null, "snoozedAt": null,
                    }),
                    touch,
                );
                self.close_agent("Thread settled.", &mut then)?;
                then.push(Then::CloseTerminals);
            }
            "thread.unsettle" => {
                let at = match self.asked("restoreUnsettledAt") {
                    Value::Null if self.command.get("restoreUnsettledAt").is_none() => now,
                    at => at.clone(),
                };
                self.change(
                    "thread.unsettled",
                    &json!({ "settledOverride": "active", "settledAt": null, "unsettledAt": at }),
                    true,
                );
            }
            "thread.snooze" => {
                let until = self.asked("snoozedUntil").clone();
                self.change(
                    "thread.snoozed",
                    &json!({ "snoozedUntil": until, "snoozedAt": now, "limitRecovery": null }),
                    true,
                );
            }
            "thread.unsnooze" => {
                if self.is("snoozedUntil") {
                    self.change(
                        "thread.unsnoozed",
                        &json!({ "snoozedUntil": null, "snoozedAt": null, "lastSnoozeWakeAt": now }),
                        true,
                    );
                }
            }
            "thread.auto-settle.set" => {
                let at = if *self.asked("enabled") == true {
                    Value::Null
                } else {
                    now
                };
                self.change(
                    "thread.auto-settle-set",
                    &json!({ "autoSettleDisabledAt": at }),
                    true,
                );
            }
            "thread.pin" => {
                let mut fields = json!({ "pinnedAt": now });
                if let Some(key) = self.command.get("orderKey") {
                    fields["pinOrderKey"] = key.clone();
                }
                self.change("thread.pinned", &fields, true);
            }
            "thread.unpin" => {
                self.change(
                    "thread.unpinned",
                    &json!({ "pinnedAt": null, "pinOrderKey": null }),
                    true,
                );
            }
            "thread.pin.reorder" => {
                if !self.is("pinnedAt") {
                    return Ok(Err(format!(
                        "Thread {id} is not pinned and cannot be reordered."
                    )));
                }
                let key = self.asked("orderKey").clone();
                self.change("thread.pin-reordered", &json!({ "pinOrderKey": key }), true);
            }
            "thread.active.reorder" => {
                if self.thread["settledOverride"] == "settled"
                    || self.is("archivedAt")
                    || self.is("snoozedUntil")
                {
                    return Ok(Err(format!(
                        "Thread {id} is not active and cannot be reordered."
                    )));
                }
                let key = self.asked("orderKey").clone();
                self.change(
                    "thread.active-reordered",
                    &json!({ "activeOrderKey": key, "activeOrderAt": now }),
                    true,
                );
            }
            "thread.visit" => self.visit(),
            "thread.mark-unread" => {
                // Just before the last answer, so that the thread shows as unread again.
                let last =
                    self.runs("AND completed_at IS NOT NULL ORDER BY completed_at DESC LIMIT 1")?;
                let at = last
                    .first()
                    .and_then(|run| run["completedAt"].as_str())
                    .and_then(time::millis)
                    .map_or(Value::Null, |ms| json!(time::iso(ms - 1)));
                self.change(
                    "thread.marked-unread",
                    &json!({ "lastVisitedAt": at }),
                    false,
                );
            }
            "thread.metadata.update" => return self.metadata(),
            "thread.runtime-mode.set" => {
                let mode = self.asked("runtimeMode").clone();
                if !mode.as_str().is_some_and(super::is_access_mode) {
                    return Ok(Err(super::UNKNOWN_MODE.to_owned()));
                }
                if self.thread["runtimeMode"] != mode {
                    self.change(
                        "thread.runtime-mode-updated",
                        &json!({ "runtimeMode": mode }),
                        true,
                    );
                }
            }
            "thread.interaction-mode.set" => {
                let mode = self.asked("interactionMode").clone();
                if !mode.as_str().is_some_and(super::is_interaction_mode) {
                    return Ok(Err(super::UNKNOWN_MODE.to_owned()));
                }
                if self.thread["interactionMode"] != mode {
                    self.change(
                        "thread.interaction-mode-updated",
                        &json!({ "interactionMode": mode }),
                        true,
                    );
                }
            }
            "thread.model-selection.set" => {
                let selection = self.asked("modelSelection").clone();
                if self.is_going_back(&selection)? {
                    return Ok(Err(rewind::WAIT.to_owned()));
                }
                self.select(&selection);
            }
            // Not in `KNOWN`: only `moves.rs` asks for it, which knows that the folder is there.
            "thread.workspace.move" => {
                if let Err(message) = cannot_move(self.tx, self.command)? {
                    return Ok(Err(message));
                }
                let mut fields = json!({
                    "projectId": self.asked("projectId"), "worktreePath": self.asked("worktreePath"),
                    "branch": null,
                });
                if self.is("branchPullRequest") {
                    fields["branchPullRequest"] = Value::Null;
                }
                self.change("thread.metadata-updated", &fields, true);
                self.close_agent("client-requested", &mut then)?;
            }
            "provider-session.detach" => {
                self.close_agent("client-requested", &mut then)?;
            }
            _ => return Ok(Err("The Rust server does not do this yet.".to_owned())),
        }
        Ok(Ok(then))
    }

    fn pending_requests(&self) -> Result<Vec<Value>, Failure> {
        let id = text(&self.thread, "id");
        list(self.tx, Table::Requests, id, "AND status = 'pending'")
    }

    /// Why a thread cannot be marked as done, or `None`. A question that waits for a message and a
    /// message that no person sent do not keep it open.
    fn keeps_open(&self) -> Result<Option<&'static str>, Failure> {
        let asks = self.pending_requests()?.iter().any(|request| {
            request["kind"] != "user_input" || request["responseCapability"]["type"] != "message"
        });
        if asks {
            return Ok(Some(
                "is waiting on an approval or question. Answer it before settling.",
            ));
        }
        if self.active_run()?.is_some() {
            return Ok(Some("is still running. Stop it before settling."));
        }
        for run in self.queued()? {
            let message = get(self.tx, Table::Messages, text(&run, "userMessageId"))?;
            if message.is_none_or(|message| {
                message["createdBy"] == "user" && message["notification"].is_null()
            }) {
                return Ok(Some(
                    "has a queued message. Send it or remove it from the queue before settling.",
                ));
            }
        }
        let work = super::settle::BACKGROUND_WORK;
        let busy: bool = self.tx.query_row(
            &format!("SELECT EXISTS ({work} AND p.thread_id = ?1)"),
            [text(&self.thread, "id")],
            |row| row.get(0),
        )?;
        Ok(busy.then_some("is still running background agents or commands, and settling would end them. Wait for them to finish, or press Stop, then settle."))
    }

    fn unwatch_pull_requests(&mut self) {
        let links = self.thread["pullRequests"].as_array_mut();
        for link in links.into_iter().flatten().filter_map(Value::as_object_mut) {
            link.shift_remove("watch");
        }
    }

    /// Nobody can answer these any more.
    fn close_requests(&mut self, why: &str) -> Result<(), Failure> {
        let end = json!({ "status": "cancelled", "completedAt": self.now });
        let thread = text(&self.thread, "id").to_owned();
        for mut request in self.pending_requests()? {
            let (id, node) = (
                text(&request, "id").to_owned(),
                text(&request, "nodeId").to_owned(),
            );
            request["responseCapability"] = json!({ "type": "not_resumable", "reason": why });
            merge(
                &mut request,
                &json!({ "status": "cancelled", "resolvedAt": self.now }),
            );
            let meta = json!({ "nodeId": node });
            self.events
                .push(Event::new("runtime-request.updated", request, meta.clone()));
            let open =
                |row: &Value| matches!(text(row, "status"), "pending" | "running" | "waiting");
            if let Some(mut node) = get(self.tx, Table::Nodes, &node)?.filter(open) {
                merge(&mut node, &end);
                self.events
                    .push(Event::new("node.updated", node, meta.clone()));
            }
            for mut item in list(self.tx, Table::Items, &thread, "AND status = 'waiting'")? {
                if item["requestId"] == id.as_str() {
                    merge(&mut item, &end);
                    item["updatedAt"] = json!(self.now);
                    self.events
                        .push(Event::new("turn-item.updated", item, meta.clone()));
                }
            }
        }
        Ok(())
    }

    /// Lets a question that waits for a message go, as if the person had closed it.
    fn dismiss(&mut self, request: &str) -> Result<(), Failure> {
        let command = json!({ "type": "thread.user-input.dismiss", "requestId": request });
        self.within(&command, |deciding| deciding.respond())
            .map(|_| ())
    }

    /// Decides another command as part of this one.
    fn within(
        &mut self,
        command: &Value,
        decide: impl FnOnce(&mut Deciding<'_>) -> Result<Decision, Failure>,
    ) -> Result<Decision, Failure> {
        let mut deciding = Deciding {
            tx: self.tx,
            id: self.id,
            command,
            accounts: self.accounts,
            thread: std::mem::take(&mut self.thread),
            now: self.now.clone(),
            events: std::mem::take(&mut self.events),
        };
        let decision = decide(&mut deciding);
        self.events = deciding.events;
        self.thread = deciding.thread;
        decision
    }

    /// Whether a choice means another account while the thread still goes back.
    fn is_going_back(&self, selection: &Value) -> Result<bool, Failure> {
        let id = text(&self.thread, "id");
        Ok(selection.is_object()
            && selection["instanceId"] != self.thread["modelSelection"]["instanceId"]
            && rewind::is_pending(self.tx, id, None)?)
    }

    /// Chooses a model for what comes next. Another account is another agent.
    fn select(&mut self, selection: &Value) {
        if !selection.is_object() || self.thread["modelSelection"] == *selection {
            return;
        }
        let fields =
            json!({ "modelSelection": selection, "providerInstanceId": selection["instanceId"] });
        let kind = if self.thread["providerInstanceId"] == selection["instanceId"] {
            "thread.model-selection-updated"
        } else {
            "thread.provider-switched"
        };
        self.change(kind, &fields, true);
    }

    fn visit(&mut self) {
        let at = self
            .asked("visitedAt")
            .as_str()
            .unwrap_or(&self.now)
            .to_owned();
        let known = self.thread["lastVisitedAt"].as_str().unwrap_or_default();
        let mut payload = json!({ "lastVisitedAt": known.max(at.as_str()) });
        if *self.asked("opened") == true {
            let query = self.asked("searchQuery").as_str();
            let ms = time::millis(&at).unwrap_or_else(time::now_ms);
            payload["opens"] = opened(&self.thread["opens"], ms, query);
        } else if self.thread["lastVisitedAt"] == payload["lastVisitedAt"] {
            return;
        }
        let meta = json!({ "providerInstanceId": self.thread["providerInstanceId"] });
        self.events
            .push(Event::new("thread.visit-recorded", payload, meta));
    }

    fn metadata(&mut self) -> Result<Decision, Failure> {
        let mut fields = json!({});
        let mut then = Vec::new();
        if let Some(title) = self.command.get("title") {
            let title = title.as_str().unwrap_or_default().trim();
            if title.is_empty() {
                return Ok(Err("Expected a non-blank string.".to_owned()));
            }
            merge(
                &mut fields,
                &json!({ "title": title, "titleRenamed": true }),
            );
            if self.is("titleRegeneration") {
                fields["titleRegeneration"] = Value::Null;
            }
            then.push(Then::Renamed(title.to_owned()));
        }
        for name in ["branch", "worktreePath", "limitRecovery"] {
            if let Some(value) = self.command.get(name) {
                fields[name] = value.clone();
            }
        }
        if *self.asked("regenerateTitle") == true {
            fields["titleRegeneration"] = titles::wanted(self.id, &self.now);
            let kind = json!({ "type": "regenerate" });
            titles::ask(
                self.tx,
                self.command["threadId"].as_str().unwrap_or_default(),
                self.id,
                &kind,
            )?;
            then.push(Then::Title(self.id.to_owned()));
        }
        if self.command.get("linkedPullRequest").is_some() {
            return Ok(Err(
                "The Rust server cannot link pull requests yet.".to_owned()
            ));
        }
        if fields.as_object().is_some_and(|fields| !fields.is_empty()) {
            self.change("thread.metadata-updated", &fields, true);
        }
        Ok(Ok(then))
    }

    /// Whether the first message names the thread, and a model then makes a better title. A fork gets
    /// a new title too, but not a thread that somebody named on purpose.
    fn takes_title_of(&self, seed: &str) -> Result<bool, Failure> {
        let title = text(&self.thread, "title").trim();
        let of_an_agent = title.rsplit_once(" thread ").is_some_and(|(_, number)| {
            !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
        });
        let chosen = self.thread["titleRenamed"] == true
            || (self.thread["forkedFrom"].is_null()
                && self.thread["lineage"]["sideChat"] != true
                && !title.is_empty()
                && title != "New thread"
                && !of_an_agent
                && title != seed.trim());
        let said = text(self.command, "text").trim().to_lowercase();
        let files = self.command["attachments"].as_array();
        let is_command =
            matches!(said.as_str(), "/compact" | "/logout") && files.is_none_or(Vec::is_empty);
        if chosen || is_command {
            return Ok(false);
        }
        Ok(self.tx.query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM orchestration_v2_projection_messages WHERE thread_id = ?1)",
            [self.name()],
            |row| row.get(0),
        )?)
    }

    fn message(&mut self) -> Result<Decision, Failure> {
        let id = self.name();
        let command = self.command;
        if text(command, "text").trim().is_empty()
            && command["attachments"].as_array().is_none_or(Vec::is_empty)
            && command["manualContinuationOfRunId"].is_null()
        {
            return Ok(Err("The message is empty.".to_owned()));
        }
        for unsupported in ["guestMessageId", "outputSchema"] {
            if !command[unsupported].is_null() {
                return Ok(Err("The Rust server does not do this yet.".to_owned()));
            }
        }
        let active = self.active_run()?;
        let mut queued = self.queued()?;
        let mut selection = match &command["modelSelection"] {
            Value::Null => self.thread["modelSelection"].clone(),
            selection => selection.clone(),
        };
        let (project, instance) = (
            text(&self.thread, "projectId"),
            text(&selection, "instanceId"),
        );
        if !super::accounts::is_on(self.accounts, project, instance) {
            return Ok(Err(super::accounts::off(project, instance)));
        }
        let mode = text(&command["dispatchMode"], "type");
        let intent = command["deliveryIntent"].as_str().unwrap_or_default();
        let same_agent = active
            .as_ref()
            .is_some_and(|run| run["providerInstanceId"] == selection["instanceId"]);
        let can_steer = match &active {
            Some(run) => self.can_steer(run)?,
            None => false,
        };
        let runs_now = active
            .as_ref()
            .is_some_and(|run| run["status"] == "running");
        let restart = active.is_some() && (mode == "restart_active" || intent == "restart");
        let steers = can_steer && (mode == "steer_active" || matches!(intent, "auto" | "steer"));
        let mut then = Vec::new();
        if !self.is("lastVisitedAt") {
            // Seen until now, so that the answer counts as unread.
            let seen = time::millis(&self.now).map(|now| time::iso(now - 1));
            self.change(
                "thread.metadata-updated",
                &json!({ "lastVisitedAt": seen }),
                false,
            );
        }
        if let Some(seed) = command["titleSeed"].as_str()
            && self.takes_title_of(seed)?
        {
            let wanted = titles::wanted(self.id, &self.now);
            let fields = json!({ "title": seed, "titleRegeneration": wanted });
            self.change("thread.metadata-updated", &fields, true);
            let kind = json!({ "type": "initial", "messageId": command["messageId"] });
            titles::ask(self.tx, &id, self.id, &kind)?;
            then.push(Then::Title(self.id.to_owned()));
        }
        let mut message = json!({
            "id": command["messageId"], "threadId": id, "role": "user",
            "text": command["text"], "attachments": command["attachments"], "streaming": false,
            "createdBy": command["createdBy"].as_str().unwrap_or("user"),
            "creationSource": command["creationSource"].as_str().unwrap_or("web"),
            "createdAt": self.now, "updatedAt": self.now,
        });
        if !command["manualContinuationOfRunId"].is_null() {
            message["text"] = json!("Continue where you left off.");
        }
        if let Some(context) = command.get("context") {
            message["context"] = context.clone();
        }
        if let (Some(run), true, true, false, true) = (
            &active,
            runs_now,
            same_agent,
            restart,
            steers && mode != "queue_after_active",
        ) {
            merge(
                &mut message,
                &json!({ "runId": run["id"], "nodeId": run["rootNodeId"] }),
            );
            let turn = self.provider_turn(run)?;
            let row = message_row(&message, run, "steer", "pending", turn.as_deref());
            let meta = json!({ "providerInstanceId": run["providerInstanceId"], "runId": run["id"], "nodeId": run["rootNodeId"] });
            self.events
                .push(Event::new("message.updated", message.clone(), meta.clone()));
            self.events.push(Event::new("turn-item.updated", row, meta));
            then.push(Then::Steer {
                run: text(run, "id").to_owned(),
                message,
            });
            return Ok(Ok(then));
        }
        let waits = active.is_some() || (mode == "queue_after_active" && !queued.is_empty());
        // Sent into a turn that is only starting: handed over as soon as it runs.
        let mut parked = None;
        if let Some(run) = &active
            && !runs_now
            && steers
            && same_agent
            && !restart
            && mode != "queue_after_active"
            && !self.stop_asked(run)?
        {
            parked = Some(run["id"].clone());
        }
        // One that names no model takes the thread's choice of the moment when it starts.
        let follows = waits && command["modelSelection"].is_null();
        if follows && parked.is_none() {
            for run in queued.iter().rev() {
                let before = get(self.tx, Table::Messages, text(run, "userMessageId"))?;
                if before.is_none_or(|before| before["followsThreadSelection"] != true) {
                    selection = run["modelSelection"].clone();
                    break;
                }
            }
        }
        if follows {
            message["followsThreadSelection"] = json!(true);
        }
        if self.thread["settledOverride"] == "settled" {
            self.change(
                "thread.unsettled",
                &json!({ "settledOverride": null, "settledAt": null, "unsettledAt": self.now.clone() }),
                true,
            );
        }
        if self.is("snoozedUntil") {
            self.change(
                "thread.unsnoozed",
                &json!({ "snoozedUntil": null, "snoozedAt": null, "lastSnoozeWakeAt": self.now.clone() }),
                true,
            );
        }
        if !waits {
            if self.is_going_back(&selection)? {
                return Ok(Err(rewind::WAIT.to_owned()));
            }
            self.select(&selection);
            // A person who writes again wants the rest to go on as well.
            for mut run in queued.drain(..) {
                if run["queueHeld"] == true {
                    run["queueHeld"] = json!(false);
                    self.run_event(run);
                }
            }
        }
        let last = self
            .runs("ORDER BY ordinal DESC LIMIT 1")?
            .first()
            .and_then(|run| run["ordinal"].as_i64())
            .unwrap_or(0);
        let ordinal = last + 1;
        let conversation = match self.conversation(&selection, ordinal, waits)? {
            Ok(conversation) => conversation,
            Err(message) => return Ok(Err(message)),
        };
        let position = if restart {
            let first = queued.first().and_then(|run| run["queuePosition"].as_i64());
            first.map_or(1, |first| first - 1)
        } else {
            queued
                .iter()
                .filter_map(|run| run["queuePosition"].as_i64())
                .max()
                .unwrap_or(0)
                + 1
        };
        let new = NewRun {
            thread: &id,
            ordinal,
            selection: &selection,
            instance: text(&selection, "instanceId"),
            conversation: &conversation,
            message: text(command, "messageId"),
            status: if waits { "queued" } else { "starting" },
            queue_position: waits.then_some(position),
            now: &self.now.clone(),
        };
        let cwd = self.folder()?;
        let (mut events, run_id, name) = new.events(self.tx, &cwd)?;
        if waits && mode == "queue_after_active" {
            events[0].payload["explicitQueue"] = json!(true);
        }
        if let Some(target) = parked {
            events[0].payload["steerWhenReadyRunId"] = target;
        }
        let told = if waits {
            Vec::new()
        } else {
            super::handoff::announce(self.tx, &mut events[0].payload, &self.now)?
        };
        let run = events[0].payload.clone();
        let meta = events[0].meta.clone();
        if let Some(event) = self.events.iter_mut().rfind(|event| {
            event.kind == "provider-thread.updated" && event.payload["id"] == conversation.as_str()
        }) {
            super::handoff::note(&mut event.payload, &run);
        }
        self.events.append(&mut events);
        self.events.extend(told);
        merge(
            &mut message,
            &json!({ "runId": run_id, "nodeId": format!("node:run:{name}") }),
        );
        self.events
            .push(Event::new("message.updated", message.clone(), meta.clone()));
        if waits {
            if restart {
                match self.stop(None, "Stopped to send a new message", false)? {
                    Ok(mut more) => then.append(&mut more),
                    Err(message) => return Ok(Err(message)),
                }
            }
        } else {
            let row = message_row(&message, &run, "turn_start", "completed", None);
            self.events.push(Event::new("turn-item.updated", row, meta));
            leave_work(self.tx, &id, self.id, "provider-turn.start", &run_id, &[])?;
            then.push(Then::Start(run_id));
        }
        Ok(Ok(then))
    }

    fn stop_asked(&self, run: &Value) -> Result<bool, Failure> {
        super::recovery::stop_asked(self.tx, text(run, "id"))
    }

    /// Whether the active run's agent can read a message mid-turn without ending the turn first.
    fn can_steer(&self, run: &Value) -> Result<bool, Failure> {
        let driver = get(
            self.tx,
            Table::ProviderThreads,
            text(run, "providerThreadId"),
        )?
        .and_then(|thread| thread["driver"].as_str().map(str::to_owned));
        let driver = driver
            .as_deref()
            .or_else(|| super::accounts::driver_of(self.accounts, text(run, "providerInstanceId")));
        Ok(driver.is_some_and(|driver| {
            super::providers::capabilities(driver)["turns"]["supportsActiveSteering"] == true
        }))
    }

    fn folder(&self) -> Result<String, Failure> {
        if let Some(path) = self.thread["worktreePath"].as_str() {
            return Ok(path.to_owned());
        }
        Ok(self.tx.query_row(
            "SELECT workspace_root FROM projection_projects WHERE project_id = ?1",
            [text(&self.thread, "projectId")],
            |row| row.get(0),
        )?)
    }

    /// The turn an agent has open for a run.
    fn provider_turn(&self, run: &Value) -> Result<Option<String>, Failure> {
        use rusqlite::OptionalExtension;
        Ok(self
            .tx
            .prepare_cached(
                "SELECT provider_turn_id FROM orchestration_v2_projection_provider_turns
                 WHERE thread_id = ?1 AND run_attempt_id = ?2 ORDER BY ordinal DESC LIMIT 1",
            )?
            .query_row(
                [text(run, "threadId"), text(run, "activeAttemptId")],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The conversation a new run goes on with, or a new one when the thread has none with this
    /// account. A queued run does not touch it yet.
    fn conversation(
        &mut self,
        selection: &Value,
        ordinal: i64,
        waits: bool,
    ) -> Result<Result<String, String>, Failure> {
        let id = self.name();
        let instance = text(selection, "instanceId");
        let mut known = list(
            self.tx,
            Table::ProviderThreads,
            &id,
            "AND owner_node_id IS NULL ORDER BY coalesce(last_run_ordinal, 0) DESC",
        )?;
        known.retain(|conversation| conversation["providerInstanceId"] == instance);
        let meta = |conversation: &Value| json!({ "driver": conversation["driver"], "providerInstanceId": instance });
        if let Some(mut conversation) = known.into_iter().next() {
            let name = text(&conversation, "id").to_owned();
            if !waits {
                merge(
                    &mut conversation,
                    &json!({ "lastRunOrdinal": ordinal, "updatedAt": self.now }),
                );
                let meta = meta(&conversation);
                self.events
                    .push(Event::new("provider-thread.updated", conversation, meta));
            }
            return Ok(Ok(name));
        }
        let Some(driver) = super::accounts::driver_of(self.accounts, instance) else {
            return Ok(Err(format!(
                "The Rust server cannot run {instance} yet, only Claude and Codex."
            )));
        };
        let conversation = new_conversation(&id, instance, driver, ordinal, &self.now);
        let name = text(&conversation, "id").to_owned();
        let meta = meta(&conversation);
        self.events
            .push(Event::new("provider-thread.updated", conversation, meta));
        Ok(Ok(name))
    }

    fn stop(&mut self, run: Option<&str>, reason: &str, hold: bool) -> Result<Decision, Failure> {
        let active = self.active_run()?;
        if let Some(run) = run
            && active.as_ref().is_none_or(|active| active["id"] != run)
        {
            return Ok(Err(format!("Run {run} is not interruptible.")));
        }
        let Some(active) = active else {
            return Ok(Ok(Vec::new()));
        };
        let id = text(&active, "id").to_owned();
        let turn = self.provider_turn(&active)?;
        let payload = json!({
            "id": ids::signal(&id, "interrupt-request"), "threadId": self.thread["id"], "runId": id,
            "nodeId": active["rootNodeId"], "providerThreadId": active["providerThreadId"],
            "providerTurnId": turn, "nativeItemRef": null, "parentItemId": null, "ordinal": 0,
            "status": "completed", "title": "Interrupt requested", "startedAt": self.now,
            "completedAt": self.now, "updatedAt": self.now, "type": "run_interrupt_request",
            "message": reason,
        });
        let meta = json!({ "providerInstanceId": active["providerInstanceId"], "runId": id, "nodeId": active["rootNodeId"] });
        self.events
            .push(Event::new("turn-item.updated", payload, meta));
        if hold {
            for mut run in self.queued()? {
                run["queueHeld"] = json!(true);
                self.run_event(run);
            }
        }
        Ok(Ok(vec![Then::Stop { run: id }]))
    }

    fn queue(&mut self, kind: &str) -> Result<Decision, Failure> {
        let mut queued = self.queued()?;
        if kind == "queue.resume" {
            for mut run in queued {
                if run["queueHeld"] == true {
                    run["queueHeld"] = json!(false);
                    self.run_event(run);
                }
            }
            return Ok(Ok(vec![Then::Next]));
        }
        let name = if kind == "queued-message.promote-to-steer" {
            "queuedRunId"
        } else {
            "runId"
        };
        let id = self.asked(name).as_str().unwrap_or_default().to_owned();
        let Some(place) = queued.iter().position(|run| run["id"] == id.as_str()) else {
            return Ok(Err(format!("Run {id} is not queued.")));
        };
        match kind {
            "queued-run.start" => {
                let run = queued.remove(place);
                queued.insert(0, run);
                self.renumber(queued, true);
                Ok(Ok(vec![Then::Next]))
            }
            "queued-run.reorder" => {
                let run = queued.remove(place);
                let before = self.asked("beforeRunId").as_str();
                let to = match before {
                    None => queued.len(),
                    Some(before) => match queued.iter().position(|run| run["id"] == before) {
                        Some(to) => to,
                        None => return Ok(Err(format!("Run {before} is not queued."))),
                    },
                };
                queued.insert(to, run);
                self.renumber(queued, false);
                Ok(Ok(Vec::new()))
            }
            "queued-run.cancel" => {
                let run = queued.remove(place);
                self.cancel(run)?;
                Ok(Ok(Vec::new()))
            }
            "queued-run.edit" => {
                let mut run = queued.remove(place);
                let Some(mut message) = get(self.tx, Table::Messages, text(&run, "userMessageId"))?
                else {
                    return Ok(Err(format!("Run {id} has no message.")));
                };
                merge(
                    &mut message,
                    &json!({ "text": self.asked("text"), "updatedAt": self.now }),
                );
                for name in ["attachments", "context"] {
                    if let Some(value) = self.command.get(name) {
                        message[name] = value.clone();
                    }
                }
                let meta = json!({ "providerInstanceId": run["providerInstanceId"], "runId": id, "nodeId": run["rootNodeId"] });
                // A chosen model stays, also when the thread gets another one before the start.
                if let Some(selection) = self.command.get("modelSelection") {
                    if let Some(message) = message.as_object_mut() {
                        message.shift_remove("followsThreadSelection");
                    }
                    if *selection != run["modelSelection"] {
                        run["providerInstanceId"] = selection["instanceId"].clone();
                        run["modelSelection"] = selection.clone();
                        self.run_event(run);
                    }
                }
                self.events
                    .push(Event::new("message.updated", message, meta));
                Ok(Ok(Vec::new()))
            }
            "queued-message.promote-to-steer" => {
                let run = queued.remove(place);
                let target = self
                    .asked("targetRunId")
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let active = self
                    .active_run()?
                    .filter(|active| active["id"] == target.as_str());
                if let Some(active) = &active
                    && !self.can_steer(active)?
                {
                    queued.insert(0, run);
                    self.renumber(queued, true);
                    return self.stop(None, "Stopped to send a new message", false);
                }
                if let Some(active) = &active
                    && matches!(text(active, "status"), "preparing" | "starting")
                    && !self.stop_asked(active)?
                {
                    let mut run = run;
                    run["steerWhenReadyRunId"] = json!(target);
                    self.run_event(run);
                    return Ok(Ok(Vec::new()));
                }
                let Some(active) = active.filter(|active| active["status"] == "running") else {
                    return Ok(Err(format!("Run {target} is not running.")));
                };
                let Some(mut message) = get(self.tx, Table::Messages, text(&run, "userMessageId"))?
                else {
                    return Ok(Err(format!("Run {id} has no message.")));
                };
                self.cancel(run)?;
                merge(
                    &mut message,
                    &json!({ "runId": target, "nodeId": active["rootNodeId"], "createdAt": self.now, "updatedAt": self.now }),
                );
                let turn = self.provider_turn(&active)?;
                let row = message_row(&message, &active, "steer", "pending", turn.as_deref());
                let meta = json!({ "providerInstanceId": active["providerInstanceId"], "runId": target, "nodeId": active["rootNodeId"] });
                self.events
                    .push(Event::new("message.updated", message.clone(), meta.clone()));
                self.events.push(Event::new("turn-item.updated", row, meta));
                Ok(Ok(vec![Then::Steer {
                    run: target,
                    message,
                }]))
            }
            _ => Ok(Err("The Rust server does not do this yet.".to_owned())),
        }
    }

    fn renumber(&mut self, queued: Vec<Value>, release_first: bool) {
        for (index, mut run) in queued.into_iter().enumerate() {
            let position = json!(index as i64 + 1);
            let release = release_first && index == 0 && run["queueHeld"] == true;
            if run["queuePosition"] != position || release {
                run["queuePosition"] = position;
                if release {
                    run["queueHeld"] = json!(false);
                }
                self.run_event(run);
            }
        }
    }

    fn cancel(&mut self, mut run: Value) -> Result<(), Failure> {
        let fields = json!({ "status": "cancelled", "completedAt": self.now });
        let meta = json!({ "providerInstanceId": run["providerInstanceId"], "runId": run["id"], "nodeId": run["rootNodeId"] });
        for (table, name, kind) in [
            (Table::Attempts, "activeAttemptId", "run-attempt.updated"),
            (Table::Nodes, "rootNodeId", "node.updated"),
        ] {
            if let Some(mut row) = get(self.tx, table, text(&run, name))? {
                merge(&mut row, &fields);
                self.events.push(Event::new(kind, row, meta.clone()));
            }
        }
        merge(&mut run, &fields);
        run["queuePosition"] = Value::Null;
        self.run_event(run);
        Ok(())
    }

    fn files_of_answer(&self) -> Vec<Value> {
        let by_question = self.asked("attachmentsByQuestionId").as_object();
        by_question
            .into_iter()
            .flat_map(|files| files.values())
            .filter_map(Value::as_array)
            .flatten()
            .cloned()
            .collect()
    }

    /// The answer to a question whose agent is gone: it reaches the next one as a message.
    fn answer_by_message(&mut self, request: &str, reply: &str) -> Result<Decision, Failure> {
        let running = self
            .active_run()?
            .is_some_and(|run| run["status"] == "running");
        let mode = if running {
            "steer_active"
        } else {
            "queue_after_active"
        };
        let mut command = json!({
            "type": "message.dispatch", "commandId": self.id, "threadId": self.thread["id"],
            "messageId": format!("async-answer:{request}"), "text": reply,
            "attachments": self.files_of_answer(),
            "createdBy": "user", "creationSource": self.asked("creationSource").as_str().unwrap_or("server"),
            "dispatchMode": { "type": mode },
        });
        if self.asked("modelSelection").is_object() && self.active_run()?.is_none() {
            command["modelSelection"] = self.asked("modelSelection").clone();
        }
        self.within(&command, |deciding| deciding.message())
    }

    fn respond(&mut self) -> Result<Decision, Failure> {
        let id = self
            .asked("requestId")
            .as_str()
            .unwrap_or_default()
            .to_owned();
        // One of another thread is not this one's to answer.
        let own = text(&self.thread, "id").to_owned();
        let Some(mut request) = get_of(self.tx, Table::Requests, &own, &id)? else {
            return Ok(Err(format!("Runtime request {id} was not found.")));
        };
        if request["status"] != "pending" {
            return Ok(Err(format!(
                "Runtime request {id} is already {}.",
                text(&request, "status")
            )));
        }
        let question = request["kind"] == "user_input";
        // The agent that asked is gone, so the answer goes to it as a message.
        let by_message = request["responseCapability"]["type"] == "message";
        if request["responseCapability"]["type"] == "not_resumable" {
            return Ok(Err(
                text(&request["responseCapability"], "reason").to_owned()
            ));
        }
        let dismissed = self.command["type"] == "thread.user-input.dismiss";
        if dismissed && !(question && by_message) {
            return Ok(Err(
                "This question needs an answer. Answer it or stop the turn.".to_owned(),
            ));
        }
        let answers = self.asked("answers").clone();
        let decision = if dismissed {
            json!("cancel")
        } else {
            self.asked("decision").clone()
        };
        if !dismissed && (question != answers.is_object() || (!question && !decision.is_string())) {
            return Ok(Err(format!(
                "Runtime request {id} needs another kind of answer."
            )));
        }
        let node_id = text(&request, "nodeId").to_owned();
        let node = get_of(self.tx, Table::Nodes, &own, &node_id)?;
        let run_id = node
            .as_ref()
            .map(|node| node["runId"].clone())
            .unwrap_or_default();
        let driver = request["nativeRequestRef"]["driver"].clone();
        let meta = json!({
            "driver": driver, "providerInstanceId": self.thread["providerInstanceId"],
            "runId": run_id, "nodeId": node_id,
        });
        let item = list(
            self.tx,
            Table::Items,
            text(&self.thread, "id"),
            "AND status = 'waiting'",
        )?
        .into_iter()
        .find(|item| item["requestId"] == id.as_str());
        let accepted = (question && !dismissed)
            || matches!(
                decision.as_str(),
                Some("accept" | "acceptForSession" | "acceptAlways")
            );
        let end = if accepted { "completed" } else { "cancelled" };
        let mut fields = json!({});
        let feedback = self.asked("feedback").as_str().unwrap_or_default();
        let mut reply = String::new();
        if question && !dismissed {
            let questions = item
                .as_ref()
                .map(|item| item["questions"].clone())
                .unwrap_or_default();
            let texts: serde_json::Map<String, Value> = questions
                .as_array()
                .into_iter()
                .flatten()
                .map(|question| {
                    (
                        text(question, "id").to_owned(),
                        question["question"].clone(),
                    )
                })
                .collect();
            let files = &self.command["attachmentsByQuestionId"];
            reply = match prompt::answers_as_text(&questions, &answers, by_message.then_some(files))
            {
                Ok(reply) => reply,
                Err(message) => return Ok(Err(message)),
            };
            fields["questionAnswer"] = json!({
                "requestId": id, "answers": answers,
                "attachmentsByQuestionId": self.command.get("attachmentsByQuestionId").cloned().unwrap_or_else(|| json!({})),
                "questionTextById": texts,
            });
            request["answers"] = answers.clone();
        } else {
            request["decision"] = decision.clone();
            if !feedback.is_empty() {
                request["feedback"] = json!(feedback);
                reply = feedback.to_owned();
            }
        }
        if !reply.is_empty() && !by_message {
            let (kind, source) = if question {
                ("async-answer", "web")
            } else {
                ("approval-feedback", "server")
            };
            let message = json!({
                "id": format!("{kind}:{id}"), "threadId": self.thread["id"], "runId": run_id,
                "nodeId": node_id, "role": "user", "text": reply, "attachments": [], "streaming": false,
                "createdBy": "user", "creationSource": source, "createdAt": self.now, "updatedAt": self.now,
            });
            let run = json!({
                "id": run_id, "rootNodeId": node_id,
                "providerThreadId": node.as_ref().map(|node| node["providerThreadId"].clone()),
            });
            let turn = request["providerTurnId"].as_str();
            let row = message_row(&message, &run, "steer", "completed", turn);
            let own = json!({ "providerInstanceId": meta["providerInstanceId"], "runId": run_id, "nodeId": node_id });
            self.events
                .push(Event::new("message.updated", message, own.clone()));
            self.events.push(Event::new("turn-item.updated", row, own));
        }
        merge(
            &mut request,
            &json!({ "status": "resolved", "resolvedAt": self.now }),
        );
        self.events
            .push(Event::new("runtime-request.updated", request, meta.clone()));
        merge(
            &mut fields,
            &json!({ "status": end, "completedAt": self.now }),
        );
        if let Some(mut node) = node {
            merge(
                &mut node,
                &json!({ "status": end, "completedAt": self.now }),
            );
            self.events
                .push(Event::new("node.updated", node, meta.clone()));
        }
        if let Some(mut item) = item {
            merge(&mut item, &fields);
            item["updatedAt"] = json!(self.now);
            self.events
                .push(Event::new("turn-item.updated", item, meta));
        }
        if dismissed {
            return Ok(Ok(Vec::new()));
        }
        if by_message {
            return self.answer_by_message(&id, &reply);
        }
        let answer =
            json!({ "decision": decision, "answers": answers, "feedback": self.asked("feedback") });
        Ok(Ok(vec![Then::Answer {
            request: id,
            answer,
        }]))
    }
}

/// Counts how often a thread is opened, as `recordThreadOpen` does: the search puts threads that
/// are used a lot first.
fn opened(before: &Value, at: i64, query: Option<&str>) -> Value {
    const DAY: i64 = 86_400_000;
    let mut picks: Vec<Value> = before["picks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|pick| at - pick["at"].as_i64().unwrap_or(0) <= 21 * DAY)
        .cloned()
        .collect();
    let query = query.unwrap_or_default().trim().to_lowercase();
    if !query.is_empty() && query.chars().count() <= 32 {
        picks.retain(|pick| pick["query"] != query.as_str());
        picks.insert(0, json!({ "query": query, "at": at }));
        picks.truncate(3);
    }
    let Some(last) = before["openedAt"].as_i64() else {
        return json!({ "openedAt": at, "score": 1, "picks": picks });
    };
    let opened_at = last.max(at);
    let scored = before["scoredAt"].as_i64().unwrap_or(last);
    let score = before["score"].as_f64().unwrap_or(0.0);
    let mut out = json!({ "openedAt": opened_at, "picks": picks });
    if at - scored < 600_000 {
        out["score"] = json!(score);
        if scored != opened_at {
            out["scoredAt"] = json!(scored);
        }
    } else {
        let age = (at - scored).max(0) as f64;
        out["score"] = json!(score * 2_f64.powf(-age / (14 * DAY) as f64) + 1.0);
        if at != opened_at {
            out["scoredAt"] = json!(at);
        }
    }
    out
}
