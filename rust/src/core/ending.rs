//! Whether a reply that ended normally did what was asked. An agent ends its turn in the same way
//! when it is done, when it asks something and when it gives up, so a small model reads the end of
//! the reply. The window shows only what is done under "Recently done".
//!
//! The answer is in `ending` of the thread, with the run it is about. It says nothing about a
//! later run, so nothing has to remove it.

use super::Core;
use super::events::{self, Event, Table, get};
use super::runs::text;
use super::titles::{shorten, small_text};
use crate::App;
use crate::db::Failure;
use crate::{shell, time};
use rusqlite::{Connection, Transaction};
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use std::time::Duration;

/// The row says "Checking" until then.
const LIMIT: Duration = Duration::from_secs(45);
/// A finished run wakes this at once. The pause is for what was missed.
const PAUSE: Duration = Duration::from_secs(60);
const AT_ONCE: usize = 3;
/// What ended before this and was read is not worth a model. That is all from before this existed.
const OLD_MS: i64 = 60 * 60 * 1000;
const MOST_ASKED: usize = 2_000;
const MOST_SAID: usize = 6_000;
const LONGEST_WHY: usize = 60;

struct Ended {
    thread: String,
    run: String,
    is_old: bool,
    /// What the person asked last, and what the agent said last after it.
    said: Option<(String, String)>,
}

pub async fn judge_endings(app: App) {
    let core = app.shared::<Core>();
    loop {
        if let Err(error) = judge_all(&app).await {
            eprintln!("how replies ended could not be stored: {error}");
        }
        tokio::select! {
            () = core.ended.notified() => {}
            () = tokio::time::sleep(PAUSE) => {}
        }
    }
}

async fn judge_all(app: &App) -> Result<(), Failure> {
    let waiting = app.db.read(|tx| waiting(tx, time::now_ms())).await?;
    for some in waiting.chunks(AT_ONCE) {
        let judging = some.iter().map(|ended| judge(app, ended));
        for judged in futures_util::future::join_all(judging).await {
            judged?;
        }
    }
    Ok(())
}

async fn judge(app: &App, ended: &Ended) -> Result<(), Failure> {
    let (kind, why) = match &ended.said {
        _ if ended.is_old => ("done", String::new()),
        None => ("unknown", String::new()),
        Some((asked, said)) => ask(app, asked, said).await.unwrap_or_else(|_| {
            // The reason can repeat what the thread is about.
            eprintln!("a model could not say how a reply ended");
            ("unknown", String::new())
        }),
    };
    let (thread, run) = (ended.thread.clone(), ended.run.clone());
    let core = app.shared::<Core>();
    app.db
        .write(move |tx| {
            if core.stopping.load(Ordering::Acquire) {
                return Ok(());
            }
            store(tx, &thread, &run, kind, &why)
        })
        .await
}

async fn ask(app: &App, asked: &str, said: &str) -> Result<(&'static str, String), String> {
    let prompt = format!(
        include_str!("ending.txt"),
        message = shorten(asked.trim(), MOST_ASKED),
        reply = shorten(said.trim(), MOST_SAID),
    );
    let schema = json!({
        "type": "object", "additionalProperties": false, "required": ["kind", "why"],
        "properties": {
            "kind": { "type": "string", "enum": ["done", "asks", "unfinished"] },
            "why": { "type": "string" },
        },
    });
    let asking = small_text(app, &Value::Null, &prompt, &schema, "thread_ending");
    let made = tokio::time::timeout(LIMIT, asking).await;
    let made = made.map_err(|_| "The model did not answer in time.".to_owned())??;
    Ok(read(&made))
}

/// What the model said, as the window can show it.
fn read(made: &Value) -> (&'static str, String) {
    let kind = match made["kind"].as_str() {
        Some("done") => return ("done", String::new()),
        Some("asks") => "asks",
        Some("unfinished") => "unfinished",
        _ => return ("unknown", String::new()),
    };
    let words = made["why"].as_str().unwrap_or_default().split_whitespace();
    let why = words.collect::<Vec<_>>().join(" ");
    let why = why.trim_end_matches('.');
    if why.chars().count() <= LONGEST_WHY {
        return (kind, why.to_owned());
    }
    let short: String = why.chars().take(LONGEST_WHY - 1).collect();
    (kind, format!("{}…", short.trim_end()))
}

/// Threads in the list whose last run ended normally, while nobody knows yet how it left the work.
fn waiting(tx: &Connection, now: i64) -> Result<Vec<Ended>, Failure> {
    let rows = shell::threads(
        tx,
        "AND t.archived_at IS NULL AND latest.status = 'completed'
           AND coalesce(json_extract(t.payload_json, '$.settledOverride'), '') <> 'settled'
           AND coalesce(json_extract(t.payload_json, '$.lineage.relationshipToParent'), '') <> 'subagent'
           AND coalesce(json_extract(t.payload_json, '$.lineage.sideChat'), 0) <> 1
           AND coalesce(json_extract(t.payload_json, '$.ending.runId'), '') <> latest.run_id
         ORDER BY latest.completed_at DESC",
        &[],
    )?;
    let mut out = Vec::new();
    for row in rows {
        let row: Value = serde_json::from_str(&row)?;
        let at = |name: &str| row[name].as_str().and_then(time::millis);
        let (ended, visited) = (at("latestRunCompletedAt"), at("lastVisitedAt"));
        let is_old = ended.is_some_and(|ended| {
            ended < now - OLD_MS && visited.is_some_and(|visited| visited >= ended)
        });
        let thread = text(&row, "id").to_owned();
        out.push(Ended {
            said: if is_old { None } else { said(tx, &thread)? },
            run: text(&row, "latestRunId").to_owned(),
            thread,
            is_old,
        });
    }
    Ok(out)
}

fn said(tx: &Connection, thread: &str) -> Result<Option<(String, String)>, Failure> {
    let mut statement = tx.prepare_cached(
        "SELECT role, coalesce(json_extract(payload_json, '$.text'), '')
         FROM orchestration_v2_projection_messages
         WHERE thread_id = ?1 AND role IN ('user', 'assistant') AND streaming = 0
           AND json_extract(payload_json, '$.notification') IS NULL
         ORDER BY created_at DESC, rowid DESC",
    )?;
    let mut rows = statement.query([thread])?;
    let mut reply = None;
    while let Some(row) = rows.next()? {
        let (role, words): (String, String) = (row.get(0)?, row.get(1)?);
        if role == "user" {
            return Ok(reply.map(|reply| (words, reply)));
        }
        if reply.is_none() && !words.trim().is_empty() {
            reply = Some(words);
        }
    }
    Ok(None)
}

/// Writes it down, unless the thread went on meanwhile.
fn store(tx: &Transaction, id: &str, run: &str, kind: &str, why: &str) -> Result<(), Failure> {
    let row = shell::threads(tx, "AND t.thread_id = ?1", &[&id])?;
    let Some(row) = row.first() else {
        return Ok(());
    };
    if serde_json::from_str::<Value>(row)?["latestRunId"] != run {
        return Ok(());
    }
    let Some(mut thread) = get(tx, Table::Threads, id)? else {
        return Ok(());
    };
    thread["ending"] = json!({ "runId": run, "kind": kind, "why": why });
    let meta = json!({ "providerInstanceId": thread["providerInstanceId"] });
    let event = Event::new("thread.metadata-updated", thread, meta);
    events::append(tx, id, None, vec![event]).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tests::{database, thread};
    use rusqlite::params;

    #[test]
    fn reads_what_a_model_says() {
        let said = |kind: &str, why: &str| read(&json!({ "kind": kind, "why": why }));
        assert_eq!(
            said("asks", " update\nnow? "),
            ("asks", "update now?".into())
        );
        assert_eq!(
            said("unfinished", "tests not run."),
            ("unfinished", "tests not run".into())
        );
        assert_eq!(said("done", "all of it"), ("done", String::new()));
        assert_eq!(said("maybe", "x"), ("unknown", String::new()));
        assert_eq!(
            said("asks", &"é".repeat(200)).1.chars().count(),
            LONGEST_WHY
        );
    }

    #[test]
    fn a_reply_is_judged_once_and_only_while_it_is_the_last() {
        let (folder, mut connection) = database();
        let now = time::now_ms();
        let run = |connection: &Connection, id: &str, thread: &str, ordinal: i64, ended: i64| {
            connection
                .execute(
                    "INSERT INTO orchestration_v2_projection_runs (run_id, thread_id, ordinal,
                       provider, status, requested_at, completed_at, payload_json)
                     VALUES (?1, ?2, ?3, '', 'completed', 'a', ?4, '{}')",
                    params![id, thread, ordinal, time::iso(ended)],
                )
                .unwrap();
        };
        let say = |connection: &Connection, id: i64, thread: &str, role: &str, text: &str| {
            connection
                .execute(
                    "INSERT INTO orchestration_v2_projection_messages (message_id, thread_id, role,
                       streaming, created_at, updated_at, payload_json)
                     VALUES (?1, ?2, ?3, 0, ?4, ?4, ?5)",
                    params![
                        format!("m{id}"),
                        thread,
                        role,
                        time::iso(id * 1000),
                        json!({ "text": text }).to_string()
                    ],
                )
                .unwrap();
        };
        for id in ["new", "read", "side"] {
            thread(&connection, id, (id == "side").then_some("new"));
            run(&connection, &format!("{id}-1"), id, 1, now - 2 * OLD_MS);
        }
        // The columns come from the record, and none of these can be empty.
        connection
            .execute(
                "UPDATE orchestration_v2_projection_threads SET payload_json = json_set(payload_json,
                   '$.projectId', 'p', '$.providerInstanceId', 'i', '$.runtimeMode', 'auto',
                   '$.interactionMode', 'default', '$.createdAt', 'a')",
                [],
            )
            .unwrap();
        connection
            .execute(
                "UPDATE orchestration_v2_projection_threads SET payload_json =
                   json_set(payload_json, '$.lastVisitedAt', ?1) WHERE thread_id = 'read'",
                [time::iso(now)],
            )
            .unwrap();
        say(&connection, 1, "new", "user", "Fix it");
        say(&connection, 2, "new", "assistant", "I look first.");
        say(&connection, 3, "new", "assistant", "Shall I go on?");
        let found = |connection: &Connection| {
            let mut found = waiting(connection, now).unwrap();
            found.sort_by(|a, b| a.thread.cmp(&b.thread));
            found
        };
        let all = found(&connection);
        // A helper of another thread has no row, so nobody asks about it.
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].thread.as_str(), all[0].is_old), ("new", false));
        let said = Some(("Fix it".into(), "Shall I go on?".into()));
        assert_eq!(all[0].said, said);
        assert_eq!((all[1].thread.as_str(), all[1].is_old), ("read", true));

        let tx = connection.transaction().unwrap();
        store(&tx, "new", "new-0", "done", "").unwrap();
        store(&tx, "read", "read-1", "done", "").unwrap();
        tx.commit().unwrap();
        // The first was about a run that is not the last one.
        assert_eq!(found(&connection).len(), 1);
        let tx = connection.transaction().unwrap();
        store(&tx, "new", "new-1", "asks", "go on?").unwrap();
        tx.commit().unwrap();
        assert!(found(&connection).is_empty());
        let row = shell::threads(&connection, "AND t.thread_id = 'new'", &[]).unwrap();
        let row: Value = serde_json::from_str(&row[0]).unwrap();
        assert_eq!(row["ending"]["why"], "go on?");
        assert_eq!(row["updatedAt"], "a");

        // The next reply is a new question.
        run(&connection, "new-2", "new", 2, now);
        assert_eq!(found(&connection)[0].run, "new-2");
        drop(connection);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
