//! Threads that do something: commands from the app, runs, and the agents that carry them out.
//!
//! A command only decides and stores (`commands.rs`). What it leads to outside the database, such
//! as starting an agent, happens afterwards, for one thread in one order (`runs.rs`). What an
//! agent reports comes back through the same writer (`events.rs`).

pub mod accounts;
mod acp;
mod acp_offer;
mod acp_probe;
mod background;
mod branch_names;
pub mod claude;
mod claude_end;
mod clones;
mod codex;
mod commands;
mod context_size;
mod ending;
pub mod events;
mod export;
mod feedback;
mod find;
mod fork;
mod google;
mod handoff;
mod idle;
mod ids;
mod installs;
mod launch;
mod limited;
mod limits;
mod models;
pub mod moves;
mod narration;
pub mod program;
pub use program::provide_cli;
pub mod projects;
mod prompt;
pub mod providers;
mod questions;
mod recovery;
mod reset_credits;
mod rewind;
mod runs;
mod settle;
mod shadow_home;
mod signin;
mod streaming;
mod titles;
pub mod turn;

use crate::App;
use crate::config::ConfigParts;
use crate::db::Failure;
use crate::registry::Registry;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub use ending::judge_endings;
pub use idle::close_idle_agents;
pub use limited::{follow_limited_threads, for_new_thread};
pub use providers::{
    keep_looking as follow_accounts, refresh as refresh_providers, refresh_changed,
};
pub use recovery::{recover, stop};
pub use settle::settle_quiet_threads;
pub use titles::{small_text, small_text_has_room};
pub use turn::{merge as merge_fields, merge_deep};

/// Whether an agent works on a reply now. Nothing when that cannot be read.
pub async fn is_working(app: &App) -> Option<bool> {
    const WORKING: &str = "SELECT EXISTS (SELECT 1 FROM orchestration_v2_projection_runs
        WHERE status IN ('preparing', 'starting', 'running'))";
    let read = app
        .db
        .read(|tx| Ok(tx.query_row(WORKING, [], |row| row.get(0))?));
    read.await.ok()
}

/// The agent of a thread.
#[derive(Clone)]
enum Agent {
    Acp(Arc<acp::Session>),
    Claude(Arc<claude::Session>),
    Codex(Arc<codex::Conversation>),
}

impl Agent {
    /// Hands over a message while a turn runs. `false` when there is no turn any more.
    async fn steer(&self, app: &App, message: &Value) -> Result<bool, Failure> {
        match self {
            Agent::Acp(session) => session.steer(app, message).await,
            Agent::Claude(session) => session.steer(app, message).await,
            Agent::Codex(conversation) => conversation.steer(app, message).await,
        }
    }

    /// Lets the agent read at once what waits for its next step. `false` when it cannot.
    async fn read_now(&self) -> bool {
        match self {
            Agent::Claude(session) => session.read_now().await,
            // Codex has no way to leave a command running and go on.
            Agent::Codex(_) | Agent::Acp(_) => false,
        }
    }

    /// `Ok(true)` when the agent no longer has this steer. `Ok(false)` when it already read it.
    async fn withdraw(&self, app: &App, message: &str) -> Result<bool, Failure> {
        match self {
            Agent::Claude(session) => session.withdraw(app, message).await,
            // An accepted steer cannot be dropped. Hiding it would leave the agent to read it.
            Agent::Codex(_) => Err("Codex cannot take a steer back once it is sent.".into()),
            Agent::Acp(_) => Err("This agent cannot take a steer back once it is sent.".into()),
        }
    }

    /// `false` when the agent did not confirm that it stopped.
    async fn stop(&self, app: &App) -> bool {
        match self {
            Agent::Acp(session) => session.stop().await,
            Agent::Claude(session) => {
                session.stop(app).await;
                true
            }
            Agent::Codex(conversation) => conversation.stop().await,
        }
    }

    /// Answers something the agent asked. `false` when it no longer waits for it.
    async fn answer(&self, request: &str, answer: &Value) -> bool {
        match self {
            Agent::Acp(session) => session.answer(request, answer),
            Agent::Claude(session) => session.answer(request, answer).await,
            Agent::Codex(conversation) => conversation.answer(request, answer).await,
        }
    }

    async fn rename(&self, title: &str) {
        match self {
            Agent::Acp(_) => {}
            Agent::Claude(session) => session.rename(title),
            Agent::Codex(conversation) => conversation.rename(title).await,
        }
    }

    fn account(&self) -> &str {
        match self {
            Agent::Acp(session) => &session.instance,
            Agent::Claude(session) => session.account(),
            Agent::Codex(conversation) => conversation.account(),
        }
    }

    async fn close(&self) {
        match self {
            Agent::Acp(session) => session.close().await,
            Agent::Claude(session) => session.close().await,
            Agent::Codex(conversation) => conversation.close().await,
        }
    }
}

/// The agent of a thread. Whoever starts, steers, stops or ends it holds this, so for one thread
/// these never overlap.
type Slot = Arc<tokio::sync::Mutex<Option<Agent>>>;

#[derive(Default)]
pub struct Core {
    slots: Mutex<HashMap<String, Slot>>,
    codex: codex::Programs,
    providers: providers::Providers,
    stopping: AtomicBool,
    /// A run ended, so there is a reply to judge.
    ended: tokio::sync::Notify,
}

impl Core {
    fn slot(&self, thread: &str) -> Slot {
        let mut slots = self.slots.lock().unwrap_or_else(|held| held.into_inner());
        slots.entry(thread.to_owned()).or_default().clone()
    }

    fn forget(&self, thread: &str) {
        let mut slots = self.slots.lock().unwrap_or_else(|held| held.into_inner());
        slots.remove(thread);
    }

    /// Ends every agent, for when the server stops.
    pub async fn close(&self) {
        let slots: Vec<Slot> = {
            let mut slots = self.slots.lock().unwrap_or_else(|held| held.into_inner());
            slots.drain().map(|(_, slot)| slot).collect()
        };
        let closing = slots.into_iter().map(|slot| async move {
            if let Some(agent) = slot.lock().await.take() {
                agent.close().await;
            }
        });
        futures_util::future::join_all(closing).await;
        self.codex.close().await;
    }
}

/// Stops and ends all agents of some accounts, whose sign-in changes.
async fn leave(app: &App, accounts: &[String]) {
    let core = app.shared::<Core>();
    let slots: Vec<(String, Slot)> = {
        let slots = core.slots.lock().unwrap_or_else(|held| held.into_inner());
        let all = slots.iter();
        all.map(|(thread, slot)| (thread.clone(), slot.clone()))
            .collect()
    };
    for (thread, slot) in slots {
        let agent = slot.lock().await;
        let is_one = |agent: &Agent| accounts.iter().any(|id| id == agent.account());
        if agent.as_ref().is_some_and(is_one) {
            drop(agent);
            commands::leave(app, &thread).await;
        }
    }
    core.codex.forget(accounts).await;
}

pub fn register(registry: &mut Registry, config: &mut ConfigParts) {
    registry.share(Arc::new(Core::default()));
    commands::register(registry);
    launch::register(registry);
    moves::register(registry);
    projects::register(registry);
    clones::register(registry, config);
    providers::register(registry, config);
    signin::register(registry);
    installs::register(registry);
    reset_credits::register(registry);
    feedback::register(registry);
    questions::register(registry);
    export::register(registry);
    find::register(registry);
    narration::register(registry);
}

/// What an agent may do without asking. Any other word must never start one.
fn is_access_mode(mode: &str) -> bool {
    matches!(
        mode,
        "approval-required" | "auto-accept-edits" | "auto" | "full-access"
    )
}

fn is_interaction_mode(mode: &str) -> bool {
    matches!(mode, "default" | "plan")
}

const UNKNOWN_MODE: &str = "This thread has an unknown access mode. Choose another one.";

/// Stores events of a thread that no command asked for.
async fn store(app: &App, thread: &str, events: Vec<events::Event>) -> Result<(), Failure> {
    // Once the server stops, the records say that the turn was cut off, and that has to stay.
    if events.is_empty() || app.shared::<Core>().stopping.load(Ordering::Acquire) {
        return Ok(());
    }
    let thread = thread.to_owned();
    app.db
        .write(move |tx| events::append(tx, &thread, None, events).map(|_| ()))
        .await
}
