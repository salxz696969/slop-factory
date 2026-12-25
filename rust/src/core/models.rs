//! The models of Claude and what the original knows of those of Codex, from the list that it comes
//! with; what a choice of model and options means for Claude; and which versions of both work here.

use super::accounts::{CLAUDE, CODEX};
use super::context_size;
use crate::config::VERSION;
use serde_json::{Value, json};
use std::sync::OnceLock;

/// The list of the original, so an update of that file updates this server too.
const MANIFEST: &str = include_str!("../../../apps/server/src/provider/model-manifest.json");

fn everything() -> &'static Value {
    static PARSED: OnceLock<Value> = OnceLock::new();
    PARSED.get_or_init(|| serde_json::from_str(MANIFEST).unwrap_or_default())
}

pub fn manifest() -> &'static Value {
    &everything()["providers"][CLAUDE]
}

/// Which models of Codex are old, which one is the usual one, and which need a newer Codex.
pub fn sort_codex(models: &mut [Value], version: Option<&str>) -> Vec<Value> {
    // Amazon's name for the same model.
    let family = |slug: &str| slug.strip_prefix("openai.").unwrap_or(slug).to_owned();
    let slug = |model: &Value| model["slug"].as_str().map(family).unwrap_or_default();
    let list = &everything()["providers"][CODEX];
    let entries = list["models"].as_array().map_or(&[][..], Vec::as_slice);
    for model in &mut *models {
        let entry = entries.iter().find(|entry| slug(entry) == slug(model));
        if entry.is_some_and(|entry| entry["status"] == "legacy") {
            model["isLegacy"] = true.into();
        }
    }
    let usual = &list["defaults"]["chat"];
    let usual = usual.as_str().unwrap_or_default();
    if models.iter().any(|model| slug(model) == usual) {
        for model in &mut *models {
            if slug(model) == usual {
                model["isDefault"] = true.into();
            } else if let Some(model) = model.as_object_mut() {
                model.shift_remove("isDefault");
            }
        }
    }
    let newer = entries.iter().filter(|entry| {
        let need = entry["adapter"]["codex"]["minVersion"].as_str();
        entry["status"] == "current"
            && !new_enough(version, need)
            && !models.iter().any(|model| slug(model) == slug(entry))
    });
    newer
        .map(|entry| json!({ "slug": entry["slug"], "name": entry["name"], "minVersion": entry["adapter"]["codex"]["minVersion"] }))
        .collect()
}

/// Whether a version like `1.2.3` is in a range like `>=1.2.0 <2 || =1.0.5`.
fn is_in(version: &str, range: &str) -> bool {
    let numbers = |version: &str| {
        let mut parts = version.split('.').map(|part| part.parse().unwrap_or(0));
        [(); 3].map(|()| parts.next().unwrap_or(0_u32))
    };
    let have = numbers(version);
    range.split("||").any(|group| {
        group.split_whitespace().all(|rule| {
            let at = rule.find(|c: char| c.is_ascii_digit()).unwrap_or(0);
            let (sign, need) = (&rule[..at], numbers(&rule[at..]));
            match sign {
                ">=" => have >= need,
                ">" => have > need,
                "<=" => have <= need,
                "<" => have < need,
                _ => have == need,
            }
        })
    })
}

/// What the original says about working with this version of an agent. As
/// `resolveProviderCompatibility`.
pub fn compatibility(driver: &str, version: Option<&str>) -> Option<Value> {
    let policy = everything()["compatibility"]
        .as_array()?
        .iter()
        .find(|policy| {
            let range = policy["t3CodeRange"].as_str();
            policy["driver"] == driver && range.is_some_and(|range| is_in(&VERSION, range))
        })?;
    // Builds with a longer name stay unknown.
    let version = version.filter(|version| {
        let parts = version.split('.').map(str::parse::<u32>);
        parts.clone().count() == 3 && parts.into_iter().all(|part| part.is_ok())
    });
    let found = version.and_then(|version| {
        let ranges = policy["ranges"].as_array()?;
        ranges
            .iter()
            .find(|one| is_in(version, one["range"].as_str().unwrap_or_default()))
    });
    let status = found.map_or("unknown", |found| {
        found["status"].as_str().unwrap_or("unknown")
    });
    let message = match status {
        "broken" => {
            "This provider version is known to be incompatible with this Slop Factory release."
        }
        "unsupported" => {
            "This provider version is outside the supported range for this Slop Factory release."
        }
        "graceful" => {
            "This provider version has limited compatibility with this Slop Factory release."
        }
        _ => "",
    };
    let (one, range) = (&policy["recommendedVersion"], &policy["recommendedRange"]);
    let message = match one.as_str().or(range.as_str()) {
        _ if message.is_empty() => None,
        Some(better) => Some(format!("{message} Use {better}.")),
        None => Some(message.to_owned()),
    };
    Some(json!({
        "status": status, "message": message, "recommendedVersion": one, "recommendedRange": range,
    }))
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

/// The usual size of what a model remembers and all that it offers, in tokens.
pub fn windows(name: &str) -> Option<(i64, Vec<i64>)> {
    let model = known_model(name)?;
    let profile = &manifest()["profiles"][model["profile"].as_str()?];
    let adapter = &profile["adapter"]["claudeCode"];
    if let Some(size) = adapter["fixedContextWindowTokens"].as_i64() {
        return Some((size, vec![size]));
    }
    let all = adapter["contextWindowTokens"].as_object()?;
    let options = profile["capabilities"]["optionDescriptors"].as_array()?;
    let option = options.iter().find(|one| one["id"] == "contextWindow")?;
    let usual = option["options"].as_array()?.iter();
    let usual = usual.clone().find(|size| size["isDefault"] == true)?["id"].as_str()?;
    let mut sizes: Vec<i64> = all.values().filter_map(Value::as_i64).collect();
    sizes.sort_unstable();
    Some((all.get(usual)?.as_i64()?, sizes))
}

/// What a choice of model and options means for the program.
pub struct Choice {
    pub model: String,
    pub effort: Option<String>,
    pub settings: Value,
    /// How much the model remembers, when the list says so.
    pub window: Option<i64>,
    /// The size that the person chose, if it is smaller than that.
    pub limit: Option<i64>,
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
    // A number of the person takes the smallest kind of the model that has room for it.
    let limit = context_size::for_claude(selection);
    let kinds = adapter["contextWindowTokens"].as_object();
    let roomy = limit.and_then(|limit| {
        let sizes = kinds?
            .iter()
            .filter_map(|(id, size)| Some((size.as_i64()?, id.as_str())));
        Some(sizes.filter(|(size, _)| *size >= limit).min()?.1)
    });
    let size = roomy
        .or_else(|| option("contextWindow").and_then(Value::as_str))
        .or_else(|| usual("contextWindow"))
        .unwrap_or_default();
    let slug = known
        .and_then(|model| model["slug"].as_str())
        .unwrap_or(name);
    let suffix = adapter["modelSuffixes"]["contextWindow"][size]
        .as_str()
        .unwrap_or_default();
    let window = adapter["fixedContextWindowTokens"]
        .as_i64()
        .or(adapter["contextWindowTokens"][size].as_i64());
    Choice {
        model: format!("{slug}{suffix}"),
        effort: effort.map(str::to_owned),
        settings,
        window,
        limit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_of_versions() {
        for (version, range, is_there) in [
            ("0.150.0", ">=0.149.0 <0.156.0", true),
            ("0.156.0", ">=0.149.0 <0.156.0", false),
            ("1.4.1", "=1.4.5 || =1.4.1", true),
            ("1.9.9", ">=1.5.22 <2", true),
            ("2.0.0", ">=1.5.22 <2", false),
        ] {
            assert_eq!(is_in(version, range), is_there, "{version} in {range}");
        }
        let advice = compatibility(CODEX, Some("0.150.0")).unwrap();
        assert_eq!(advice["status"], "unsupported");
        assert_eq!(compatibility(CODEX, None).unwrap()["status"], "unknown");
    }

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
        let sized = |limit: &str| {
            let options = json!([{ "id": "contextLimit", "value": limit }]);
            choice(&json!({ "model": "claude-sonnet-4-6", "options": options }))
        };
        let (small, large) = (sized("150000"), sized("300000"));
        assert_eq!(
            (&*small.model, small.limit),
            ("claude-sonnet-4-6", Some(150_000))
        );
        assert_eq!(
            (&*large.model, large.limit),
            ("claude-sonnet-4-6[1m]", Some(300_000))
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
