//! What an agent left running while it goes on or rests: a command, a watch on something, a helper.
//! The conversation holds the list, and every app shows it.

use super::events::{Event, Table, get, list};
use super::runs::text;
use super::turn::{Turn, merge};
use crate::App;
use crate::db::Failure;
use crate::time;
use rusqlite::Connection;
use serde_json::{Value, json};

/// The field of a conversation with the list.
pub const FIELD: &str = "pendingBackgroundTasks";

/// Takes in a message of Claude about such work, and says whether the list is another one now.
/// `tool` gives the name and the input of the call that began it.
pub fn heard<'a>(
    tasks: &mut Vec<Value>,
    message: &Value,
    run: Option<&str>,
    tool: impl Fn(&str) -> Option<(&'a str, &'a Value)>,
) -> bool {
    match text(message, "subtype") {
        // Always the whole list.
        "background_tasks_changed" => {
            let listed = message["tasks"].as_array().into_iter().flatten();
            let now: Vec<Value> = listed
                .filter(|entry| entry["ambient"] != true && !text(entry, "task_id").is_empty())
                .map(|entry| {
                    let known = tasks.iter().find(|task| task["taskId"] == entry["task_id"]);
                    known.cloned().unwrap_or_else(|| listed_task(entry, run))
                })
                .collect();
            let other = now != *tasks;
            *tasks = now;
            other
        }
        // It comes after the list, and names the call.
        "task_started" => {
            let call = text(message, "tool_use_id");
            let Some(task) = tasks
                .iter_mut()
                .find(|task| task["taskId"] == message["task_id"])
            else {
                return false;
            };
            let Some((name, input)) = tool(call) else {
                return false;
            };
            let before = task.clone();
            task["nativeItemId"] = json!(call);
            if name == "Monitor" {
                task["kind"] = json!("monitor");
            }
            if let Some(command) = input["command"].as_str() {
                task["command"] = json!(command);
            }
            *task != before
        }
        _ => false,
    }
}

fn listed_task(entry: &Value, run: Option<&str>) -> Value {
    let kind = match text(entry, "task_type") {
        "local_bash" => "command",
        "local_agent" | "remote_agent" | "in_process_teammate" => "subagent",
        kind if kind.starts_with("monitor") => "monitor",
        _ => "background_task",
    };
    let mut task = json!({ "taskId": entry["task_id"], "kind": kind });
    let since = entry["start_time"].as_i64().map(time::iso);
    task["startedAt"] = json!(since.unwrap_or_else(time::now));
    if let Some(about) = entry["description"].as_str().filter(|it| !it.is_empty()) {
        task["description"] = json!(about);
    }
    if let Some(run) = run {
        task["runId"] = json!(run);
    }
    task
}

/// Writes the list into the conversation of this turn.
pub async fn keep(app: &App, turn: &Turn, tasks: &[Value]) -> Result<(), Failure> {
    let (conversation, tasks) = (turn.provider_thread.clone(), tasks.to_vec());
    let stored = app
        .db
        .read(move |tx| get(tx, Table::ProviderThreads, &conversation))
        .await?;
    let Some(mut stored) = stored.filter(|stored| !same(&stored[FIELD], &tasks)) else {
        return Ok(());
    };
    merge(
        &mut stored,
        &json!({ FIELD: tasks, "updatedAt": time::now() }),
    );
    let meta = json!({ "driver": turn.driver, "providerInstanceId": turn.instance });
    let event = Event::new("provider-thread.updated", stored, meta);
    super::store(app, &turn.thread, vec![event]).await
}

/// The lists of a thread whose agent is gone, emptied.
pub fn left_nothing(tx: &Connection, thread: &str) -> Result<Vec<Event>, Failure> {
    let busy = "AND json_array_length(payload_json, '$.pendingBackgroundTasks') > 0";
    let found = list(tx, Table::ProviderThreads, thread, busy)?;
    let emptied = found.into_iter().map(|mut conversation| {
        merge(&mut conversation, &json!({ FIELD: [], "updatedAt": time::now() }));
        let meta = json!({ "driver": conversation["driver"], "providerInstanceId": conversation["providerInstanceId"] });
        Event::new("provider-thread.updated", conversation, meta)
    });
    Ok(emptied.collect())
}

fn same(stored: &Value, tasks: &[Value]) -> bool {
    match stored.as_array() {
        Some(stored) => stored == tasks,
        None => tasks.is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_what_claude_says_about_its_background_work() {
        // As Claude Code 2.1.358 writes it.
        let entry = |id: &str, kind: &str, about: &str| json!({ "task_id": id, "run_id": "r", "task_type": kind, "description": about, "start_time": 1_798_779_267_612_i64 });
        let list = |tasks: Value| json!({ "type": "system", "subtype": "background_tasks_changed", "tasks": tasks });
        let started = |id: &str, call: &str| json!({ "type": "system", "subtype": "task_started", "task_id": id, "tool_use_id": call, "is_backgrounded": true });
        let bash = json!({ "command": "npm run dev", "run_in_background": true });
        let watch = json!({ "command": "tail -f log", "description": "Errors" });
        let tool = |call: &str| match call {
            "t1" => Some(("Bash", &bash)),
            "t2" => Some(("Monitor", &watch)),
            _ => None,
        };
        let mut tasks = Vec::new();
        let first = entry("a", "local_bash", "Dev server");
        assert!(heard(&mut tasks, &list(json!([first])), Some("run"), tool));
        assert_eq!(tasks[0]["kind"], "command");
        assert_eq!(tasks[0]["startedAt"], "2027-01-01T04:54:27.612Z");
        assert!(tasks[0]["command"].is_null());
        assert!(heard(&mut tasks, &started("a", "t1"), Some("run"), tool));
        assert_eq!(tasks[0]["command"], "npm run dev");
        // A watch is a command to Claude, and only its call says more.
        let mut hidden = entry("h", "local_agent", "Tidy up");
        hidden["ambient"] = json!(true);
        let both = list(json!([
            first,
            entry("b", "local_bash", "Errors"),
            entry("c", "local_agent", "Look around"),
            hidden,
        ]));
        assert!(heard(&mut tasks, &both, Some("run 2"), tool));
        assert!(heard(&mut tasks, &started("b", "t2"), Some("run 2"), tool));
        assert!(!heard(&mut tasks, &started("c", "t3"), Some("run 2"), tool));
        let kinds: Vec<_> = tasks.iter().map(|task| text(task, "kind")).collect();
        assert_eq!(kinds, ["command", "monitor", "subagent"]);
        assert_eq!(tasks[0]["command"], "npm run dev", "what is known stays");
        assert_eq!(
            (&tasks[0]["runId"], &tasks[1]["runId"]),
            (&json!("run"), &json!("run 2"))
        );
        assert!(
            !heard(&mut tasks, &both, Some("run 3"), tool),
            "nothing new"
        );
        assert!(heard(&mut tasks, &list(json!([])), None, tool));
        assert!(tasks.is_empty());
    }
}
