//! Ends agents that have nothing to do, as `ProviderSessionManager.ts` does: each program takes
//! a few hundred megabytes, and the next message opens the same conversation again.

use super::Core;
use super::commands::closed;
use super::events::{Table, list};
use crate::App;
use crate::db::Failure;
use crate::time;
use std::time::Duration;

const PAUSE: Duration = Duration::from_secs(20);
const IDLE: Duration = Duration::from_secs(120);
/// For the Codex program after its last thread left it, which already waited that long.
pub const UNUSED: Duration = Duration::from_secs(15);
/// Work in the background keeps an agent open, but not for ever.
const LONGEST: Duration = Duration::from_secs(4 * 60 * 60);

pub async fn close_idle_agents(app: App) {
    loop {
        tokio::time::sleep(PAUSE).await;
        let core = app.shared::<Core>();
        let slots: Vec<_> = {
            let slots = core.slots.lock().unwrap_or_else(|held| held.into_inner());
            slots
                .iter()
                .map(|(thread, slot)| (thread.clone(), slot.clone()))
                .collect()
        };
        for (thread, slot) in slots {
            // Whoever holds it is starting, stopping or ending the agent.
            let Ok(mut agent) = slot.try_lock() else {
                continue;
            };
            if agent.is_none() || !matches!(is_idle(&app, &thread).await, Ok(true)) {
                continue;
            }
            if let Some(agent) = agent.take() {
                agent.close().await;
                closed(&app, &thread).await;
            }
        }
        core.codex.close_idle().await;
    }
}

async fn is_idle(app: &App, thread: &str) -> Result<bool, Failure> {
    let thread = thread.to_owned();
    app.db
        .read(move |tx| {
            let runs = list(tx, Table::Runs, &thread, "ORDER BY ordinal DESC LIMIT 20")?;
            let busy = runs.iter().any(|run| {
                let waits = run["status"] == "queued" && run["queueHeld"] != true;
                waits
                    || run["status"].as_str().is_none_or(|status| {
                        matches!(status, "preparing" | "starting" | "running" | "waiting")
                    })
            });
            let ended = runs.iter().filter_map(|run| run["completedAt"].as_str());
            let ended = ended.filter_map(time::millis).max().unwrap_or(0);
            let quiet = time::now_ms() - ended;
            let works = list(tx, Table::ProviderThreads, &thread, "")?
                .iter()
                .any(|conversation| {
                    let tasks = conversation["pendingBackgroundTasks"].as_array();
                    tasks.is_some_and(|tasks| !tasks.is_empty())
                });
            let limit = if works { LONGEST } else { IDLE };
            Ok(!busy && quiet > limit.as_millis() as i64)
        })
        .await
}
