//! The accounts of Claude and Codex: whether their programs are there and signed in, and which
//! models they offer. The other agents of the original are not here, so they are not listed.

use super::claude::account;
use super::program::{self, Output, Program};
use super::runs::text;
use super::turn::merge;
use crate::App;
use crate::config::ConfigParts;
use crate::db::Failure;
use crate::registry::Registry;
use crate::time;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

/// Both made from what the original server says.
static CAPABILITIES: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("capabilities.json")).expect("valid JSON"));
static CLAUDE_MODELS: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("claude-models.json")).expect("valid JSON"));

const DRIVERS: [(&str, &str, &str); 2] = [
    ("codex", "Codex", ".codex"),
    ("claudeAgent", "Claude", ".claude"),
];

pub fn capabilities(driver: &str) -> Value {
    CAPABILITIES[driver].clone()
}

/// The kind of agent behind an account. Only the two built-in accounts are here.
pub fn driver_of(instance: &str) -> Option<&'static str> {
    DRIVERS
        .iter()
        .map(|(driver, ..)| *driver)
        .find(|driver| *driver == instance)
}

#[derive(Default)]
pub struct Providers {
    seen: Mutex<Vec<Value>>,
}

impl Providers {
    fn list(&self) -> Vec<Value> {
        self.seen
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .clone()
    }
}

pub fn register(registry: &mut Registry, config: &mut ConfigParts) {
    config.add(|app, _, config| {
        config["providers"] = json!(app.shared::<super::Core>().providers.list());
    });
    registry.method(
        "server.refreshProviders",
        "providers:manage",
        |call| async move {
            refresh(&call.app).await;
            let providers = call.app.shared::<super::Core>().providers.list();
            Ok(Ok(json!({ "providers": providers }).to_string()))
        },
    );
}

/// Looks at both programs and tells the open windows.
pub async fn refresh(app: &App) {
    let core = app.shared::<super::Core>();
    let looks = DRIVERS.map(|(driver, name, home)| look(app, driver, name, home));
    let found = futures_util::future::join_all(looks).await;
    let changed = {
        let mut seen = core
            .providers
            .seen
            .lock()
            .unwrap_or_else(|held| held.into_inner());
        let changed = *seen != found;
        seen.clone_from(&found);
        changed
    };
    if changed {
        app.config.send(&json!({
            "version": 1, "type": "providerStatuses", "payload": { "providers": found },
        }));
    }
}

async fn look(app: &App, driver: &str, name: &str, home: &str) -> Value {
    let settings = app.settings.get();
    let instance = &settings["providerInstances"][driver];
    let own = account(app, driver, driver);
    let enabled = instance["enabled"] != false && own["enabled"] != false;
    let folder = own["homePath"]
        .as_str()
        .filter(|path| !path.trim().is_empty())
        .map_or_else(
            || std::env::home_dir().unwrap_or_default().join(home),
            Into::into,
        );
    let group = if driver == "codex" { "codex" } else { "claude" };
    let mut out = json!({
        "instanceId": driver,
        "driver": driver,
        "displayName": instance["displayName"].as_str().unwrap_or(name),
        "continuation": { "groupKey": format!("{group}:home:{}", folder.display()) },
        "showInteractionModeToggle": true,
        "reportsContextWindow": true,
        "investigatesCheckout": true,
        "setup": { "canAuthenticate": false, "canInstall": false },
        "enabled": enabled,
        "installed": false,
        "version": null,
        "status": "disabled",
        "auth": { "status": "unknown" },
        "checkedAt": time::now(),
        "models": if driver == "claudeAgent" { CLAUDE_MODELS["models"].clone() } else { json!([]) },
        "slashCommands": [{ "name": "compact", "description": "Summarize the conversation and reduce context usage" }],
        "skills": [],
    });
    if !enabled {
        return out;
    }
    let default = if driver == "codex" { "codex" } else { "claude" };
    let binary = own["binaryPath"]
        .as_str()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .unwrap_or(default);
    let Some(program) = program::find(binary) else {
        merge(
            &mut out,
            &json!({
                "status": "error",
                "message": format!("{name} CLI (`{default}`) is not installed or not on PATH."),
            }),
        );
        return out;
    };
    out["installed"] = json!(true);
    let looked = tokio::time::timeout(Duration::from_secs(20), async {
        if driver == "codex" {
            codex(&program, &own).await
        } else {
            claude(&program, &own, &app.identity.data_dir).await
        }
    })
    .await;
    match looked {
        Ok(Ok(found)) => merge(&mut out, &found),
        Ok(Err(error)) => merge(
            &mut out,
            &json!({ "status": "error", "message": error.to_string() }),
        ),
        Err(_) => merge(
            &mut out,
            &json!({ "status": "warning", "message": format!("{name} did not answer in time.") }),
        ),
    }
    out
}

async fn version(program: &Path) -> Option<String> {
    let mut command = program::command(program);
    command.arg("--version");
    let (running, mut output) = Program::start(command).ok()?;
    let line = output.next_line().await.ok()??;
    running.kill().await;
    line.split_whitespace()
        .find(|word| word.starts_with(|first: char| first.is_ascii_digit()))
        .map(str::to_owned)
}

/// Reads lines until one of them answers.
async fn wait_for(output: &mut Output, is_it: impl Fn(&Value) -> bool) -> Result<Value, Failure> {
    while let Some(line) = output.next_line().await? {
        if let Ok(message) = serde_json::from_str::<Value>(&line)
            && is_it(&message)
        {
            return Ok(message);
        }
    }
    Err("The program ended before it answered.".into())
}

async fn claude(program: &Path, account: &Value, data_dir: &Path) -> Result<Value, Failure> {
    let version = version(program).await;
    let mut command = program::command(program);
    command
        .current_dir(data_dir)
        .args([
            "--output-format",
            "stream-json",
            "--verbose",
            "--input-format",
            "stream-json",
        ])
        .args([
            "--strict-mcp-config",
            "--no-session-persistence",
            "--settings",
            r#"{"disableAllHooks":true}"#,
        ])
        .env_remove("CLAUDECODE");
    if let Some(home) = account["homePath"]
        .as_str()
        .filter(|home| !home.trim().is_empty())
    {
        command.env("CLAUDE_CONFIG_DIR", home);
    }
    let (running, mut output) = Program::start(command)?;
    running.send(&json!({
        "type": "control_request", "request_id": "look", "request": { "subtype": "initialize" },
    }));
    let answer = wait_for(&mut output, |message| message["type"] == "control_response").await;
    running.kill().await;
    let answer = answer.map_err(|error| {
        let complaint = running.complaint();
        complaint
            .lines()
            .last()
            .filter(|line| !line.is_empty())
            .map_or(error, |line| line.to_owned().into())
    })?;
    let answer = &answer["response"]["response"];
    let who = &answer["account"];
    let kind = who["subscriptionType"]
        .as_str()
        .or_else(|| who["apiKeySource"].as_str())
        .filter(|kind| *kind != "none");
    let signed_in = kind.is_some() || who["email"].is_string();
    let mut commands: Vec<Value> = answer["commands"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|command| command["name"].is_string())
        .map(|command| {
            let mut out = json!({ "name": command["name"], "description": command["description"].as_str().unwrap_or_default() });
            if let Some(hint) = command["argumentHint"].as_str().filter(|hint| !hint.is_empty()) {
                out["input"] = json!({ "hint": hint });
            }
            out
        })
        .collect();
    if !commands.iter().any(|command| command["name"] == "compact") {
        commands.insert(0, json!({ "name": "compact", "description": "Summarize the conversation and reduce context usage" }));
    }
    let mut out = json!({
        "version": version,
        "status": if signed_in { "ready" } else { "error" },
        "auth": if signed_in {
            json!({ "status": "authenticated", "type": kind, "label": kind.map(|kind| format!("{kind} Subscription")), "email": who["email"] })
        } else {
            json!({ "status": "unauthenticated" })
        },
        "slashCommands": commands,
        "updateRequiredModels": [],
    });
    if !signed_in {
        out["message"] = json!("Claude is not signed in. Run `claude` in a terminal and sign in.");
    }
    if let Some(auth) = out["auth"].as_object_mut() {
        auth.retain(|_, value| !value.is_null());
    }
    Ok(out)
}

fn effort_name(effort: &str) -> String {
    match effort {
        "xhigh" => "Extra High".to_owned(),
        other => other
            .chars()
            .enumerate()
            .map(|(index, letter)| {
                if index == 0 {
                    letter.to_ascii_uppercase()
                } else {
                    letter
                }
            })
            .collect(),
    }
}

fn codex_model(model: &Value) -> Value {
    let default = model["defaultReasoningEffort"].as_str().unwrap_or("medium");
    let options: Vec<Value> = model["supportedReasoningEfforts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|effort| effort["reasoningEffort"].as_str())
        .map(|effort| {
            let mut out = json!({ "id": effort, "label": effort_name(effort) });
            if effort == default {
                out["isDefault"] = json!(true);
            }
            out
        })
        .collect();
    let mut descriptors = Vec::new();
    if !options.is_empty() {
        descriptors.push(json!({
            "id": "reasoningEffort", "label": "Reasoning", "type": "select", "options": options, "currentValue": default,
        }));
    }
    let mut out = json!({
        "slug": model["model"], "name": model["displayName"], "isCustom": false,
        "capabilities": { "optionDescriptors": descriptors },
    });
    if model["isDefault"] == true {
        out["isDefault"] = json!(true);
    }
    out
}

async fn codex(program: &Path, account: &Value) -> Result<Value, Failure> {
    let version = version(program).await;
    let mut command = program::command(program);
    command.args(["app-server", "-c", "thread_unload_delay_secs=0"]);
    if let Some(home) = account["homePath"]
        .as_str()
        .filter(|home| !home.trim().is_empty())
    {
        command.env("CODEX_HOME", home);
    }
    let (running, mut output) = Program::start(command)?;
    running.send(&json!({ "id": 1, "method": "initialize", "params": {
        "capabilities": { "experimentalApi": true },
        "clientInfo": { "name": "Slop Factory", "title": "Slop Factory", "version": env!("CARGO_PKG_VERSION") },
    }}));
    let looked = async {
        wait_for(&mut output, |message| message["id"] == 1).await?;
        running.send(&json!({ "method": "initialized" }));
        running.send(&json!({ "id": 2, "method": "account/read", "params": {} }));
        let who = wait_for(&mut output, |message| message["id"] == 2).await?;
        running.send(&json!({ "id": 3, "method": "model/list", "params": {} }));
        let models = wait_for(&mut output, |message| message["id"] == 3).await?;
        Ok::<_, Failure>((who, models))
    }
    .await;
    running.kill().await;
    let (who, models) = looked?;
    let who = &who["result"];
    let signed_in = who["account"].is_object() || who["requiresOpenaiAuth"] == false;
    let models: Vec<Value> = models["result"]["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|model| model["hidden"] != true)
        .map(codex_model)
        .collect();
    let kind = text(&who["account"], "type");
    let label = match (kind, who["account"]["planType"].as_str()) {
        ("chatgpt", Some(plan)) => format!("ChatGPT {} Subscription", effort_name(plan)),
        ("apiKey", _) => "OpenAI API Key".to_owned(),
        _ => kind.to_owned(),
    };
    let mut out = json!({
        "version": version,
        "status": if signed_in { "ready" } else { "error" },
        "models": models,
        "auth": { "status": if signed_in { "authenticated" } else { "unauthenticated" } },
        "updateRequiredModels": [],
    });
    if signed_in && !kind.is_empty() {
        merge(&mut out["auth"], &json!({ "type": kind, "label": label }));
        if who["account"]["email"].is_string() {
            out["auth"]["email"] = who["account"]["email"].clone();
        }
    }
    if !signed_in {
        out["message"] = json!("Codex is not signed in. Run `codex login` in a terminal.");
    }
    Ok(out)
}
