//! A look at an agent that speaks the Agent Client Protocol: whether it is there and signed in, and what it offers.

use super::accounts::Account;
use super::acp::{self, Heard, Line, Refused, SIGNED_OUT};
use super::acp_offer::Offer;
use super::program::{self, Program};
use super::runs::text;
use super::turn::merge;
use crate::App;
use crate::agents;
use crate::extra::process;
use crate::time;
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;
use tokio::time::timeout;

const WHOLE: Duration = Duration::from_secs(60);
/// How long after a session began its commands may come.
const COMMANDS: Duration = Duration::from_millis(1500);

/// The account as the app shows it.
pub async fn provider(app: &App, account: &Account) -> Value {
    let mut out = json!({
        "instanceId": account.id,
        "driver": account.driver,
        "displayName": account.name,
        "enabled": account.enabled,
        "installed": false,
        "version": null,
        "status": "disabled",
        "auth": { "status": "unknown" },
        "checkedAt": time::now(),
        "models": [],
        "slashCommands": [],
        "skills": [],
        "showInteractionModeToggle": true,
        "reportsContextWindow": true,
        "investigatesCheckout": true,
        "setup": { "canAuthenticate": false, "canInstall": false },
        "continuation": { "groupKey": format!("{}:{}", account.driver, account.id) },
    });
    if !account.enabled {
        return out;
    }
    let program = match account.program() {
        Ok(program) => program,
        Err(message) => {
            merge(&mut out, &json!({ "status": "error", "message": message }));
            return out;
        }
    };
    out["installed"] = json!(true);
    let folder = app.identity.data_dir.join("caches").join("agent-look");
    let looked = timeout(WHOLE, async {
        tokio::join!(version(&program, account), look(&program, account, &folder))
    });
    let who = account.agent_name();
    let (number, seen) = match looked.await {
        Ok((number, seen)) => (number, seen),
        Err(_) => (None, Err(format!("{who} did not answer in time."))),
    };
    out["version"] = json!(number);
    match seen {
        Ok(seen) => {
            merge(&mut out, &json!({ "status": "ready" }));
            merge(&mut out, &seen);
        }
        Err(message) => merge(&mut out, &json!({ "status": "error", "message": message })),
    }
    out
}

async fn version(program: &Path, account: &Account) -> Option<String> {
    if account.driver == agents::OTHER {
        return None;
    }
    let mut command = program::command(program);
    account.prepare(&mut command);
    command.arg("--version").current_dir(std::env::home_dir()?);
    let limits = process::Limits {
        time: Duration::from_secs(10),
        bytes: 16 * 1024,
    };
    let done = process::run_whole(command, None, limits).await.ok()??;
    let said = done.text();
    let number = |word: &str| -> Option<String> {
        let word = word.trim_start_matches('v');
        let begins = word.starts_with(|letter: char| letter.is_ascii_digit());
        (begins && word.contains('.')).then(|| word.trim_end_matches([',', ')', '.']).to_owned())
    };
    said.split_whitespace().find_map(number)
}

/// The ways to sign in that this app can go: the agent's own, or its program in a terminal.
fn ways(account: &Account, init: &Value) -> Vec<Value> {
    let offered = init["authMethods"].as_array().into_iter().flatten();
    let mut all: Vec<Value> = offered
        .filter(|one| matches!(text(one, "type"), "" | "agent" | "terminal"))
        .map(|one| {
            json!({
                "id": one["id"], "name": one["name"], "description": one["description"],
                "type": "agent", "terminal": one["type"] == "terminal", "args": one["args"], "env": one["env"],
            })
        })
        .collect();
    let login = agents::of(account.driver).map_or(&[][..], |agent| agent.login);
    if all.is_empty() && !login.is_empty() {
        all.push(json!({
            "id": "login", "name": account.agent_name(), "description": null, "type": "agent",
            "terminal": true, "own": true, "args": login,
        }));
    }
    all
}

async fn look(program: &Path, account: &Account, folder: &Path) -> Result<Value, String> {
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let cwd = folder.to_string_lossy().into_owned();
    let command = acp::build_command(program, account, &cwd, false);
    let (program, mut output) = Program::start(command).map_err(|error| error.to_string())?;
    let mut next_id = 1;
    let mut line = Line {
        who: account.agent_name(),
        program: &program,
        heard: &mut output,
        next_id: &mut next_id,
    };
    let seen = ask(&mut line, account, &cwd).await;
    program.kill().await;
    seen
}

async fn ask<H: Heard>(
    line: &mut Line<'_, H>,
    account: &Account,
    cwd: &str,
) -> Result<Value, String> {
    const SOON: Duration = Duration::from_secs(30);
    let init = line.hello().await.map_err(|error| error.to_string())?;
    let can = &init["agentCapabilities"];
    let methods = ways(account, &init);
    let mut out = json!({
        "auth": { "status": "authenticated", "canLogout": can["auth"]["logout"].is_object()
            || agents::of(account.driver).is_some_and(|agent| !agent.logout.is_empty()) },
        "setup": { "canAuthenticate": !methods.is_empty(), "canInstall": false, "methods": methods },
    });
    if can["auth"]["status"].is_object()
        && let Ok(said) = line.ask("auth/status", json!({}), SOON).await
    {
        let accounts = said["accounts"].as_array().into_iter().flatten();
        let mut accounts = accounts.collect::<Vec<_>>();
        accounts.sort_by_key(|one| one["active"] != true);
        if let Some(first) = accounts.first() {
            for name in ["label", "email"] {
                if first[name].is_string() {
                    out["auth"][name] = first[name].clone();
                }
            }
        }
        if said["state"] == "unauthenticated" {
            return Ok(signed_out(out));
        }
    }
    let place = json!({ "cwd": cwd, "mcpServers": [] });
    // Asking for the options alone leaves no empty conversation behind.
    let only_options = can["sessionCapabilities"]["options"].is_object();
    let method = if only_options {
        "session/options"
    } else {
        "session/new"
    };
    let answer = match line.ask(method, place, SOON).await {
        Ok(answer) => answer,
        Err(Refused::Agent(error)) if error["code"] == SIGNED_OUT => return Ok(signed_out(out)),
        Err(refused) => {
            // Without a sign-in some agents only say that something went wrong.
            let words = refused.words(line.who);
            let lower = words.to_lowercase();
            if [
                "log in",
                "login",
                "sign in",
                "authenticat",
                "api key",
                "unauthorized",
            ]
            .iter()
            .any(|word| lower.contains(word))
            {
                return Ok(signed_out(out));
            }
            return Err(words);
        }
    };
    out["models"] = json!(Offer::read(false, &answer).listed());
    if let Some(session) = answer["sessionId"].as_str() {
        out["slashCommands"] = json!(commands(line).await);
        let session = json!({ "sessionId": session });
        for what in ["close", "delete"] {
            if can["sessionCapabilities"][what].is_object() {
                let method = format!("session/{what}");
                let _ = line.ask(&method, session.clone(), COMMANDS).await;
            }
        }
    }
    Ok(out)
}

fn signed_out(mut seen: Value) -> Value {
    seen["auth"] = json!({ "status": "unauthenticated" });
    seen["status"] = json!("error");
    seen["message"] = json!("Sign in to use it.");
    seen
}

/// The commands that an agent tells of right after a session began.
async fn commands<H: Heard>(line: &mut Line<'_, H>) -> Vec<Value> {
    let found = timeout(COMMANDS, async {
        while let Ok(Some(message)) = line.heard.message().await {
            let update = &message["params"]["update"];
            if update["sessionUpdate"] == "available_commands_update" {
                return update["availableCommands"].clone();
            }
        }
        Value::Null
    });
    let found = found.await.unwrap_or_default();
    let all = found.as_array().into_iter().flatten();
    all.filter(|one| one["name"].is_string())
        .map(|one| {
            let mut command = json!({ "name": one["name"], "description": one["description"] });
            if let Some(hint) = one["input"]["hint"].as_str() {
                command["input"] = json!({ "hint": hint });
            }
            command
        })
        .collect()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::core::accounts;
    use std::os::unix::fs::PermissionsExt;

    /// An agent in a few lines of shell, which answers by the name of the method.
    async fn seen(new_session: &str) -> Result<Value, String> {
        let folder = std::env::temp_dir().join(format!("slop-acp-{}", time::uuid()));
        std::fs::create_dir(&folder).unwrap();
        let program = folder.join("agent");
        let script = format!(
            r#"#!/bin/sh
echo 'welcome, this is no JSON'
while read -r line; do
  id=$(printf '%s' "$line" | sed 's/.*"id":\([0-9]*\).*/\1/')
  case "$line" in
    *'"initialize"'*) echo '{{"jsonrpc":"2.0","id":'$id',"result":{{"protocolVersion":1,"agentCapabilities":{{}},"authMethods":[{{"id":"web","name":"Browser"}},{{"id":"key","name":"Key","type":"env_var"}}]}}}}' ;;
    *'"session/new"'*) echo '{{"jsonrpc":"2.0","id":'$id',{new_session}}}'
      echo '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s","update":{{"sessionUpdate":"available_commands_update","availableCommands":[{{"name":"review","description":"Look","input":{{"hint":"what"}}}}]}}}}}}' ;;
  esac
done
"#
        );
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let settings = json!({ "providerInstances": { "mine": {
            "driver": "copilot", "config": { "binaryPath": program } } } });
        let account = accounts::all(&settings).pop().unwrap();
        assert_eq!((account.driver, &*account.name), ("copilot", "Copilot"));
        let seen = look(&program, &account, &folder).await;
        std::fs::remove_dir_all(&folder).unwrap();
        seen
    }

    #[tokio::test]
    async fn sees_what_an_agent_offers() {
        let seen = seen(r#""result":{"sessionId":"s"}"#).await.unwrap();
        assert_eq!(seen["auth"]["status"], "authenticated");
        assert_eq!(seen["models"][0]["slug"], "default");
        assert_eq!(seen["slashCommands"][0]["input"]["hint"], "what");
        let methods = seen["setup"]["methods"].as_array().unwrap();
        assert_eq!((methods.len(), &methods[0]["id"]), (1, &json!("web")));
    }

    #[tokio::test]
    async fn sees_that_nobody_is_signed_in() {
        let seen = seen(r#""error":{"code":-32000,"message":"Authentication required"}"#);
        let seen = seen.await.unwrap();
        assert_eq!(seen["auth"]["status"], "unauthenticated");
        assert_eq!(seen["setup"]["canAuthenticate"], true);
    }
}
