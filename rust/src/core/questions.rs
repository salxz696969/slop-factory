//! The smaller questions of the app about threads: search in messages, some parts of a thread, and
//! what a command prints while it runs.

use crate::App;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::{failed, stream};
use crate::thread;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;

pub fn register(registry: &mut Registry) {
    registry.share(Arc::new(Outputs::default()));
    let read = "orchestration:read";
    registry.method("orchestration.getThreadProjection", read, parts);
    registry.method("orchestration.searchThreads", read, search);
    registry.method("orchestration.subscribeCommandOutput", read, output);
    // A worktree is ready before the launch answers here, so there is no progress to follow.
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

async fn search(call: Call) -> Outcome {
    let query = call.text("query");
    let limit = call.payload["limit"].as_u64().unwrap_or(50).min(50) as usize;
    let projects = call.payload["projectIds"].clone();
    let titles_only = call.payload["titlesOnly"] == true;
    let older = call.payload["olderSettledBefore"]
        .as_str()
        .map(str::to_owned);
    let answer = call
        .app
        .db
        .read(move |connection| {
            let now = crate::time::now_ms();
            let found = if titles_only {
                Vec::new()
            } else {
                crate::message_search::find(connection, &query, &projects, limit, now)?
            };
            let Some(before) = older else {
                return Ok(json!({ "matches": found }).to_string());
            };
            // The app does not have the older threads of the Archive, so their rows come along.
            let threads = found.iter().filter_map(|one| one["threadId"].as_str());
            let threads: Vec<String> = threads.map(str::to_owned).collect();
            let (sequence, rows) = crate::extra::thread_lookups::older_found(
                connection, &query, &before, &projects, &threads,
            )?;
            Ok(format!(
                r#"{{"matches":{},"snapshotSequence":{sequence},"threads":[{}]}}"#,
                Value::from(found),
                rows.join(",")
            ))
        })
        .await?;
    Ok(Ok(answer))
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
