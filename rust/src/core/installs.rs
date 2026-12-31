//! The list of agents with those that this computer has, and installing one with the command of its maker.

use super::program;
use crate::agents::{self, Agent, OTHER};
use crate::extra::process;
use crate::registry::{Call, Registry};
use crate::rpc::failed;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const LONGEST: Duration = Duration::from_secs(15 * 60);

/// The agents that are being installed now.
#[derive(Default)]
struct Installs(Mutex<HashSet<&'static str>>);

pub fn register(registry: &mut Registry) {
    registry.share(Arc::new(Installs::default()));
    registry.method("agents.list", "orchestration:read", |_| async {
        let all = tokio::task::spawn_blocking(list).await?;
        Ok(Ok(all.to_string()))
    });
    registry.lasting("agents.install", "providers:manage", |call| async move {
        let driver = call.text("driver");
        let done = install(&call, &driver).await;
        Ok(done.map(|()| "null".to_owned()).map_err(|detail| {
            failed(json!({
                "_tag": "ProviderSetupError", "instanceId": driver, "operation": "install", "detail": detail,
            }))
        }))
    });
}

fn list() -> Value {
    let all = agents::ALL.iter().filter(|agent| agent.driver != OTHER);
    all.map(|agent| {
        json!({
            "driver": agent.driver, "installed": program::find(agent.binary).is_some(),
            "install": agent.install_here(), "page": agent.page,
        })
    })
    .collect()
}

async fn install(call: &Call, driver: &str) -> Result<(), String> {
    let agent = agents::of(driver).ok_or("This agent is not known.")?;
    let command = agent
        .install_here()
        .ok_or_else(|| format!("{} can only be installed from its page.", agent.name))?;
    needs(command)?;
    let installs = call.app.shared::<Installs>();
    let held = || installs.0.lock().unwrap_or_else(|held| held.into_inner());
    if !held().insert(agent.driver) {
        return Err(format!("{} is being installed already.", agent.name));
    }
    let done = run(agent, command).await;
    held().remove(agent.driver);
    done?;
    super::providers::look_at_driver(&call.app, agent.driver).await;
    Ok(())
}

/// Says what is missing before a command fails with words that nobody understands.
fn needs(command: &str) -> Result<(), String> {
    let missing = |tool: &str| command.starts_with(tool) && program::find(tool).is_none();
    if missing("npm") {
        return Err("Install Node.js from nodejs.org first, then try again.".to_owned());
    }
    if missing("winget") {
        return Err("Install App Installer from the Microsoft Store first.".to_owned());
    }
    Ok(())
}

async fn run(agent: &Agent, command: &str) -> Result<(), String> {
    let home = std::env::home_dir().unwrap_or_default();
    let mut shell = if cfg!(windows) {
        let mut shell = process::command("powershell.exe", &home);
        shell.args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            command,
        ]);
        shell
    } else {
        let mut shell = process::command("/bin/bash", &home);
        // Without this a download that fails would count as done.
        shell.args(["-c", &format!("set -o pipefail; {command}")]);
        shell
    };
    // Installers ask nothing when they see that nobody can answer.
    shell.env("CI", "1").env("NONINTERACTIVE", "1");
    let limits = process::Limits {
        time: LONGEST,
        bytes: 256 * 1024,
    };
    let done = process::run_whole(shell, None, limits).await;
    let name = agent.name;
    let done = done
        .map_err(|_| format!("Could not start to install {name}."))?
        .ok_or_else(|| format!("Installing {name} took too long."))?;
    if done.code != Some(0) {
        let said = done.error_text() + "\n" + &done.text();
        return Err(why(name, &said));
    }
    if program::find(agent.binary).is_none() {
        return Err(format!(
            "{name} was installed, but its program was not found. Restart Slop Factory."
        ));
    }
    Ok(())
}

/// The line of an installer that says most about a failure.
fn why(name: &str, said: &str) -> String {
    if said.contains("EACCES") || said.to_lowercase().contains("permission denied") {
        return format!("{name} may not be installed there. Run its command in a terminal.");
    }
    let lines = said.lines().map(str::trim).filter(|line| !line.is_empty());
    let lines: Vec<&str> = lines.collect();
    let tells = |line: &&&str| line.to_lowercase().contains("error");
    match lines.iter().find(tells).or(lines.last()) {
        Some(line) => {
            let short: String = line.chars().take(200).collect();
            format!("{name} could not be installed: {short}")
        }
        None => format!("{name} could not be installed."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_why_an_install_failed() {
        assert!(why("Qwen", "npm error code EACCES\nmore").contains("in a terminal"));
        let words = why("Qwen", "Downloading\nerror: no such host\nbye\n");
        assert_eq!(words, "Qwen could not be installed: error: no such host");
        assert_eq!(why("Qwen", "\n"), "Qwen could not be installed.");
    }

    #[test]
    fn lists_every_agent_but_the_one_that_the_person_describes() {
        let list = list();
        assert_eq!(list.as_array().unwrap().len(), agents::ALL.len() - 1);
        assert!(list[0]["installed"].is_boolean() && list[0]["page"].is_string());
    }
}
