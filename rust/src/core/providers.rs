//! Installed agents, their sign-in status and available models.

use super::accounts::{self, Account};
use super::context_size;
use super::limits;
use super::models;
use super::program::{self, Output, Program};
use super::reset_credits;
use super::runs::text;
use super::turn::merge;
use crate::App;
use crate::config::ConfigParts;
use crate::db::Failure;
use crate::registry::Registry;
use crate::time;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Made from what the original server says.
static CAPABILITIES: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("capabilities.json")).expect("valid JSON"));

pub fn capabilities(driver: &str) -> Value {
    // All agents of the same protocol can do the same here.
    let driver = match CAPABILITIES[driver].is_null() {
        true => accounts::GOOGLE,
        false => driver,
    };
    CAPABILITIES[driver].clone()
}

#[derive(Default)]
pub struct Providers {
    seen: Mutex<Vec<Value>>,
    /// The model of Claude that has a limit of its own, by account.
    own_models: Mutex<HashMap<String, String>>,
    /// When a Claude that works was asked last for its limits, and how often since then without a useful answer.
    asked: Mutex<HashMap<String, (Instant, u32)>>,
}

impl Providers {
    fn seen(&self) -> MutexGuard<'_, Vec<Value>> {
        self.seen.lock().unwrap_or_else(|held| held.into_inner())
    }

    fn list(&self) -> Vec<Value> {
        self.seen().clone()
    }

    pub fn all(&self) -> Vec<Value> {
        self.list()
    }

    /// What the app gets. Every account of an agent that knows its limits has a command for them.
    fn shown(&self) -> Vec<Value> {
        let mut list = self.list();
        let knows = |one: &&Value| one["enabled"] == true && one["usageLimits"].is_object();
        let drivers: Vec<Value> = list
            .iter()
            .filter(knows)
            .map(|one| one["driver"].clone())
            .collect();
        for one in list
            .iter_mut()
            .filter(|one| drivers.contains(&one["driver"]))
        {
            if let Some(commands) = one["slashCommands"].as_array_mut() {
                commands.retain(|command| command["name"] != "usage-limits");
                commands.push(json!({
                    "name": "usage-limits", "description": "Show this provider's usage limits",
                }));
            }
        }
        list
    }

    fn own_models(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.own_models
            .lock()
            .unwrap_or_else(|held| held.into_inner())
    }

    fn asked(&self) -> MutexGuard<'_, HashMap<String, (Instant, u32)>> {
        self.asked.lock().unwrap_or_else(|held| held.into_inner())
    }
}

fn tell(app: &App) {
    let providers = app.shared::<super::Core>().providers.shown();
    app.config.send(&json!({
        "version": 1, "type": "providerStatuses", "payload": { "providers": providers },
    }));
}

/// An agent said while it worked how much of its plan is used.
pub fn limits_changed(app: &App, account: &str, windows: Vec<Value>) {
    let core = app.shared::<super::Core>();
    let changed = {
        let mut seen = core.providers.seen();
        let provider = seen.iter_mut().find(|one| one["instanceId"] == account);
        let changed = provider.and_then(|one| {
            let limits = limits::changed(&one["usageLimits"], windows)?;
            one["usageLimits"] = limits;
            Some(())
        });
        changed.is_some()
    };
    if changed {
        tell(app);
    }
}

/// The same from Claude, in its own words.
pub fn claude_limits(app: &App, account: &str, info: &Value) {
    let own = app
        .shared::<super::Core>()
        .providers
        .own_models()
        .get(account)
        .cloned();
    limits_changed(app, account, limits::claude_event(info, own.as_deref()));
}

/// Whether to ask a Claude that works for its limits now. All programs of an account share the time.
pub fn asks_usage(app: &App, account: &str, is_end: bool) -> bool {
    let core = app.shared::<super::Core>();
    let providers = &core.providers;
    let has_none = providers.seen().iter().any(|one| {
        one["instanceId"] == account && one["usageLimits"]["unavailable"]["reason"] == "unsupported"
    });
    if has_none {
        return false;
    }
    let mut asked = providers.asked();
    let failures = match asked.get(account) {
        Some((at, failures)) if at.elapsed() < limits::wait(*failures, is_end) => return false,
        Some((_, failures)) => *failures,
        None => 0,
    };
    asked.insert(account.to_owned(), (Instant::now(), failures));
    true
}

/// The answer of a Claude that works.
pub fn claude_usage(app: &App, account: &str, response: &Value) {
    let core = app.shared::<super::Core>();
    let providers = &core.providers;
    let answer = (response["subtype"] == "success").then_some(&response["response"]);
    let mut now = limits::of_claude(answer);
    let useful = now["unavailable"].is_null();
    if let Some((_, failures)) = providers.asked().get_mut(account) {
        *failures = if useful {
            0
        } else {
            failures.saturating_add(1)
        };
    }
    if !useful {
        return;
    }
    if let Some(model) = limits::own_model(answer) {
        providers.own_models().insert(account.to_owned(), model);
    }
    let changed = {
        let mut seen = providers.seen();
        let provider = seen.iter_mut().find(|one| one["instanceId"] == account);
        provider.is_some_and(|one| {
            let before = one["usageLimits"].take();
            // Only a whole look reads these.
            if before["resetCredits"].is_object() {
                now["resetCredits"] = before["resetCredits"].clone();
            }
            let changed = before["windows"] != now["windows"] || !before["unavailable"].is_null();
            one["usageLimits"] = now;
            changed
        })
    };
    if changed {
        tell(app);
    }
}

/// Looks at some accounts again from time to time, and right after a 5-hour or weekly reset, as
/// long as a window is open.
pub async fn keep_looking(app: App) {
    let mut last_full = Instant::now();
    let mut checked_resets: HashMap<String, i64> = HashMap::new();
    loop {
        let seen = app.shared::<super::Core>().providers.list();
        let remaining = limits::PAUSE.saturating_sub(last_full.elapsed());
        let wait = limits::next_wait(&seen, time::now_ms(), remaining);
        tokio::time::sleep(wait).await;
        if !app.config.has_windows() {
            if last_full.elapsed() >= limits::PAUSE {
                last_full = Instant::now();
            }
            continue;
        }
        let seen = app.shared::<super::Core>().providers.list();
        let now = time::now_ms();
        let mut reset_due = Vec::new();
        for one in &seen {
            let id = text(one, "instanceId");
            if let Some(at) = limits::due_reset_at(one, now)
                && checked_resets.get(id).copied() != Some(at)
            {
                checked_resets.insert(id.to_owned(), at);
                reset_due.push(id.to_owned());
            }
        }
        if last_full.elapsed() >= limits::PAUSE {
            last_full = Instant::now();
            let due: Vec<String> = seen
                .iter()
                .filter(|one| limits::looks_again(one))
                .map(|one| text(one, "instanceId").to_owned())
                .collect();
            let only_limits: Vec<String> = reset_due
                .into_iter()
                .filter(|id| !due.contains(id))
                .collect();
            if !due.is_empty() {
                look_at(&app, |account| due.contains(&account.id), false).await;
            }
            if !only_limits.is_empty() {
                look_at(&app, |account| only_limits.contains(&account.id), true).await;
            }
        } else if !reset_due.is_empty() {
            look_at(&app, |account| reset_due.contains(&account.id), true).await;
        }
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
        config["providers"] = json!(app.shared::<super::Core>().providers.shown());
    });
    registry.method(
        "server.refreshProviders",
        "orchestration:read",
        |call| async move {
            let (asked, one) = (&call.payload, call.payload["instanceId"].as_str());
            if asked["modelCatalogOnly"] == true {
                return Ok(Ok(json!({ "providers": [] }).to_string()));
            }
            let wanted = |account: &Account| one.is_none_or(|one| account.id == one);
            if asked["limitsOnly"] == true {
                look_at(&call.app, wanted, true).await;
                return Ok(Ok(json!({ "providers": [] }).to_string()));
            }
            look_at(&call.app, wanted, false).await;
            let providers = call.app.shared::<super::Core>().providers.shown();
            Ok(Ok(json!({ "providers": providers }).to_string()))
        },
    );
}

/// A settings change should not wait for unrelated provider CLIs.
pub async fn refresh_changed(app: &App, before: Value, after: Value) {
    look_at(
        app,
        |account| before[&account.id] != after[&account.id],
        false,
    )
    .await;
}

pub async fn refresh(app: &App) {
    look_at(app, |_| true, false).await;
}

/// Looks at the accounts of one agent, after it was installed.
pub async fn look_at_driver(app: &App, driver: &str) {
    look_at(app, |account| account.driver == driver, false).await;
}

/// Looks at one account, after its sign-in changed.
pub async fn look_again(app: &App, id: &str) {
    look_at(app, |account| account.id == id, false).await;
}

/// What is known of one account.
pub fn one(app: &App, id: &str) -> Value {
    let seen = app.shared::<super::Core>().providers.list();
    let known = seen.into_iter().find(|one| one["instanceId"] == id);
    known.unwrap_or_default()
}

/// Looks at the limits of all accounts that share this folder.
pub async fn look_at_limits(app: &App, driver: &str, home: &Path) {
    let same = |account: &Account| account.driver == driver && account.home_folder() == home;
    look_at(app, same, true).await;
}

/// Looks at the limits of one account, e.g. right after a Gemini turn completes.
pub async fn look_at_instance_limits(app: &App, id: &str) {
    look_at(app, |account| account.id == id, true).await;
}

fn sign_in_of(app: &App, id: &str) -> Value {
    let seen = app.shared::<super::Core>().providers.list();
    let mut known = seen.into_iter().find(|one| one["instanceId"] == id);
    known
        .as_mut()
        .map(|one| one["auth"]["status"].take())
        .unwrap_or_default()
}

pub fn is_signed_in(app: &App, id: &str) -> bool {
    sign_in_of(app, id) == "authenticated"
}

pub fn is_signed_out(app: &App, id: &str) -> bool {
    sign_in_of(app, id) == "unauthenticated"
}

/// Looks at some accounts. With `only_limits`, nothing else of them changes.
async fn look_at(app: &App, wanted: impl Fn(&Account) -> bool, only_limits: bool) {
    let core = app.shared::<super::Core>();
    let accounts = accounts::known(app);
    let looks = accounts.iter().map(async |account| {
        let before = core.providers.list();
        let before = before
            .into_iter()
            .find(|one| one["instanceId"] == account.id.as_str());
        if before
            .as_ref()
            .is_some_and(|p| p["enabled"] == account.enabled)
            && !wanted(account)
        {
            return None;
        }
        if only_limits && account.driver != accounts::GOOGLE && accounts::speaks_acp(account.driver)
        {
            // They tell no limits, and a whole look starts their program.
            return before;
        }
        let mut now = look(app, account, only_limits).await;
        if let Some(before) = before.filter(|before| before["driver"] == now["driver"]) {
            let has_limits = now["usageLimits"].is_object();
            if has_limits && now["auth"]["email"] == before["auth"]["email"] {
                now["usageLimits"] =
                    limits::after_look(&before["usageLimits"], now["usageLimits"].take());
            }
            if only_limits {
                let mut same = before;
                if has_limits {
                    same["usageLimits"] = now["usageLimits"].take();
                    same["auth"] = now["auth"].take();
                }
                now = same;
            }
        }
        Some(now)
    });
    let found = futures_util::future::join_all(looks).await;
    // A slower probe from before a toggle must not restore stale account state.
    let latest = accounts::known(app);
    if !accounts
        .iter()
        .map(|a| (&a.id, a.enabled))
        .eq(latest.iter().map(|a| (&a.id, a.enabled)))
    {
        return;
    }
    let mut others = others(&app.settings.get());
    let changed = {
        let mut seen = core.providers.seen();
        let mut next: Vec<Value> = Vec::new();
        for (account, found) in accounts.iter().zip(found) {
            let same = |one: &&Value| one["instanceId"] == account.id.as_str();
            next.extend(found.or_else(|| seen.iter().find(same).cloned()));
        }
        next.append(&mut others);
        let changed = *seen != next;
        *seen = next;
        changed
    };
    if changed {
        tell(app);
    }
}

/// Accounts of agents that this server cannot run. They say so, and the settings keep them.
fn others(settings: &Value) -> Vec<Value> {
    let why = "This provider is unavailable in the Rust app.";
    let instances = settings["providerInstances"]
        .as_object()
        .into_iter()
        .flatten();
    instances
        .filter(|(id, value)| {
            id.as_str() != accounts::GOOGLE && crate::agents::of(text(value, "driver")).is_none()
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

async fn look(app: &App, account: &Account, only_limits: bool) -> Value {
    let (driver, enabled) = (account.driver, account.enabled);
    if driver == accounts::GOOGLE {
        return if only_limits {
            super::google::provider_limits(account).await
        } else {
            super::google::provider(account).await
        };
    }
    if accounts::speaks_acp(driver) {
        return super::acp_probe::provider(app, account).await;
    }
    let home = if driver == "codex" {
        ".codex"
    } else {
        ".claude"
    };
    let folder = account
        .shared
        .clone()
        .or_else(|| account.home.clone())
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
        "setup": { "canAuthenticate": super::signin::is_own(app, account), "canInstall": false },
        "enabled": enabled,
        "installed": false,
        "version": null,
        "status": "disabled",
        "auth": { "status": "unknown" },
        "checkedAt": time::now(),
        "models": models_of(account, None, &[], None),
        "slashCommands": [{ "name": "compact", "description": "Summarize the conversation and reduce context usage" }],
        "skills": [],
    });
    if let (accounts::CODEX, Some(commands)) = (driver, out["slashCommands"].as_array_mut()) {
        commands.push(json!({
            "name": "feedback", "description": "Send this thread and Codex logs to OpenAI",
            "input": { "hint": "Describe the issue (optional)" },
        }));
    }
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
            let (mut found, own_model) = claude(&program, account, &app.identity.data_dir).await?;
            let core = app.shared::<super::Core>();
            let mut own_models = core.providers.own_models();
            match own_model {
                Some(model) => own_models.insert(account.id.clone(), model),
                None => own_models.remove(&account.id),
            };
            Ok(found.take())
        }
    })
    .await;
    match looked {
        Ok(Ok(found)) => {
            merge(&mut out, &found);
            // Only the saved sign-in of a subscription has resets.
            let subscribed = out
                .as_object_mut()
                .and_then(|out| out.shift_remove("subscribed"));
            if subscribed == Some(json!(true))
                && out["usageLimits"]["unavailable"].is_null()
                && let Some(credits) =
                    reset_credits::of_claude(app, account, out["version"].as_str()).await
            {
                out["usageLimits"]["resetCredits"] = credits;
            }
            let advice = models::compatibility(driver, out["version"].as_str());
            if let Some(advice) = advice {
                out["compatibilityAdvisory"] = advice;
            }
        }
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
fn models_of(
    account: &Account,
    version: Option<&str>,
    listed: &[Value],
    own: Option<i64>,
) -> Vec<Value> {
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
    context_size::describe(account, version, own, &mut models);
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
pub async fn wait_for(
    output: &mut Output,
    is_it: impl Fn(&Value) -> bool,
) -> Result<Value, Failure> {
    while let Some(line) = output.next_line().await? {
        if let Ok(message) = serde_json::from_str::<Value>(&line)
            && is_it(&message)
        {
            return Ok(message);
        }
    }
    Err("It closed before it was ready. Check that it opens in a terminal, then try again.".into())
}

/// Nothing is sent to the model. Without `skip_behaviors` Claude reads all transcripts first.
pub fn usage_question() -> Value {
    json!({
        "type": "control_request", "request_id": "usage",
        "request": { "subtype": "get_usage", "skip_behaviors": true },
    })
}

/// A Claude that is only asked about itself: it runs no hooks and keeps no conversation.
pub fn quiet_claude(program: &Path, account: &Account, folder: &Path) -> tokio::process::Command {
    let mut command = program::command(program);
    command
        .current_dir(folder)
        .args([
            "--output-format",
            "stream-json",
            "--verbose",
            "--input-format",
            "stream-json",
        ])
        .args([
            "--no-session-persistence",
            "--settings",
            r#"{"disableAllHooks":true}"#,
        ]);
    account.prepare(&mut command);
    command
}

/// What a Claude account is, and which of its models has a limit of its own.
async fn claude(
    program: &Path,
    account: &Account,
    data_dir: &Path,
) -> Result<(Value, Option<String>), Failure> {
    let version = version(program, account).await;
    let mut command = quiet_claude(program, account, data_dir);
    command.arg("--strict-mcp-config");
    let (running, mut output) = Program::start(command)?;
    running.send(&json!({
        "type": "control_request", "request_id": "look", "request": { "subtype": "initialize" },
    }));
    let answer = wait_for(&mut output, |message| message["type"] == "control_response").await;
    let usage = if answer.is_ok() {
        running.send(&usage_question());
        let usage = wait_for(&mut output, |message| {
            message["type"] == "control_response" && message["response"]["request_id"] == "usage"
        });
        tokio::time::timeout(QUICK, usage)
            .await
            .ok()
            .and_then(Result::ok)
    } else {
        None
    };
    running.kill().await;
    let usage = usage.filter(|usage| usage["response"]["subtype"] == "success");
    let usage = usage.as_ref().map(|usage| &usage["response"]["response"]);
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
    let elsewhere = who["apiProvider"]
        .as_str()
        .is_some_and(|name| name != "firstParty");
    let signed_in =
        elsewhere || kind.is_some() || who["email"].is_string() || who["tokenSource"] != "none";
    let mut commands: Vec<Value> = answer["commands"]
        .as_array()
        .into_iter()
        .flatten()
        // Those with two lines before their name are for Claude Code itself.
        .filter(|command| command["name"].as_str().is_some_and(|name| !name.starts_with("__")))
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
        "models": models_of(account, version.as_deref(), &[], account.context),
        "version": version,
        "status": if signed_in { "ready" } else { "error" },
        "auth": if signed_in {
            json!({ "status": "authenticated", "type": kind, "label": kind.map(claude_plan), "email": who["email"] })
        } else {
            json!({ "status": "unauthenticated" })
        },
        "slashCommands": commands,
        "updateRequiredModels": [],
        "subscribed": who["subscriptionType"].is_string()
            && who["apiKeySource"].as_str().is_none_or(|source| source == "none"),
    });
    if signed_in {
        out["usageLimits"] = limits::of_claude(usage);
    } else {
        out["message"] = json!(match account.set_home() {
            None => "Claude Code is not signed in. Sign in to Claude Code in this provider's settings, or run `claude auth login`, then try again.".to_owned(),
            Some(home) => format!("Claude could not authenticate. Sign in to Claude Code in this provider's settings, or run `claude auth login` on this environment's machine from {}, with CLAUDE_CONFIG_DIR set to {}, then start a new thread. For API-key authentication, check this instance's configured credentials.", json!(data_dir), json!(home)),
        });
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
    Ok((out, limits::own_model(usage)))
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

/// For what is nice to know, but must not hold up the rest.
const QUICK: Duration = Duration::from_secs(4);

/// The limits of the plan, and the plan and the workspace that they belong to. No limits when it works
/// with another service. The last one is the size of the context from the settings of Codex.
async fn codex_limits(
    running: &Program,
    output: &mut Output,
    who: &Value,
) -> (Value, Option<String>, Option<String>, Option<i64>) {
    let mut ask = async |id: i64, method: &str, params: Value| {
        running.send(&json!({ "id": id, "method": method, "params": params }));
        let answer = wait_for(output, |message| message["id"] == id);
        tokio::time::timeout(QUICK, answer).await.ok()?.ok()
    };
    let config = ask(4, "config/read", json!({ "includeLayers": false })).await;
    let config = config.filter(|answer| answer["error"].is_null());
    let own = config
        .as_ref()
        .and_then(|config| config["result"]["config"]["model_context_window"].as_i64());
    if !config.is_some_and(|config| limits::uses_plan(who, &config["result"]["config"])) {
        return (limits::unavailable("unsupported", None), None, None, own);
    }
    let failed = |message: &str| {
        (
            limits::unavailable("probeFailed", Some(message)),
            None,
            None,
            own,
        )
    };
    match ask(5, "account/rateLimits/read", Value::Null).await {
        None => failed("Codex did not answer the usage request."),
        Some(answer) if !answer["error"].is_null() => failed(&format!(
            "Codex could not read usage (JSON-RPC {}).",
            answer["error"]["code"]
        )),
        Some(answer) => {
            let answer = &answer["result"];
            let plan = answer["rateLimits"]["planType"].as_str();
            let plan = plan.filter(|plan| *plan != "unknown").map(str::to_owned);
            let workspace = answer["accountId"].as_str().map(str::trim);
            let workspace = workspace.filter(|id| !id.is_empty()).map(str::to_owned);
            (limits::of_codex(answer), plan, workspace, own)
        }
    }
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
        let limits = codex_limits(&running, &mut output, &who["result"]).await;
        Ok::<_, Failure>((who, models, limits))
    }
    .await;
    running.kill().await;
    let (who, models, (limits, plan, workspace, own)) = looked?;
    let who = &who["result"];
    let signed_in = who["account"].is_object() || who["requiresOpenaiAuth"] == false;
    let mut models: Vec<Value> = models["result"]["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|model| model["hidden"] != true)
        .map(codex_model)
        .collect();
    let newer = models::sort_codex(&mut models, version.as_deref());
    let kind = text(&who["account"], "type");
    let label = match (kind, who["account"]["planType"].as_str()) {
        // The sign-in can be older than a change of plan.
        ("chatgpt", old) => codex_plan(plan.as_deref().or(old).unwrap_or_default()),
        ("apiKey", _) => "OpenAI API Key".to_owned(),
        ("amazonBedrock", _) => "Amazon Bedrock".to_owned(),
        ("gcp", _) => "Google Cloud Vertex AI".to_owned(),
        _ => kind.to_owned(),
    };
    let mut out = json!({
        "version": version,
        "status": if signed_in { "ready" } else { "error" },
        "models": models_of(account, None, &models, own),
        "auth": { "status": if signed_in { "authenticated" } else { "unauthenticated" } },
        "updateRequiredModels": newer,
    });
    if signed_in && !kind.is_empty() {
        merge(&mut out["auth"], &json!({ "type": kind, "label": label }));
        if who["account"]["email"].is_string() {
            out["auth"]["email"] = who["account"]["email"].clone();
        }
        if let Some(workspace) = workspace {
            out["auth"]["workspaceId"] = json!(workspace);
        }
    }
    out["usageLimits"] = limits;
    if !signed_in {
        let with = account.home.as_ref().map_or_else(String::new, |home| {
            format!(" with CODEX_HOME set to {}", json!(home))
        });
        let message = format!(
            "Codex CLI is not signed in. Sign in from Codex's provider settings, or run `codex login`{with}."
        );
        out["message"] = json!(message);
        out["usageLimits"] = limits::unavailable("probeFailed", Some(&message));
    }
    Ok(out)
}
