//! The models of Claude, from the list that the original comes with, and what a choice of model and
//! options means for its program.

use super::accounts::CLAUDE;
use serde_json::{Value, json};
use std::sync::OnceLock;

/// The list of the original, so an update of that file updates this server too.
const MANIFEST: &str = include_str!("../../../apps/server/src/provider/model-manifest.json");

pub fn manifest() -> &'static Value {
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
pub fn new_enough(have: Option<&str>, need: Option<&str>) -> bool {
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

pub fn needs(model: &Value) -> Option<&str> {
    model["adapter"]["claudeCode"]["minVersion"].as_str()
}

pub fn list(version: Option<&str>) -> Vec<Value> {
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

/// The models that need a newer program than this one.
pub fn too_new(version: Option<&str>) -> Vec<Value> {
    let models = manifest()["models"].as_array().into_iter().flatten();
    models
        .filter(|model| !new_enough(version, needs(model)))
        .map(|model| json!({ "slug": model["slug"], "name": model["name"], "minVersion": needs(model) }))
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
            list(Some(version))
                .iter()
                .any(|model| model["slug"] == "claude-fable-5-2")
        };
        assert!(!has("2.1.301"));
        assert!(has("2.1.321"));
    }
}
