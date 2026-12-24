//! The smaller questions of the app about threads: titles, search, the archive, some parts of a
//! thread, and what a command prints while it runs.

use crate::App;
use crate::db::Failure;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::{failed, stream};
use crate::{shell, thread};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;

pub fn register(registry: &mut Registry) {
    registry.share(Arc::new(Outputs::default()));
    let read = "orchestration:read";
    registry.method("orchestration.getThreadProjection", read, parts);
    registry.method("orchestration.getThreadTitles", read, titles);
    registry.method("orchestration.searchThreads", read, search);
    registry.method(
        "orchestration.getArchivedShellSnapshot",
        read,
        |call| async move {
            let found = call.app.db.read(shell::archive).await?;
            Ok(Ok(found))
        },
    );
    registry.method("orchestration.subscribeCommandOutput", read, output);
    // This server makes no worktrees, so there is never one being set up.
    registry.method("subscribeWorktreeSetup", read, |call| async move {
        Ok(Ok(stream(&call.reply, "null".to_owned()).await))
    });
    registry.method(
        "worktreeSetup.cancel",
        "orchestration:operate",
        |_| async move { Ok(Ok(r#"{"cancelled":false}"#.to_owned())) },
    );
}

async fn parts(call: Call) -> Outcome {
    let id = call.text("threadId");
    let wanted: Vec<String> = call.payload["fields"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|field| field.as_str().map(str::to_owned))
        .collect();
    let thread_id = id.clone();
    let found = call
        .app
        .db
        .read(move |connection| {
            let wanted: Vec<&str> = wanted.iter().map(String::as_str).collect();
            thread::parts(connection, &thread_id, &wanted)
        })
        .await?;
    Ok(found.ok_or_else(|| {
        failed(json!({
            "_tag": "OrchestrationV2GetThreadProjectionError", "threadId": id,
            "message": format!("Failed to load orchestration V2 thread {id}"),
        }))
    }))
}

async fn titles(call: Call) -> Outcome {
    let ids = call.payload["threadIds"].to_string();
    let found = call
        .app
        .db
        .read(move |connection| {
            Ok(connection.query_row(
                "SELECT json_group_object(thread_id, json_extract(payload_json, '$.title'))
                 FROM orchestration_v2_projection_threads
                 WHERE deleted_at IS NULL AND thread_id IN (SELECT value FROM json_each(?1))",
                [ids],
                |row| row.get::<_, String>(0),
            )?)
        })
        .await?;
    Ok(Ok(found))
}

/// How many of the newest messages a search reads.
const SCANNED: i64 = 20_000;
const SNIPPET: usize = 238;

struct Hit {
    quality: f64,
    at: usize,
}

/// How well a message matches: every word has to be in it. The numbers are those of the original.
fn rate(text: &str, query: &str, words: &[&str]) -> Option<Hit> {
    let inside = |letter: Option<char>| letter.is_some_and(char::is_alphanumeric);
    let mut quality: f64 = 1.0;
    let mut first = usize::MAX;
    for word in words {
        let mut best: Option<(f64, usize)> = None;
        for (at, _) in text.match_indices(word) {
            let starts = !inside(text[..at].chars().next_back());
            let ends = !inside(text[at + word.len()..].chars().next());
            let worth = match (starts, ends) {
                (true, true) => 1.0,
                (true, false) => 0.8,
                _ => 0.3,
            };
            if best.is_none_or(|(known, _)| worth > known) {
                best = Some((worth, at));
            }
            if starts && ends {
                break;
            }
        }
        let (worth, at) = best?;
        quality = quality.min(worth);
        first = first.min(at);
    }
    if words.len() > 1
        && let Some(at) = text.find(query)
    {
        (quality, first) = (quality + 0.25, at);
    }
    Some(Hit { quality, at: first })
}

fn snippet(text: &str, at: usize) -> String {
    // The match has to be near the start, because a result shows one line.
    let mut start = at.min(text.len()).saturating_sub(24);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let from = &text[start..];
    let from = match from.find(char::is_whitespace).filter(|_| start > 0) {
        Some(space) if start + space < at => &from[space + 1..],
        _ => from,
    };
    let plain: String = from
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("**", "")
        .replace('`', "");
    let short: String = plain.chars().take(SNIPPET - 2).collect();
    let before = if start > 0 { "…" } else { "" };
    let after = if short.len() < plain.len() { "…" } else { "" };
    format!("{before}{short}{after}")
}

fn matches(
    connection: &Connection,
    query: &str,
    projects: &Value,
    limit: usize,
) -> Result<Vec<Value>, Failure> {
    let query = query.trim().to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let mut statement = connection.prepare_cached(
        "SELECT m.message_id, m.thread_id, t.project_id, m.role, json_extract(m.payload_json, '$.text'), m.created_at
         FROM orchestration_v2_projection_messages m
         JOIN orchestration_v2_projection_threads t USING (thread_id)
         WHERE t.deleted_at IS NULL AND m.role IN ('user', 'assistant')
           AND json_extract(m.payload_json, '$.notification') IS NULL
           AND (?1 IS NULL OR t.project_id IN (SELECT value FROM json_each(?1)))
         ORDER BY m.created_at DESC LIMIT ?2",
    )?;
    let projects = projects.is_array().then(|| projects.to_string());
    let mut rows = statement.query(rusqlite::params![projects, SCANNED])?;
    let mut found: Vec<(f64, Value)> = Vec::new();
    let mut places: HashMap<String, usize> = HashMap::new();
    while let Some(row) = rows.next()? {
        let text = row.get_ref(4)?.as_str_or_null()?.unwrap_or_default();
        let lower = text.to_lowercase();
        let Some(hit) = rate(&lower, &query, &words) else {
            continue;
        };
        let thread: String = row.get(1)?;
        if let Some(place) = places.get(&thread) {
            let (best, known) = &mut found[*place];
            known["hits"] = (known["hits"].as_i64().unwrap_or(1) + 1).into();
            if hit.quality <= *best {
                continue;
            }
            *best = hit.quality;
        } else {
            places.insert(thread.clone(), found.len());
            found.push((hit.quality, json!({ "hits": 1 })));
        }
        let (_, known) = &mut found[places[&thread]];
        let same = lower.len() == text.len();
        known["threadId"] = thread.into();
        known["projectId"] = row.get::<_, String>(2)?.into();
        known["source"] = row.get::<_, String>(3)?.into();
        known["snippet"] = snippet(text, if same { hit.at } else { 0 }).into();
        known["messageCreatedAt"] = row.get::<_, Option<String>>(5)?.into();
        known["quality"] = hit.quality.into();
        known["messageId"] = row.get::<_, String>(0)?.into();
    }
    // Newest first already, and a stable sort keeps that within one quality.
    found.sort_by(|one, other| other.0.total_cmp(&one.0));
    Ok(found.into_iter().take(limit).map(|(_, hit)| hit).collect())
}

async fn search(call: Call) -> Outcome {
    let query = call.text("query");
    let limit = call.payload["limit"].as_u64().unwrap_or(20).min(50) as usize;
    let projects = call.payload["projectIds"].clone();
    if call.payload["titlesOnly"] == true {
        return Ok(Ok(r#"{"matches":[]}"#.to_owned()));
    }
    let found = call
        .app
        .db
        .read(move |connection| matches(connection, &query, &projects, limit))
        .await?;
    Ok(Ok(json!({ "matches": found }).to_string()))
}

/// What commands print while they run. It is not stored: the finished command has it all.
#[derive(Default)]
pub struct Outputs(Mutex<HashMap<String, watch::Sender<Printed>>>);

#[derive(Clone, Default)]
struct Printed {
    tail: String,
    /// How much was printed before `tail`.
    dropped: usize,
}

const TAIL: usize = 64 * 1024;
/// At most this often, because a command can print thousands of lines a second.
const PAUSE: Duration = Duration::from_millis(100);

pub fn print(app: &App, item: &str, more: &str) {
    let outputs = app.shared::<Outputs>();
    let Ok(mut all) = outputs.0.lock() else {
        return;
    };
    let printed = all
        .entry(item.to_owned())
        .or_insert_with(|| watch::Sender::new(Printed::default()));
    printed.send_modify(|printed| {
        printed.tail.push_str(more);
        // Cut only now and then, so that a long output is not moved for every line.
        if printed.tail.len() > 2 * TAIL {
            let mut cut = printed.tail.len() - TAIL;
            while !printed.tail.is_char_boundary(cut) {
                cut += 1;
            }
            printed.tail.drain(..cut);
            printed.dropped += cut;
        }
    });
}

/// The command is over. Those who follow it read the stored output.
pub fn printed(app: &App, item: &str) {
    if let Ok(mut all) = app.shared::<Outputs>().0.lock() {
        all.remove(item);
    }
}

async fn output(call: Call) -> Outcome {
    let (thread_id, item_id) = (call.text("threadId"), call.text("itemId"));
    let mut told = false;
    loop {
        let live = call
            .app
            .shared::<Outputs>()
            .0
            .lock()
            .ok()
            .and_then(|all| Some(all.get(&item_id)?.subscribe()));
        if let Some(live) = live {
            told = true;
            if !follow(&call, live).await {
                return Ok(Ok("null".into()));
            }
        }
        let (thread_id, item_id) = (thread_id.clone(), item_id.clone());
        let item = call
            .app
            .db
            .read(move |connection| thread::turn_item(connection, &thread_id, &item_id))
            .await?;
        let item: Value = item
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or_default();
        let running = item["status"] == "running";
        if running && told {
            // The last words are stored a moment after the command ended. Claude's commands print
            // nothing until then.
            tokio::time::sleep(PAUSE).await;
            continue;
        }
        let words = item["output"].as_str().unwrap_or_default();
        let mut start = words.len().saturating_sub(TAIL);
        while !words.is_char_boundary(start) {
            start += 1;
        }
        let frame = json!({ "kind": "replace", "text": &words[start..], "truncated": start > 0, "running": running });
        if !call.reply.chunk(&frame.to_string()).await || !running {
            return Ok(Ok("null".into()));
        }
        told = true;
    }
}

/// Sends what a running command prints. `false` once the app does not listen any more.
async fn follow(call: &Call, mut live: watch::Receiver<Printed>) -> bool {
    let mut shown: Option<usize> = None;
    loop {
        let now = live.borrow_and_update().clone();
        let end = now.dropped + now.tail.len();
        let frame = match shown.filter(|shown| *shown >= now.dropped) {
            Some(shown) => {
                json!({ "kind": "append", "text": &now.tail[shown - now.dropped..], "truncated": now.dropped > 0, "running": true })
            }
            None => {
                json!({ "kind": "replace", "text": now.tail, "truncated": now.dropped > 0, "running": true })
            }
        };
        if shown != Some(end) && !call.reply.chunk(&frame.to_string()).await {
            return false;
        }
        shown = Some(end);
        tokio::time::sleep(PAUSE).await;
        if live.changed().await.is_err() {
            return true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_matches_as_the_original() {
        let quality = |text: &str, query: &str| {
            let words: Vec<&str> = query.split_whitespace().collect();
            rate(text, query, &words).map(|hit| hit.quality)
        };
        assert_eq!(quality("fix the login page", "login"), Some(1.0));
        assert_eq!(quality("fix the logins", "login"), Some(0.8));
        assert_eq!(quality("prelogin", "login"), Some(0.3));
        assert_eq!(quality("fix the login page", "login page"), Some(1.25));
        assert_eq!(quality("fix the login page", "login nothing"), None);
    }

    #[test]
    fn shows_the_match_near_the_start() {
        let text = format!("{} needle and more", "word ".repeat(100));
        assert_eq!(
            snippet(&text, text.find("needle").unwrap()),
            "…word word word word needle and more"
        );
        assert!(snippet(&"é".repeat(500), 300).chars().count() <= 240);
    }
}
