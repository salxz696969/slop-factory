//! What the app sees of `settings.json`, and the changes it may make. The file holds only what
//! differs from the defaults. Values that can be secret stay in the folder `secrets`, in the same
//! files as the original's `ServerSecretStore`, and no window ever gets them.

use crate::App;
use crate::config::ConfigParts;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

/// `DEFAULT_SERVER_SETTINGS` as JSON, made from the TypeScript package.
static DEFAULTS: LazyLock<Map<String, Value>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("settings-defaults.json")).expect("valid JSON")
});

/// Settings of features that this server does not have. Several can hold passwords or keys, so
/// they are neither shown nor changed; the file keeps them.
const NOT_HERE: [&str; 21] = [
    "agentFeedback",
    "automaticGitFetchInterval",
    "backgroundActivity",
    "backgroundActivityProfile",
    "cloudSpeechCredentials",
    "defaultAutoPull",
    "deviceHosts",
    "easDeviceHosts",
    "mcpServers",
    "observability",
    "previousWorktreesDirectories",
    "projectAgentBrowserAccessOverrides",
    "projectAutoPullOverrides",
    "projectScriptOverrides",
    "providerHealthRefreshInterval",
    "secretProviders",
    "simlockDeviceHosts",
    "sourceControlHosts",
    "textGenerators",
    "usageLimitSources",
    "worktreeCleanup",
];
/// Settings without a default.
const OPTIONAL: [&str; 2] = ["accountPriority", "idleCompaction"];
/// The few that the app takes apart field by field; the others count as one value.
const NESTED: [&str; 2] = ["storageCleanup", "sourceControlWritingStyle"];

const REDACTED: &str = "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}";

/// One change at a time.
#[derive(Default)]
struct Writer(Mutex<()>);

pub fn register(registry: &mut Registry, config: &mut ConfigParts) {
    registry.share(Arc::new(Writer::default()));
    registry.method_with_scopes(
        "server.updateSettings",
        |payload| {
            crate::extra::permissions::of_call("server.updateSettings", "settings:write", payload)
        },
        update,
    );
    registry.method(
        "server.getSettings",
        "orchestration:read",
        |call| async move { Ok(Ok(full(&call.app.settings.get()).to_string())) },
    );
    config.add(|app, _, config| {
        config["sparseSettings"] = sparse(&app.settings.get());
    });
}

/// Tells the open windows whenever the settings change, also when a person edits the file.
pub async fn follow(app: App) {
    let mut changes = app.settings.changes();
    let mut last = app.settings.get();
    changes.borrow_and_update();
    loop {
        let changed = tokio::time::timeout(Duration::from_secs(3), changes.changed()).await;
        if changed.is_err() {
            app.settings.get();
            continue;
        }
        let now = changes.borrow_and_update().clone();
        app.config.send(&json!({
            "version": 1, "type": "settingsUpdated", "payload": { "settings": full(&now) },
        }));
        if now["providerInstances"] != last["providerInstances"] {
            let app = app.clone();
            let before = last["providerInstances"].clone();
            let after = now["providerInstances"].clone();
            tokio::spawn(async move { crate::core::refresh_changed(&app, before, after).await });
        }
        last = now;
    }
}

// --- What a window gets ---

/// The settings of the file without anything secret.
fn shown(file: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    for (name, value) in file.as_object().into_iter().flatten() {
        let known = DEFAULTS.contains_key(name) || OPTIONAL.contains(&name.as_str());
        if known && !NOT_HERE.contains(&name.as_str()) {
            out.insert(name.clone(), value.clone());
        }
    }
    for project in entries(out.get_mut("projectSettingsOverrides")) {
        if let Some(project) = project.as_object_mut() {
            project.remove("mcpServers");
        }
    }
    for instance in entries(out.get_mut("providerInstances")) {
        if !is_ours(instance) {
            // This server does not know which fields of another agent are secret.
            let config = instance.get_mut("config").and_then(Value::as_object_mut);
            for (name, value) in config.into_iter().flatten() {
                let name = name.to_lowercase();
                let words = [
                    "password", "token", "key", "secret", "url", "headers", "env",
                ];
                if words.iter().any(|word| name.contains(word)) {
                    *value = if value.is_string() {
                        json!(REDACTED)
                    } else {
                        Value::Null
                    };
                }
            }
        }
        let variables = instance
            .get_mut("environment")
            .and_then(Value::as_array_mut);
        for variable in variables.into_iter().flatten() {
            let stored = variable["valueRedacted"] == true || variable["value"] != "";
            if variable["sensitive"] == true && variable["secret"].is_null() && stored {
                variable["value"] = json!("");
                variable["valueRedacted"] = json!(true);
            }
        }
    }
    out
}

fn is_ours(instance: &Value) -> bool {
    let driver = instance["driver"].as_str();
    driver.is_some_and(|driver| crate::agents::of(driver).is_some())
}

fn entries(record: Option<&mut Value>) -> impl Iterator<Item = &mut Value> {
    record
        .and_then(Value::as_object_mut)
        .into_iter()
        .flatten()
        .map(|(_, value)| value)
}

/// Every setting, for a window that does not know the defaults.
fn full(file: &Value) -> Value {
    let mut out = Value::Object(DEFAULTS.clone());
    crate::core::merge_deep(&mut out, &Value::Object(shown(file)));
    out
}

/// Only what differs from the defaults.
fn sparse(file: &Value) -> Value {
    let mut out = shown(file);
    out.retain(|name, value| DEFAULTS.get(name) != Some(value));
    Value::Object(out)
}

/// For a window of an older app, which cannot fill in the defaults itself.
pub fn without_sparse(app: &App, config: &mut Value) {
    if let Some(config) = config.as_object_mut() {
        config.remove("sparseSettings");
        config.insert("settings".into(), full(&app.settings.get()));
    }
}

// --- Changes ---

/// Why a change is refused. The app shows these words.
struct Refused {
    operation: &'static str,
    instance: Option<String>,
    message: String,
}

fn refused(message: impl Into<String>) -> Refused {
    Refused {
        operation: "write-file",
        instance: None,
        message: message.into(),
    }
}

async fn update(call: Call) -> Outcome {
    let (app, asked) = (call.app, call.payload);
    let (settings, folder) = (app.settings.clone(), app.identity.data_dir.clone());
    let writer = app.shared::<Writer>();
    let sparse_answer = asked["sparseResult"] == true;
    let path = settings.path().to_string_lossy().into_owned();
    let done = tokio::task::spawn_blocking(move || {
        let _held = writer.0.lock().unwrap_or_else(|held| held.into_inner());
        change(&settings, &folder, &asked)
    })
    .await?;
    match done {
        Ok(()) => {
            let now = app.settings.get();
            let answer = if sparse_answer {
                json!({ "_tag": "SparseServerSettings", "settings": sparse(&now) })
            } else {
                full(&now)
            };
            Ok(Ok(answer.to_string()))
        }
        Err(why) => {
            let mut error = json!({
                "_tag": "ServerSettingsError", "settingsPath": path, "operation": why.operation,
                "cause": { "name": "Error", "message": why.message },
            });
            if let Some(instance) = why.instance {
                error["providerInstanceId"] = json!(instance);
            }
            Ok(Err(failed(error)))
        }
    }
}

fn change(
    settings: &crate::settings::Settings,
    folder: &Path,
    asked: &Value,
) -> Result<(), Refused> {
    let read = match std::fs::read(settings.path()) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        text => text
            .map_err(|_| refused("The settings file could not be read."))
            .and_then(|text| {
                crate::settings::lenient(&String::from_utf8_lossy(&text)).ok_or_else(|| {
                    refused("The settings file is not valid JSON, so it is left as it is.")
                })
            }),
    }?;
    // Never replace a file that holds something else.
    let mut file = match read {
        Value::Object(file) => file,
        _ => {
            return Err(refused(
                "The settings file is not valid, so it is left as it is.",
            ));
        }
    };
    let before = file.clone();
    let mut secrets = Vec::new();
    apply(&mut file, asked.get("patch").unwrap_or(&Value::Null))?;
    if let Some(change) = asked.get("providerInstanceMutation") {
        instance(&mut file, change, &mut secrets)?;
    }
    if file == before && secrets.is_empty() {
        return Ok(());
    }
    // The values first: a setting that names a value which is not there would break the account.
    let mut text = serde_json::to_vec_pretty(&file)
        .map_err(|_| refused("The settings could not be saved."))?;
    text.push(b'\n');
    let mut replaced = Vec::new();
    let saved = secrets
        .iter()
        .filter_map(|(name, value)| Some((name, value.as_ref()?)))
        .try_for_each(|(name, value)| {
            let earlier = match std::fs::read(secret_file(folder, name)) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                earlier => Some(earlier?),
            };
            replaced.push((name, earlier));
            store_secret(folder, name, value.as_bytes())
        })
        .and_then(|()| crate::activity::replace(settings.path(), &text));
    if saved.is_err() {
        // The account keeps the values that it had.
        for (name, earlier) in replaced.into_iter().rev() {
            let back = match earlier {
                Some(earlier) => store_secret(folder, name, &earlier),
                None => std::fs::remove_file(secret_file(folder, name)),
            };
            if back.is_err() {
                eprintln!("A secret value of an account could not be put back.");
            }
        }
        return Err(refused("The settings could not be saved."));
    }
    for (name, value) in &secrets {
        if value.is_none() {
            let _ = std::fs::remove_file(secret_file(folder, name));
        }
    }
    settings.get();
    Ok(())
}

/// Puts a value in the file, or takes it out when it is the default.
fn set(file: &mut Map<String, Value>, name: &str, value: Value) {
    if DEFAULTS.get(name) == Some(&value) {
        file.shift_remove(name);
    } else {
        file.insert(name.to_owned(), value);
    }
}

fn now(file: &Map<String, Value>, name: &str) -> Value {
    file.get(name)
        .or(DEFAULTS.get(name))
        .cloned()
        .unwrap_or_default()
}

fn apply(file: &mut Map<String, Value>, patch: &Value) -> Result<(), Refused> {
    let empty = Map::new();
    for (name, value) in patch.as_object().unwrap_or(&empty) {
        let name = name.as_str();
        match name {
            "setModelFavorites"
            | "setModelsHidden"
            | "setProviderModelOrder"
            | "migrateModelPreferences" => {}
            "projectSettingsOverrides" => projects(file, value)?,
            "usagePriceOverrides" | "usageModelAliases" | "threadAgentBrowserPlace" => {
                let mut record = now(file, name);
                replace_entries(&mut record, value);
                set(file, name, record);
            }
            "textGenerationModelSelection" => {
                let mut selection = now(file, name);
                let before = selection.clone();
                crate::core::merge_fields(&mut selection, value);
                let same = ["instanceId", "model"]
                    .iter()
                    .all(|field| selection[*field] == before[*field]);
                // Options belong to the model they were chosen for.
                if !same
                    && value["options"].is_null()
                    && let Some(selection) = selection.as_object_mut()
                {
                    selection.remove("options");
                }
                set(file, name, selection);
            }
            // The app changes one account at a time and never sends the whole list.
            "providerInstances" => {
                return Err(refused("The Rust server changes one account at a time."));
            }
            _ if NOT_HERE.contains(&name)
                || !(DEFAULTS.contains_key(name) || OPTIONAL.contains(&name)) =>
            {
                return Err(refused(format!(
                    "The Rust server cannot change this setting yet: {name}."
                )));
            }
            _ => {
                let mut next = value.clone();
                if NESTED.contains(&name) {
                    next = now(file, name);
                    crate::core::merge_fields(&mut next, value);
                }
                if let Some(usual) = DEFAULTS.get(name).filter(|usual| !usual.is_null())
                    && !(same_kind(usual, &next) || may_be_empty(name, &next))
                {
                    return Err(refused(format!(
                        "This value does not fit the setting {name}."
                    )));
                }
                set(file, name, next);
            }
        }
    }
    models(file, patch);
    Ok(())
}

fn may_be_empty(name: &str, value: &Value) -> bool {
    (name == "sidebarAutoSettleAfterDays" && value.is_null())
        || (name == "usageHistoryRetentionDays" && *value == "unlimited")
}

fn same_kind(one: &Value, other: &Value) -> bool {
    std::mem::discriminant(one) == std::mem::discriminant(other)
}

/// A new entry takes the place of the old one, and `null` takes it away.
fn replace_entries(record: &mut Value, patch: &Value) {
    let Some(record) = record.as_object_mut() else {
        return;
    };
    for (name, value) in patch.as_object().into_iter().flatten() {
        if value.is_null() {
            record.shift_remove(name);
        } else {
            record.insert(name.clone(), value.clone());
        }
    }
}

fn projects(file: &mut Map<String, Value>, patch: &Value) -> Result<(), Refused> {
    let mut all = now(file, "projectSettingsOverrides");
    let Some(record) = all.as_object_mut() else {
        return Err(refused("The settings of the projects are not valid."));
    };
    for (project, entry) in patch.as_object().into_iter().flatten() {
        let Some(entry) = entry.as_object() else {
            record.shift_remove(project);
            continue;
        };
        let mut entry = entry.clone();
        // What was not shown to the window is kept as it is, and so is what it does not send.
        for name in ["mcpServers", "providerInstances"] {
            let saved = record
                .get(project)
                .and_then(|saved| saved.get(name))
                .cloned();
            if name == "mcpServers" && entry.contains_key(name) {
                return Err(refused("The Rust server cannot change MCP servers yet."));
            }
            if let (Some(saved), false) = (saved, entry.contains_key(name)) {
                entry.insert(name.to_owned(), saved);
            }
        }
        if entry.is_empty() {
            record.shift_remove(project);
        } else {
            record.insert(project.clone(), Value::Object(entry));
        }
    }
    set(file, "projectSettingsOverrides", all);
    Ok(())
}

/// Favorite, hidden and ordered models. The app sends one change, so that two windows do not
/// undo each other's.
fn models(file: &mut Map<String, Value>, patch: &Value) {
    let moved = &patch["migrateModelPreferences"];
    for name in ["favorites", "providerModelPreferences"] {
        if now(file, name).is_null() && !moved[name].is_null() {
            set(file, name, moved[name].clone());
        }
    }
    if let Some(changes) = patch["setModelFavorites"].as_array() {
        let mut favorites = now(file, "favorites")
            .as_array()
            .cloned()
            .unwrap_or_default();
        for change in changes {
            let model = json!({ "provider": change["provider"], "model": change["model"] });
            let is_it = |favorite: &Value| {
                favorite["provider"] == model["provider"] && favorite["model"] == model["model"]
            };
            if change["favorite"] != true {
                favorites.retain(|favorite| !is_it(favorite));
            } else if !favorites.iter().any(is_it) {
                favorites.push(model);
            }
        }
        set(file, "favorites", favorites.into());
    }
    let mut preferences = match now(file, "providerModelPreferences") {
        Value::Null => json!({}),
        known => known,
    };
    let hidden = patch["setModelsHidden"]
        .as_array()
        .filter(|all| !all.is_empty());
    let order = patch
        .get("setProviderModelOrder")
        .filter(|order| order.is_object());
    if hidden.is_none() && order.is_none() {
        return;
    }
    let mut of = |provider: &Value, name: &str, change: &dyn Fn(&mut Vec<Value>)| {
        let provider = provider.as_str().unwrap_or_default();
        if preferences[provider].is_null() {
            preferences[provider] = json!({ "hiddenModels": [], "modelOrder": [] });
        }
        if let Some(list) = preferences[provider][name].as_array_mut() {
            change(list);
        }
    };
    for change in hidden.into_iter().flatten() {
        of(&change["provider"], "hiddenModels", &|list| {
            list.retain(|model| *model != change["model"]);
            if change["hidden"] == true {
                list.push(change["model"].clone());
            }
        });
    }
    if let Some(order) = order {
        of(&order["provider"], "modelOrder", &|list| {
            *list = order["modelOrder"].as_array().cloned().unwrap_or_default();
        });
    }
    set(file, "providerModelPreferences", preferences);
}

// --- Accounts ---

type Secrets = Vec<(String, Option<String>)>;

fn is_id(text: &str) -> bool {
    text.len() <= 64
        && text.starts_with(|first: char| first.is_ascii_alphabetic())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
}

fn is_variable(text: &str) -> bool {
    (1..=128).contains(&text.len())
        && !text.starts_with(|first: char| first.is_ascii_digit())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn instance(
    file: &mut Map<String, Value>,
    change: &Value,
    secrets: &mut Secrets,
) -> Result<(), Refused> {
    let id = change["instanceId"].as_str().unwrap_or_default();
    if !is_id(id) {
        return Err(refused("This name for an account is not valid."));
    }
    let mut all = now(file, "providerInstances");
    let Some(record) = all.as_object_mut() else {
        return Err(refused("The accounts in the settings are not valid."));
    };
    let before = record.get(id).cloned();
    if change["operation"] == "remove" {
        record.shift_remove(id);
        drop_secrets(id, before.as_ref(), None, secrets);
        set(file, "providerInstances", all);
        if before.is_some_and(|before| before["driver"] != id) {
            forget(file, id);
        }
        return Ok(());
    }
    if change["operation"] == "create" && before.is_some() {
        return Err(Refused {
            operation: "create-provider-instance",
            instance: Some(id.to_owned()),
            message: format!("There is an account {id} already."),
        });
    }
    let mut next = change["instance"].clone();
    if !is_ours(&next) {
        return Err(refused("The Rust server runs only Claude and Codex."));
    }
    // One switch, not two that can disagree.
    if let Some(on) = next["config"]["enabled"].as_bool() {
        next["enabled"] = json!(on && next["enabled"] != false);
        if let Some(config) = next["config"].as_object_mut() {
            config.shift_remove("enabled");
        }
    }
    for variable in next
        .get_mut("environment")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let name = variable["name"].as_str().unwrap_or_default().to_owned();
        if !is_variable(&name) {
            return Err(refused(format!(
                "This is not a valid name for a variable: {name}"
            )));
        }
        if !variable["secret"].is_null() || variable["value"].is_object() {
            return Err(refused(
                "The Rust server cannot read values from a password manager yet.",
            ));
        }
        let value = variable["value"].as_str().unwrap_or_default().to_owned();
        let kept = variable["valueRedacted"] == true && value.is_empty();
        if let Some(variable) = variable.as_object_mut() {
            variable.shift_remove("valueRedacted");
        }
        if variable["sensitive"] != true {
            continue;
        }
        variable["value"] = json!("");
        if !value.is_empty() {
            secrets.push((secret_name(id, &name), Some(value)));
        } else if !(kept && has_secret(before.as_ref(), &name)) {
            continue;
        }
        variable["valueRedacted"] = json!(true);
    }
    drop_secrets(id, before.as_ref(), Some(&next), secrets);
    record.insert(id.to_owned(), next);
    set(file, "providerInstances", all);
    Ok(())
}

fn variables(instance: Option<&Value>) -> impl Iterator<Item = &Value> {
    instance
        .and_then(|instance| instance["environment"].as_array())
        .into_iter()
        .flatten()
}

fn has_secret(instance: Option<&Value>, name: &str) -> bool {
    variables(instance)
        .any(|variable| variable["name"] == name && variable["valueRedacted"] == true)
}

/// Values that no variable uses any more.
fn drop_secrets(id: &str, before: Option<&Value>, after: Option<&Value>, secrets: &mut Secrets) {
    for name in variables(before).filter_map(|variable| variable["name"].as_str()) {
        if has_secret(before, name) && !has_secret(after, name) {
            secrets.push((secret_name(id, name), None));
        }
    }
}

/// A new account that gets the id of a removed one must not take over what named the old one.
fn forget(file: &mut Map<String, Value>, id: &str) {
    for name in [
        "defaultModelSelection",
        "fallbackModelSelection",
        "sourceControlWriterModelSelection",
        "reviewGuideModelSelection",
        "speechPostProcessingModelSelection",
        "textGenerationModelSelection",
    ] {
        if now(file, name)["instanceId"] == id {
            file.shift_remove(name);
        }
    }
    for (name, field) in [("accountPriority", "instanceId"), ("favorites", "provider")] {
        if let Some(list) = file.get_mut(name).and_then(Value::as_array_mut) {
            list.retain(|entry| entry[field] != id);
        }
    }
    if let Some(all) = file
        .get_mut("providerModelPreferences")
        .and_then(Value::as_object_mut)
    {
        all.shift_remove(id);
    }
    for project in entries(file.get_mut("projectSettingsOverrides")) {
        let Some(project) = project.as_object_mut() else {
            continue;
        };
        project
            .retain(|name, value| !(name.ends_with("ModelSelection") && value["instanceId"] == id));
        if let Some(switches) = project
            .get_mut("providerInstances")
            .and_then(Value::as_object_mut)
        {
            switches.shift_remove(id);
        }
    }
}

// --- Secret values ---

fn secret_name(instance: &str, variable: &str) -> String {
    let code = |text: &str| BASE64_URL_SAFE_NO_PAD.encode(text);
    format!("provider-env-{}-{}", code(instance), code(variable))
}

fn secret_file(folder: &Path, name: &str) -> PathBuf {
    folder.join("secrets").join(format!("{name}.bin"))
}

fn store_secret(folder: &Path, name: &str, value: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(folder.join("secrets"))?;
    crate::activity::replace(&secret_file(folder, name), value)
}

/// The secret value of a variable of an account.
pub fn secret_of(folder: &Path, instance: &str, variable: &str) -> Option<String> {
    let value = std::fs::read(secret_file(folder, &secret_name(instance, variable))).ok()?;
    String::from_utf8(value).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn try_out(file: &str, asks: &[Value]) -> (Value, PathBuf) {
        let folder = std::env::temp_dir().join(crate::time::uuid());
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("settings.json"), file).unwrap();
        let settings = crate::settings::Settings::open(&folder);
        for ask in asks {
            assert!(change(&settings, &folder, ask).is_ok());
        }
        ((*settings.get()).clone(), folder)
    }

    #[test]
    fn keeps_secrets_out_of_the_file_and_the_window() {
        let account = |value: Value| {
            json!({ "providerInstanceMutation": { "operation": "upsert", "instanceId": "work", "instance": {
                "driver": "codex", "config": { "enabled": false },
                "environment": [{ "name": "KEY", "value": value, "sensitive": true, "valueRedacted": value == "" }],
            }}})
        };
        let (file, folder) = try_out(
            r#"{"mcpServers":{"a":{"x":"w0rd"}},"own":1}"#,
            &[account(json!("s3cret")), account(json!(""))],
        );
        assert!(!file.to_string().contains("s3cret"));
        assert_eq!(secret_of(&folder, "work", "KEY").as_deref(), Some("s3cret"));
        assert_eq!(file["providerInstances"]["work"]["enabled"], false);
        assert_eq!(
            (&file["own"], &file["mcpServers"]["a"]["x"]),
            (&json!(1), &json!("w0rd"))
        );
        let window = full(&file).to_string();
        assert!(!window.contains("w0rd") && window.contains(r#""valueRedacted":true"#));
        let settings = crate::settings::Settings::open(&folder);
        let remove =
            json!({ "providerInstanceMutation": { "operation": "remove", "instanceId": "work" } });
        assert!(change(&settings, &folder, &remove).is_ok());
        assert_eq!(secret_of(&folder, "work", "KEY"), None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_failed_change_leaves_every_secret_as_it_was() {
        let account = |one: &str, two: &str| {
            let variable = |name: &str, value: &str| json!({ "name": name, "value": value, "sensitive": true });
            json!({ "providerInstanceMutation": { "operation": "upsert", "instanceId": "work", "instance": {
                "driver": "codex", "environment": [variable("ONE", one), variable("TWO", two)],
            }}})
        };
        let (_, folder) = try_out("{}", &[account("old", "old")]);
        let blocked = secret_file(&folder, &secret_name("work", "TWO"));
        std::fs::remove_file(&blocked).unwrap();
        std::fs::create_dir(&blocked).unwrap();
        let settings = crate::settings::Settings::open(&folder);
        assert!(change(&settings, &folder, &account("new", "new")).is_err());
        assert_eq!(secret_of(&folder, "work", "ONE").as_deref(), Some("old"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn stores_only_what_differs() {
        let (file, folder) = try_out(
            r#"{"defaultRuntimeMode":"approval-required"}"#,
            &[json!({ "patch": {
                "defaultRuntimeMode": "full-access", "threadTitleInstructions": "short",
                "setModelsHidden": [{ "provider": "codex", "model": "a", "hidden": true }],
                "setModelFavorites": [{ "provider": "codex", "model": "b", "favorite": true }],
                "projectSettingsOverrides": { "p": { "defaultAutoPull": true } },
            }})],
        );
        assert_eq!(
            file,
            json!({
                "threadTitleInstructions": "short",
                "projectSettingsOverrides": { "p": { "defaultAutoPull": true } },
                "favorites": [{ "provider": "codex", "model": "b" }],
                "providerModelPreferences": { "codex": { "hiddenModels": ["a"], "modelOrder": [] } },
            })
        );
        let settings = crate::settings::Settings::open(&folder);
        for patch in [
            json!({ "mcpServers": {} }),
            json!({ "defaultRuntimeMode": 5 }),
            json!({ "nonsense": 1 }),
        ] {
            assert!(change(&settings, &folder, &json!({ "patch": patch })).is_err());
        }
        std::fs::write(settings.path(), "{broken").unwrap();
        assert!(
            change(
                &settings,
                &folder,
                &json!({ "patch": { "threadTitleInstructions": "x" } })
            )
            .is_err()
        );
        assert_eq!(std::fs::read(settings.path()).unwrap(), b"{broken");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
