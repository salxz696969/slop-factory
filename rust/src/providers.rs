//! What each agent account offers: whether its program is installed and signed in, and its models.
//! The checks only ask; they never start a conversation or a sign-in.

use crate::App;
use crate::accounts::{self, Account, CLAUDE, CODEX};
use crate::config::ConfigParts;
use crate::registry::Registry;
use crate::{codex, process, time};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// The list of the original, so an update of that file updates this server too.
const MANIFEST: &str = include_str!("../../apps/server/src/provider/model-manifest.json");

fn manifest() -> &'static Value {
    static PARSED: OnceLock<Value> = OnceLock::new();
    PARSED.get_or_init(|| {
        serde_json::from_str::<Value>(MANIFEST)
            .map(|mut all| all["providers"][CLAUDE].take())
            .unwrap_or_default()
    })
}

fn known_model(name: &str) -> Option<&'static Value> {
    let models = manifest()["models"].as_array()?;
    models.iter().find(|model| {
        let aliases = model["aliases"].as_array();
        model["slug"] == name || aliases.is_some_and(|all| all.iter().any(|alias| alias == name))
    })
}

/// "Ultracode" is a level of effort in the list and a switch of its own in the app.
fn abilities(model: &Value) -> Value {
    let profile = &manifest()["profiles"][model["profile"].as_str().unwrap_or_default()];
    let mut out = profile["capabilities"].clone();
    let Some(options) = out["optionDescriptors"].as_array_mut() else {
        return json!({ "optionDescriptors": [] });
    };
    if let Some(index) = options.iter().position(|option| option["id"] == "effort")
        && let Some(levels) = options[index]["options"].as_array_mut()
    {
        let all = levels.len();
        levels.retain(|level| level["id"] != "ultracode");
        if levels.len() < all {
            options.insert(
                index + 1,
                json!({ "id": "ultracode", "label": "Ultracode", "type": "boolean" }),
            );
        }
    }
    out
}

/// Whether version `have` is at least `need`; an unknown version counts as new enough.
fn new_enough(have: Option<&str>, need: Option<&str>) -> bool {
    let numbers = |version: &str| -> Vec<u32> {
        version
            .split(['.', '-'])
            .map_while(|part| part.parse().ok())
            .collect()
    };
    match (have, need) {
        (Some(have), Some(need)) => numbers(have) >= numbers(need),
        _ => true,
    }
}

fn needs(model: &Value) -> Option<&str> {
    model["adapter"]["claudeCode"]["minVersion"].as_str()
}

fn claude_models(version: Option<&str>) -> Vec<Value> {
    let models = manifest()["models"].as_array().into_iter().flatten();
    models
        .filter(|model| new_enough(version, needs(model)))
        .map(|model| {
            let mut out = json!({ "slug": model["slug"], "name": model["name"] });
            if !model["aliases"].is_null() {
                out["aliases"] = model["aliases"].clone();
            }
            out["isCustom"] = false.into();
            if model["slug"] == manifest()["defaults"]["chat"] {
                out["isDefault"] = true.into();
            }
            if model["status"] == "legacy" {
                out["isLegacy"] = true.into();
            }
            out["capabilities"] = abilities(model);
            out
        })
        .collect()
}

/// What a choice of model and options means for the program.
pub struct Choice {
    pub model: String,
    pub effort: Option<String>,
    pub settings: Value,
    /// How much the model remembers, when the list says so.
    pub window: Option<i64>,
}

pub fn choice(selection: &Value) -> Choice {
    let name = selection["model"].as_str().unwrap_or_default();
    let option = |id: &str| {
        let options = selection["options"].as_array()?;
        Some(&options.iter().find(|option| option["id"] == id)?["value"])
    };
    let known = known_model(name);
    let abilities = known.map(abilities).unwrap_or_default();
    let offered = |id: &str| {
        let all = abilities["optionDescriptors"].as_array()?;
        all.iter().find(|option| option["id"] == id)
    };
    let usual = |id: &str| {
        let levels = offered(id)?["options"].as_array()?;
        levels.iter().find(|level| level["isDefault"] == true)?["id"].as_str()
    };
    let adapter = known
        .map(|model| &manifest()["profiles"][model["profile"].as_str().unwrap_or_default()]["adapter"]["claudeCode"])
        .unwrap_or(&Value::Null);
    let effort = option("effort")
        .and_then(Value::as_str)
        .filter(|effort| *effort != "ultrathink")
        .or_else(|| usual("effort"));
    let effort = effort.and_then(|effort| match adapter["effortMap"].get(effort) {
        Some(other) => other.as_str(),
        None => Some(effort),
    });
    let mut settings = json!({});
    let thinking = option("thinking").filter(|value| value.is_boolean());
    if let Some(thinking) = thinking.filter(|_| known.is_none() || offered("thinking").is_some()) {
        settings["alwaysThinkingEnabled"] = thinking.clone();
    }
    if offered("fastMode").is_some() {
        settings["fastMode"] = (option("fastMode") == Some(&Value::Bool(true))).into();
    }
    if let Some(on) =
        option("ultracode").filter(|on| on.is_boolean() && offered("ultracode").is_some())
    {
        settings["ultracode"] = on.clone();
    }
    let size = option("contextWindow")
        .and_then(Value::as_str)
        .or_else(|| usual("contextWindow"))
        .unwrap_or_default();
    let slug = known
        .and_then(|model| model["slug"].as_str())
        .unwrap_or(name);
    let suffix = adapter["modelSuffixes"]["contextWindow"][size]
        .as_str()
        .unwrap_or_default();
    Choice {
        model: format!("{slug}{suffix}"),
        effort: effort.map(str::to_owned),
        settings,
        window: adapter["fixedContextWindowTokens"]
            .as_i64()
            .or(adapter["contextWindowTokens"][size].as_i64()),
    }
}

#[derive(Default)]
struct Providers {
    known: Mutex<Vec<Value>>,
    checking: tokio::sync::Mutex<()>,
}

pub fn register(registry: &mut Registry, config: &mut ConfigParts) {
    registry.share(Arc::new(Providers::default()));
    config.add(|app, _, config| config["providers"] = known(app).into());
    registry.method(
        "server.refreshProviders",
        "orchestration:read",
        |call| async move {
            check(&call.app).await;
            let mut found = known(&call.app);
            if let Some(id) = call.payload["instanceId"].as_str() {
                found.retain(|provider| provider["instanceId"] == id);
            }
            Ok(Ok(json!({ "providers": found }).to_string()))
        },
    );
}

fn known(app: &App) -> Vec<Value> {
    let providers = app.shared::<Providers>();
    let known = providers
        .known
        .lock()
        .map(|known| known.clone())
        .unwrap_or_default();
    // An account that was just added shows at once, before its check is done.
    accounts::all(&app.settings.get())
        .iter()
        .map(|account| {
            known
                .iter()
                .find(|known| known["instanceId"] == account.id.as_str())
                .cloned()
                .unwrap_or_else(|| {
                    shape(
                        account,
                        None,
                        json!({ "status": "unknown" }),
                        models_of(account, None, None),
                        None,
                    )
                })
        })
        .collect()
}

/// Looks at every account again and tells the open windows when something changed.
pub async fn check(app: &App) {
    let providers = app.shared::<Providers>();
    let _one = providers.checking.lock().await;
    let mut checks = Vec::new();
    for account in accounts::all(&app.settings.get()) {
        checks.push(tokio::spawn(async move { look(&account).await }));
    }
    let mut found = Vec::new();
    for check in checks {
        if let Ok(provider) = check.await {
            found.push(provider);
        }
    }
    let changed = match providers.known.lock() {
        Ok(mut known) => {
            let plain = |list: &[Value]| -> Vec<Value> {
                list.iter()
                    .map(|provider| {
                        let mut provider = provider.clone();
                        provider["checkedAt"] = Value::Null;
                        provider
                    })
                    .collect()
            };
            let changed = plain(&known) != plain(&found);
            *known = found;
            changed
        }
        Err(_) => false,
    };
    if changed {
        app.config.send(&json!({ "version": 1, "type": "providerStatuses", "payload": { "providers": known(app) } }));
    }
}

/// Checks at the start, and again when the settings change.
pub fn follow(app: &App) {
    let app = app.clone();
    tokio::spawn(async move {
        let mut before = None;
        loop {
            let now = accounts::all(&app.settings.get());
            if before.as_ref() != Some(&now) {
                check(&app).await;
                before = Some(now);
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });
}

fn models_of(account: &Account, version: Option<&str>, listed: Option<&Value>) -> Vec<Value> {
    let mut models = if account.driver == CLAUDE {
        claude_models(version)
    } else {
        listed
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|model| model["hidden"] != true)
            .map(codex_model)
            .collect()
    };
    for custom in &account.custom_models {
        let slug = custom
            .as_str()
            .or(custom["slug"].as_str())
            .or(custom["id"].as_str());
        if let Some(slug) = slug.filter(|slug| !models.iter().any(|model| model["slug"] == *slug)) {
            let name = custom["name"].as_str().unwrap_or(slug);
            models.push(
                json!({ "slug": slug, "name": name, "isCustom": true, "capabilities": null }),
            );
        }
    }
    models
}

fn codex_model(model: &Value) -> Value {
    let usual = &model["defaultReasoningEffort"];
    let efforts: Vec<Value> = model["supportedReasoningEfforts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|effort| {
            let id = effort["reasoningEffort"].as_str()?;
            let label = match id {
                "xhigh" => "Extra High".to_owned(),
                other => other[..1].to_uppercase() + &other[1..],
            };
            let mut option = json!({ "id": id, "label": label });
            if usual == id {
                option["isDefault"] = true.into();
            }
            Some(option)
        })
        .collect();
    let mut out = json!({
        "slug": model["model"], "name": model["displayName"], "isCustom": false,
        "capabilities": { "optionDescriptors": [{ "id": "reasoningEffort", "label": "Reasoning", "type": "select", "options": efforts }] },
    });
    if model["isDefault"] == true {
        out["isDefault"] = true.into();
    }
    out
}

fn shape(
    account: &Account,
    version: Option<String>,
    auth: Value,
    models: Vec<Value>,
    problem: Option<String>,
) -> Value {
    let claude = account.driver == CLAUDE;
    let home = account
        .home
        .clone()
        .or_else(|| Some(std::env::home_dir()?.join(if claude { ".claude" } else { ".codex" })));
    let home = home.map(|home| process::plain(&home)).unwrap_or_default();
    let status = if !account.enabled {
        "disabled"
    } else if problem.is_some() {
        "error"
    } else {
        "ready"
    };
    let mut out = json!({
        "instanceId": account.id, "driver": account.driver, "displayName": account.name,
        "continuation": { "groupKey": format!("{}:home:{home}", if claude { "claude" } else { "codex" }) },
        "showInteractionModeToggle": true, "reportsContextWindow": true, "investigatesCheckout": true,
        // Signing in and installing are not here yet, and the app hides what it is told is missing.
        "setup": { "canAuthenticate": false, "canInstall": false },
        "enabled": account.enabled, "installed": version.is_some() || problem.is_none(), "version": version, "status": status,
        "auth": auth, "checkedAt": time::now(), "models": models, "slashCommands": [], "skills": [],
    });
    if let Some(problem) = problem {
        out["message"] = problem.into();
    }
    out
}

async fn look(account: &Account) -> Value {
    let unknown = json!({ "status": "unknown" });
    if !account.enabled {
        return shape(account, None, unknown, models_of(account, None, None), None);
    }
    let environment = account.environment();
    let name = if account.driver == CLAUDE {
        "Claude Code"
    } else {
        "Codex"
    };
    let Some(path) = account.program(&environment) else {
        let problem = format!("{name} is not installed, or it is not on the PATH.");
        return shape(
            account,
            None,
            unknown,
            models_of(account, None, None),
            Some(problem),
        );
    };
    let ask = async |arguments: &[&str]| {
        let arguments: Vec<String> = arguments.iter().map(|word| (*word).to_owned()).collect();
        process::output(
            process::command(&path, &arguments, None, &environment),
            Duration::from_secs(20),
        )
        .await
    };
    let answered = ask(&["--version"]).await;
    let Some((true, words)) = answered else {
        let problem = format!("{name} did not answer. Check its path in Settings.");
        return shape(
            account,
            None,
            unknown,
            models_of(account, None, None),
            Some(problem),
        );
    };
    // `2.1.301 (Claude Code)` and `codex-cli 0.159.0`.
    let version = words
        .split_whitespace()
        .find(|word| word.starts_with(|letter: char| letter.is_ascii_digit()))
        .map(str::to_owned);
    if account.driver == CODEX {
        return match codex::describe(account).await {
            Ok((who, models)) => {
                let auth = codex_auth(&who);
                let problem = (auth["status"] == "unauthenticated")
                    .then(|| "Codex is not signed in. Run `codex login` in a terminal.".to_owned());
                {
                    let models = models_of(account, version.as_deref(), Some(&models));
                    shape(account, version, auth, models, problem)
                }
            }
            Err(problem) => {
                let words = problem["message"]
                    .as_str()
                    .unwrap_or("Codex did not answer.")
                    .to_owned();
                shape(
                    account,
                    version,
                    unknown,
                    models_of(account, None, None),
                    Some(words),
                )
            }
        };
    }
    let who = ask(&["auth", "status"]).await;
    let auth = match who.and_then(|(_, words)| serde_json::from_str::<Value>(&words).ok()) {
        Some(who) => claude_auth(&who),
        None => unknown,
    };
    let problem = (auth["status"] == "unauthenticated")
        .then(|| "Claude Code is not signed in. Run `claude auth login` in a terminal.".to_owned());
    let models = models_of(account, version.as_deref(), None);
    let now = version.clone().unwrap_or_default();
    let mut out = shape(account, version.clone(), auth, models, problem);
    out["slashCommands"] = json!([{ "name": "compact" }]);
    let all = manifest()["models"].as_array().into_iter().flatten();
    let newer: Vec<Value> = all
        .filter(|model| !new_enough(Some(&now), needs(model)))
        .map(|model| json!({ "slug": model["slug"], "name": model["name"], "minVersion": needs(model) }))
        .collect();
    if let (Some(first), true) = (newer.first(), out["message"].is_null()) {
        let (name, need) = (
            first["name"].as_str().unwrap_or_default(),
            first["minVersion"].as_str().unwrap_or_default(),
        );
        out["message"] = format!(
            "Claude Code v{now} is too old for {name}. Upgrade to v{need} or newer to access it."
        )
        .into();
    }
    if !newer.is_empty() {
        out["updateRequiredModels"] = newer.into();
    }
    out
}

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

fn claude_auth(who: &Value) -> Value {
    if who["loggedIn"] != true {
        return json!({ "status": if who["loggedIn"] == false { "unauthenticated" } else { "unknown" } });
    }
    let mut out = json!({ "status": "authenticated" });
    if let Some(plan) = who["subscriptionType"].as_str() {
        out["type"] = format!("Claude {}", capital(plan)).into();
        out["label"] = format!("Claude {} Subscription", capital(plan)).into();
    } else if let Some(method) = who["authMethod"].as_str() {
        out["type"] = method.into();
    }
    if let Some(email) = who["email"].as_str().filter(|email| !email.is_empty()) {
        out["email"] = email.into();
    }
    out
}

fn codex_auth(who: &Value) -> Value {
    let account = &who["account"];
    if account.is_null() {
        // Without an account it still works when the model comes from somewhere else.
        let needed = who["requiresOpenaiAuth"] == true;
        return json!({ "status": if needed { "unauthenticated" } else { "unknown" } });
    }
    let mut out = json!({ "status": "authenticated", "type": account["type"] });
    if let Some(plan) = account["planType"].as_str() {
        out["label"] = format!("ChatGPT {} Subscription", capital(plan)).into();
    } else if account["type"] == "apiKey" {
        out["label"] = "OpenAI API Key".into();
    }
    if let Some(email) = account["email"].as_str().filter(|email| !email.is_empty()) {
        out["email"] = email.into();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_what_a_choice_means() {
        let usual = choice(&json!({ "model": "sonnet" }));
        assert_eq!(
            (usual.model.as_str(), usual.effort.as_deref(), usual.window),
            ("claude-sonnet-5-6", Some("medium"), Some(1_000_000))
        );
        let picked = json!({ "model": "claude-sonnet-4-6", "options": [
            { "id": "effort", "value": "max" }, { "id": "contextWindow", "value": "1m" },
        ] });
        let picked = choice(&picked);
        assert_eq!(
            (picked.model.as_str(), picked.effort.as_deref()),
            ("claude-sonnet-4-6[1m]", Some("high"))
        );
        let own = choice(&json!({ "model": "my-model" }));
        assert_eq!(
            (own.model.as_str(), own.effort, own.window),
            ("my-model", None, None)
        );
    }

    #[test]
    fn hides_models_the_program_is_too_old_for() {
        let has = |version: &str| {
            claude_models(Some(version))
                .iter()
                .any(|model| model["slug"] == "claude-fable-5-2")
        };
        assert!(!has("2.1.301"));
        assert!(has("2.1.321"));
    }

    #[test]
    fn says_who_is_signed_in() {
        let claude = claude_auth(
            &json!({ "loggedIn": true, "subscriptionType": "max", "email": "a@example.com" }),
        );
        assert_eq!(claude["label"], "Claude Max Subscription");
        assert_eq!(
            claude_auth(&json!({ "loggedIn": false }))["status"],
            "unauthenticated"
        );
        assert_eq!(
            codex_auth(&json!({ "account": null, "requiresOpenaiAuth": true }))["status"],
            "unauthenticated"
        );
    }
}
