//! The rest of the server: what the web app and the agents use beside threads, files and the
//! terminal. Each part has a module that registers the methods it answers.

pub mod agent_tools;
pub mod checkpoints;
mod memory;
mod paths;
pub mod permissions;
pub mod process;
mod shell_command;
pub mod thread_lookups;
mod upstream;

use crate::registry::{Call, Outcome, Registry};
use serde::de::DeserializeOwned;
use serde_json::Value;

pub fn register(registry: &mut Registry) {
    agent_tools::register(registry);
    checkpoints::register(registry);
    memory::register(registry);
    shell_command::register(registry);
    thread_lookups::register(registry);
    upstream::register(registry);
}

/// Registers a method with the permission the original gives it. A method without one stops the
/// server at its start, so none can be offered unguarded by mistake.
fn offer<F, R>(registry: &mut Registry, method: &'static str, run: F)
where
    F: Fn(Call) -> R + Send + Sync + 'static,
    R: Future<Output = Outcome> + Send + 'static,
{
    let scope = permissions::of_method(method).expect("a permission for every method");
    let scopes = move |payload: &Value| permissions::of_call(method, scope, payload);
    registry.method_with_scopes(method, scopes, run);
}

/// The answer to input that does not fit its method.
fn invalid() -> Value {
    crate::rpc::defect("Invalid input.")
}

/// The input as its type. Everything the original refuses must be refused here too.
fn input<T: DeserializeOwned>(payload: &Value) -> Result<T, Value> {
    T::deserialize(payload).map_err(|_| invalid())
}

/// Runs Git in a folder. `Err` is what Git said, for the person.
pub async fn run_git(cwd: &std::path::Path, arguments: &[&str]) -> Result<String, String> {
    let mut command = process::command("git", cwd);
    crate::files::own_repository(&mut command);
    command.args(arguments).env("GIT_TERMINAL_PROMPT", "0");
    let limits = process::Limits {
        time: std::time::Duration::from_secs(120),
        bytes: 1024 * 1024,
    };
    match process::run(command, None, limits).await {
        Ok(Some(done)) if done.code == Some(0) => Ok(done.text().trim().to_owned()),
        Ok(Some(done)) => Err(done.error_text().trim().to_owned()),
        Ok(None) => Err("Git took too long.".to_owned()),
        Err(error) => Err(format!("Git could not run: {error}")),
    }
}
