//! After a restart: no agent of the last server is left, so whatever it worked on is closed, and
//! what was promised but not begun is done now.

use super::events::{self, Event, Table, get, leave_work, list, work_done};
use super::runs::{self, End, text};
use super::turn::{Turn, failure, merge};
use crate::App;
use crate::db::Failure;
use crate::time;
use rusqlite::Connection;
use serde_json::{Value, json};

/// The turn of a run that may have lost its agent, as far as it is stored.
fn turn_of(tx: &Connection, thread: &str, run: &Value) -> Result<Turn, Failure> {
    use rusqlite::OptionalExtension;
    let attempt = text(run, "activeAttemptId").to_owned();
    let conversation =
        get(tx, Table::ProviderThreads, text(run, "providerThreadId"))?.unwrap_or_default();
    let known: Option<String> = tx
        .query_row(
            "SELECT payload_json FROM orchestration_v2_projection_provider_turns
             WHERE thread_id = ?1 AND run_attempt_id = ?2 ORDER BY ordinal DESC LIMIT 1",
            [thread, &attempt],
            |row| row.get(0),
        )
        .optional()?;
    let known: Value = known
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default();
    let driver = if conversation["driver"] == "codex" {
        "codex"
    } else {
        "claudeAgent"
    };
    let cwd: Option<String> = tx
        .query_row(
            "SELECT json_extract(payload_json, '$.cwd') FROM orchestration_v2_projection_checkpoint_scopes
             WHERE thread_id = ?1 AND kind = 'root_run' LIMIT 1",
            [thread],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let native = known["nativeTurnRef"]["nativeId"]
        .as_str()
        .map(str::to_owned);
    // The id of the record decides, because Claude renames a turn at its end.
    let native = text(&known, "id")
        .rsplit_once(':')
        .map(|(_, part)| decode(part))
        .or(native)
        .unwrap_or_else(|| format!("turn:{attempt}"));
    Ok(Turn {
        thread: thread.to_owned(),
        run: text(run, "id").to_owned(),
        run_ordinal: run["ordinal"].as_i64().unwrap_or(1),
        native,
        attempt,
        node: text(run, "rootNodeId").to_owned(),
        driver,
        instance: text(run, "providerInstanceId").to_owned(),
        provider_thread: text(run, "providerThreadId").to_owned(),
        session: text(&conversation, "providerSessionId").to_owned(),
        cwd: cwd.unwrap_or_default(),
        started_at: known["startedAt"]
            .as_str()
            .map_or_else(time::now, str::to_owned),
        ordinal: known["ordinal"].as_i64().unwrap_or(1),
    })
}

fn decode(part: &str) -> String {
    let mut out = Vec::with_capacity(part.len());
    let mut rest = part.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let byte = after
            .get(..2)
            .filter(|_| first == b'%')
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        match byte {
            Some(byte) => {
                out.push(byte);
                rest = &after[2..];
            }
            None => {
                out.push(first);
                rest = after;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Closes a run whose agent is gone. It does nothing when the run already ended.
pub async fn end_run(
    app: &App,
    thread: &str,
    run: &str,
    status: &'static str,
) -> Result<(), Failure> {
    let (thread, run) = (thread.to_owned(), run.to_owned());
    let turn = app
        .db
        .read(move |tx| {
            let Some(run) = get(tx, Table::Runs, &run)?.filter(runs::is_active) else {
                return Ok(None);
            };
            turn_of(tx, &thread, &run).map(Some)
        })
        .await?;
    let Some(turn) = turn else { return Ok(()) };
    let why = (status == "failed").then(|| {
        failure(
            "transport_error",
            Some("server_restarted"),
            "The server stopped while this was running.",
        )
    });
    let end = End {
        status,
        failure: why,
        turn: json!({ "turnTokenUsage": { "usageScope": "main_agent", "usageStatus": "unavailable", "hasSubagents": false } }),
        conversation: json!({}),
    };
    runs::finish(app, &turn, end, Vec::new()).await
}

/// Called once, before anyone can connect.
pub async fn recover(app: &App) -> Result<(), Failure> {
    let (lost, waiting) = app
        .db
        .write(|tx| {
            close_sessions(tx)?;
            let mut statement = tx.prepare(
                "SELECT r.payload_json FROM orchestration_v2_projection_runs r
                 JOIN orchestration_v2_projection_threads t USING (thread_id)
                 WHERE r.status IN ('preparing', 'starting', 'running', 'waiting') AND t.deleted_at IS NULL",
            )?;
            let runs: Vec<String> = statement.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?;
            let mut lost = Vec::new();
            for run in runs {
                let run: Value = serde_json::from_str(&run)?;
                lost.push((text(&run, "threadId").to_owned(), text(&run, "id").to_owned(), run["startedAt"].is_null()));
            }
            // Snapshots that were not taken, and threads whose next message never started.
            let mut statement = tx.prepare(
                "SELECT thread_id, json_extract(payload_json, '$.runId') FROM orchestration_v2_effect_outbox
                 WHERE effect_type = 'checkpoint.capture' AND status IN ('pending', 'running')",
            )?;
            let captures: Vec<(String, String)> = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<_, _>>()?;
            let mut waiting = Vec::new();
            for (thread, run) in captures {
                match get(tx, Table::Runs, &run)? {
                    Some(run) => waiting.push(turn_of(tx, &thread, &run)?),
                    None => work_done(tx, "checkpoint.capture", &run, Err("the run is gone"))?,
                }
            }
            Ok((lost, waiting))
        })
        .await?;
    for turn in waiting {
        runs::after(app, turn);
    }
    for (thread, run, not_begun) in lost {
        if not_begun {
            // The agent never saw it, so it can simply start now.
            let (id, name) = (thread.clone(), run.clone());
            app.db
                .write(move |tx| {
                    if let Some(mut run) = get(tx, Table::Runs, &name)? {
                        if run["status"] != "starting" {
                            let meta = json!({ "providerInstanceId": run["providerInstanceId"], "runId": run["id"], "nodeId": run["rootNodeId"] });
                            merge(&mut run, &json!({ "status": "starting" }));
                            events::append(tx, &id, None, vec![Event::new("run.updated", run, meta)])?;
                        }
                        leave_work(tx, &id, &format!("recovery:{name}"), "provider-turn.start", &name, &[])?;
                    }
                    Ok(())
                })
                .await?;
            runs::start(app, &thread, &run);
        } else {
            end_run(app, &thread, &run, "interrupted").await?;
        }
    }
    // Threads where only waiting messages are left.
    let threads: Vec<String> = app
        .db
        .read(|tx| {
            let mut statement = tx.prepare(
                "SELECT DISTINCT thread_id FROM orchestration_v2_projection_runs WHERE status = 'queued'",
            )?;
            Ok(statement.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?)
        })
        .await?;
    for thread in threads {
        runs::next(app, &thread).await?;
    }
    Ok(())
}

/// Programs of the last server are gone, whatever the records say.
fn close_sessions(tx: &rusqlite::Transaction) -> Result<(), Failure> {
    let mut statement = tx.prepare(
        "SELECT b.thread_id, s.payload_json FROM orchestration_v2_projection_provider_session_bindings b
         JOIN orchestration_v2_projection_provider_sessions s USING (provider_session_id)",
    )?;
    let sessions: Vec<(String, String)> = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (thread, session) in sessions {
        let mut session: Value = serde_json::from_str(&session)?;
        let now = time::now();
        let meta = json!({
            "driver": session["driver"], "providerInstanceId": session["providerInstanceId"], "cleanup": true,
        });
        let detached = json!({ "providerSessionId": session["id"], "detachedAt": now, "reason": "Server restarted." });
        merge(
            &mut session,
            &json!({ "status": "stopped", "updatedAt": now }),
        );
        if let Some(session) = session.as_object_mut() {
            session.remove("startupPhase");
        }
        let mut events = vec![
            Event::new("provider-session.updated", session, meta.clone()),
            Event::new("provider-session.detached", detached, meta.clone()),
        ];
        for mut request in list(tx, Table::Requests, &thread, "AND status = 'pending'")? {
            merge(
                &mut request,
                &json!({ "status": "cancelled", "resolvedAt": now }),
            );
            events.push(Event::new("runtime-request.updated", request, meta.clone()));
        }
        events::append(tx, &thread, None, events)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn reads_an_encoded_part_of_an_id() {
        assert_eq!(decode("turn%3Arun-attempt%3Aa%3A1"), "turn:run-attempt:a:1");
        assert_eq!(decode("100%"), "100%");
    }
}
