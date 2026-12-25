//! The accounts of Claude and Codex: whether their programs are there and signed in, and which
//! models they offer. The other agents of the original are not here, so they are not listed.

use super::accounts::{self, Account};
use super::models;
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

/// Made from what the original server says.
static CAPABILITIES: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("capabilities.json")).expect("valid JSON"));

pub fn capabilities(driver: &str) -> Value {
    CAPABILITIES[driver].clone()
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

/// The model to ask Codex for: the chosen one, or the usual one when this account does not have it.
pub fn codex_model_for(app: &App, account: &Account, wanted: &str) -> String {
    let seen = app.shared::<super::Core>().providers.list();
    let models = seen
        .iter()
        .find(|provider| provider["instanceId"] == account.id.as_str())
        .and_then(|provider| provider["models"].as_array())
        .cloned()
        .unwrap_or_default();
    if models.is_empty() || models.iter().any(|model| model["slug"] == wanted) {
        return wanted.to_owned();
    }
    let usual = models.iter().find(|model| model["isDefault"] == true);
    text(usual.unwrap_or(&models[0]), "slug").to_owned()
}

pub fn register(registry: &mut Registry, config: &mut ConfigParts) {
    config.add(|app, _, config| {
        config["providers"] = json!(app.shared::<super::Core>().providers.list());
    });
    registry.method(
        "server.refreshProviders",
        "orchestration:read",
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
    let accounts = accounts::known(app);
    let looks = accounts.iter().map(|account| look(app, account));
    let mut found = futures_util::future::join_all(looks).await;
    found.extend(others(&app.settings.get()));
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

/// Accounts of agents that this server cannot run. They say so, and the settings keep them.
fn others(settings: &Value) -> Vec<Value> {
    let why = "The Rust server runs only Claude and Codex.";
    let instances = settings["providerInstances"]
        .as_object()
        .into_iter()
        .flatten();
    instances
        .filter(|(_, value)| {
            value["driver"] != accounts::CODEX && value["driver"] != accounts::CLAUDE
        })
        .map(|(id, value)| {
            json!({
                "instanceId": id,
                "driver": value["driver"],
                "displayName": value["displayName"].as_str().unwrap_or(text(value, "driver")),
                "enabled": false,
                "installed": false,
                "version": null,
                "status": "disabled",
                "auth": { "status": "unknown" },
                "checkedAt": "1970-01-01T00:00:00.000Z",
                "message": why,
                "availability": "unavailable",
                "unavailableReason": why,
                "models": [],
                "slashCommands": [],
                "skills": [],
            })
        })
        .collect()
}

async fn look(app: &App, account: &Account) -> Value {
    let (driver, enabled) = (account.driver, account.enabled);
    let home = if driver == "codex" {
        ".codex"
    } else {
        ".claude"
    };
    let folder = account
        .home
        .clone()
        .unwrap_or_else(|| std::env::home_dir().unwrap_or_default().join(home));
    let group = if driver == "codex" { "codex" } else { "claude" };
    let mut out = json!({
        "instanceId": account.id,
        "driver": driver,
        "displayName": account.name,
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
        "models": models_of(account, None, &[]),
        "slashCommands": [{ "name": "compact", "description": "Summarize the conversation and reduce context usage" }],
        "skills": [],
    });
    if !enabled {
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
    let looked = tokio::time::timeout(Duration::from_secs(20), async {
        if driver == "codex" {
            codex(&program, account).await
        } else {
            claude(&program, account, &app.identity.data_dir).await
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
            &json!({ "status": "warning", "message": format!("{} did not answer in time.", account.name) }),
        ),
    }
    out
}

/// The models an account offers, with the person's own at the end.
fn models_of(account: &Account, version: Option<&str>, listed: &[Value]) -> Vec<Value> {
    let mut models = if account.driver == accounts::CLAUDE {
        models::list(version)
    } else {
        listed.to_vec()
    };
    for custom in &account.custom_models {
        let slug = custom.as_str().or(custom["slug"].as_str());
        if let Some(slug) = slug.filter(|slug| !models.iter().any(|model| model["slug"] == *slug)) {
            let name = custom["name"].as_str().unwrap_or(slug);
            models.push(
                json!({ "slug": slug, "name": name, "isCustom": true, "capabilities": null }),
            );
        }
    }
    models
}

pub async fn version(program: &Path, account: &Account) -> Option<String> {
    let mut command = program::command(program);
    command.arg("--version");
    account.prepare(&mut command);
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

async fn claude(program: &Path, account: &Account, data_dir: &Path) -> Result<Value, Failure> {
    let version = version(program, account).await;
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
        ]);
    account.prepare(&mut command);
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
        "models": models_of(account, version.as_deref(), &[]),
        "version": version,
        "status": if signed_in { "ready" } else { "error" },
        "auth": if signed_in {
            json!({ "status": "authenticated", "type": kind, "label": kind.map(claude_plan), "email": who["email"] })
        } else {
            json!({ "status": "unauthenticated" })
        },
        "slashCommands": commands,
        "updateRequiredModels": [],
    });
    if !signed_in {
        out["message"] = json!("Claude is not signed in. Run `claude` in a terminal and sign in.");
    }
    let newer = models::too_new(out["version"].as_str());
    if let (Some(first), true) = (newer.first(), out["message"].is_null()) {
        out["message"] = json!(format!(
            "Claude Code v{} is too old for {}. Upgrade to v{} or newer to access it.",
            text(&out, "version"),
            text(first, "name"),
            text(first, "minVersion"),
        ));
    }
    out["updateRequiredModels"] = json!(newer);
    if let Some(auth) = out["auth"].as_object_mut() {
        auth.retain(|_, value| !value.is_null());
    }
    Ok(out)
}

/// The plans under the names that people know. As `codexPlanLabel`.
fn codex_plan(plan: &str) -> String {
    let name = match plan {
        "free" => "Free",
        "go" => "Go",
        "plus" => "Plus",
        "pro" => "Pro 200",
        "prolite" => "Pro 100",
        "promax" => "Pro 500",
        "self_serve_business_prolite" => "Business Premium",
        "team" | "self_serve_business_usage_based" | "business" => "Business",
        "ent26" | "enterprise_cbp_automation" | "enterprise_cbp_usage_based" | "enterprise" => {
            "Enterprise"
        }
        "edu" | "edu_plus" | "edu_pro" => "Edu",
        _ => return "ChatGPT Subscription".to_owned(),
    };
    format!("ChatGPT {name} Subscription")
}

/// As `formatClaudeSubscriptionAuthLabel`.
fn claude_plan(plan: &str) -> String {
    let plain: String = plan
        .to_lowercase()
        .chars()
        .filter(|letter| !letter.is_whitespace() && !"_-".contains(*letter))
        .collect();
    let name = match plain.as_str() {
        "claudemaxsubscription" | "claudemax5xsubscription" | "max" | "maxplan" | "max5" => "Max",
        "claudemax20xsubscription" | "max20" => "Ultra",
        "claudeenterprisesubscription" => "Enterprise",
        "claudeteamsubscription" => "Team",
        "claudeprosubscription" => "Pro",
        "claudefreesubscription" => "Free",
        _ => {
            let words = plan.split([' ', '_', '-']).filter(|word| !word.is_empty());
            let words: Vec<_> = words
                .map(|word| effort_name(&word.to_lowercase()))
                .collect();
            let name = words.join(" ");
            return match (plain.starts_with("claude"), plain.ends_with("subscription")) {
                (true, true) => name,
                (true, false) => format!("{name} Subscription"),
                (false, true) => format!("Claude {name}"),
                (false, false) => format!("Claude {name} Subscription"),
            };
        }
    };
    format!("Claude {name} Subscription")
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

/// How fast a model answers, when there is a choice. An older Codex gives only the names.
fn speeds(model: &Value) -> Option<Value> {
    let named = |id: &str| json!({ "id": id, "name": if id == "fast" { "Fast" } else { id } });
    let tiers = model["serviceTiers"].as_array().cloned();
    let tiers = tiers.filter(|tiers| !tiers.is_empty()).or_else(|| {
        let old = model["additionalSpeedTiers"].as_array()?;
        Some(old.iter().filter_map(Value::as_str).map(named).collect())
    })?;
    if tiers.is_empty() {
        return None;
    }
    let default = model["defaultServiceTier"].as_str();
    let default = default.filter(|id| tiers.iter().any(|tier| tier["id"] == *id));
    let default = default.unwrap_or("default");
    let mut options = vec![json!({ "id": "default", "label": "Standard" })];
    options.extend(tiers.iter().map(|tier| {
        let mut out = json!({ "id": tier["id"], "label": tier["name"] });
        let about = if tier["id"] == "ultrafast" {
            "Even faster, more expensive"
        } else {
            text(tier, "description")
        };
        if !about.is_empty() {
            out["description"] = json!(about);
        }
        out
    }));
    for option in &mut options {
        if option["id"] == default {
            option["isDefault"] = json!(true);
        }
    }
    Some(json!({
        "id": "serviceTier", "label": "Service Tier", "type": "select", "options": options, "currentValue": default,
    }))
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
    descriptors.extend(speeds(model));
    let mut out = json!({
        "slug": model["model"], "name": model["displayName"], "isCustom": false,
        "capabilities": { "optionDescriptors": descriptors },
    });
    if model["isDefault"] == true {
        out["isDefault"] = json!(true);
    }
    out
}

async fn codex(program: &Path, account: &Account) -> Result<Value, Failure> {
    let version = version(program, account).await;
    let mut command = program::command(program);
    command.args(["app-server", "-c", "thread_unload_delay_secs=0"]);
    account.prepare(&mut command);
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
        ("chatgpt", plan) => codex_plan(plan.unwrap_or_default()),
        ("apiKey", _) => "OpenAI API Key".to_owned(),
        ("amazonBedrock", _) => "Amazon Bedrock".to_owned(),
        ("gcp", _) => "Google Cloud Vertex AI".to_owned(),
        _ => kind.to_owned(),
    };
    let mut out = json!({
        "version": version,
        "status": if signed_in { "ready" } else { "error" },
        "models": models_of(account, None, &models),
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
