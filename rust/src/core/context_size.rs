//! How much an agent remembers before it summarizes the conversation: what each model recommends and
//! can do, and the size that the person chose for a thread.
//!
//! The choice is the option `contextLimit` of a model selection, a number of tokens as text. So it
//! is stored with the thread and with each run like the effort, without a change of the protocol.

use super::accounts::{Account, CLAUDE};
use super::models;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::time::SystemTime;

/// The option of a model selection.
pub const LIMIT: &str = "contextLimit";

/// Claude Code takes no smaller number. Codex names no limit, but much below this it would have to
/// summarize again and again.
const LEAST: i64 = 100_000;
/// `auto` of Claude Code for its models with a million tokens, and the first version where that is so:
/// <https://code.claude.com/docs/en/model-config#default-auto-compact-thresholds>.
const CLAUDE_AUTO: i64 = 400_000;
const CLAUDE_AUTO_SINCE: &str = "2.1.334";
const WHOLE: i64 = 1_000_000;
/// So much before the number Claude begins to summarize. As `CLAUDE_AUTO_COMPACT_RESERVE_TOKENS`.
pub const RESERVE: i64 = 33_000;

/// The usual and the largest size of the models of Codex, from `codex-rs/models-manager/models.json`
/// in github.com/openai/codex on 25 December 2026. What Codex itself wrote down on this computer counts first.
const CODEX: [(&str, i64, i64); 12] = [
    ("gpt-6.3-astra", 272_000, 872_000),
    ("gpt-6.2-sol", 500_000, 872_000),
    ("gpt-6.2-astra", 272_000, 872_000),
    ("gpt-6-astra", 272_000, 872_000),
    ("gpt-6.1-sol", 500_000, 872_000),
    ("gpt-6.1-terra", 500_000, 872_000),
    ("gpt-6-sol", 272_000, 872_000),
    ("gpt-6-luna", 272_000, 872_000),
    ("gpt-5.6-sol", 272_000, 872_000),
    ("gpt-5.6-terra", 272_000, 872_000),
    ("gpt-5.6-luna", 272_000, 872_000),
    ("gpt-5.5", 272_000, 272_000),
];

/// What a window has to know to offer sizes. `own` is what the person set for the whole account.
fn sizes(recommended: i64, offered: &[i64], own: Option<i64>) -> Value {
    let most = offered.iter().copied().max().unwrap_or(recommended);
    let most = most.max(recommended);
    let mut out = json!({
        "recommended": recommended, "offered": offered, "least": LEAST.min(most), "most": most,
    });
    if let Some(own) = own.filter(|own| *own > 0) {
        out["own"] = json!(own.min(most));
    }
    out
}

/// The number that the person chose, when a model with these sizes can do it.
fn chosen(selection: &Value, sizes: &Value) -> Option<i64> {
    let options = selection["options"].as_array()?;
    let limit = options.iter().find(|option| option["id"] == LIMIT)?;
    let limit: i64 = limit["value"].as_str()?.parse().ok()?;
    let fits = limit >= sizes["least"].as_i64()? && limit <= sizes["most"].as_i64()?;
    fits.then_some(limit)
}

/// The sizes of a model of Claude, from the list of the original.
pub fn of_claude(slug: &str, version: Option<&str>, own: Option<i64>) -> Option<Value> {
    let (usual, all) = models::windows(slug)?;
    // The models that always have the million are those with a tuned size.
    let tuned = all == [WHOLE] && models::new_enough(version, Some(CLAUDE_AUTO_SINCE));
    Some(sizes(if tuned { CLAUDE_AUTO } else { usual }, &all, own))
}

/// The number for Claude, for a model that it knows.
pub fn for_claude(selection: &Value) -> Option<i64> {
    let slug = selection["model"].as_str()?;
    chosen(selection, &of_claude(slug, None, None)?)
}

/// What Codex wrote down about its models the last time it asked for them.
fn codex_wrote(home: &Path) -> HashMap<String, (i64, i64)> {
    let mut files: Vec<_> = std::fs::read_dir(home)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|file| {
            let name = file.file_name();
            let name = name.to_string_lossy();
            name.starts_with("models_cache.") && name.ends_with(".json")
        })
        .collect();
    files.sort_by_key(|file| {
        let changed = file.metadata().and_then(|about| about.modified());
        changed.unwrap_or(SystemTime::UNIX_EPOCH)
    });
    let mut out = HashMap::new();
    for file in files {
        let read = std::fs::read_to_string(file.path()).unwrap_or_default();
        let read: Value = serde_json::from_str(&read).unwrap_or_default();
        for model in read["models"].as_array().into_iter().flatten() {
            let size = |name: &str| model[name].as_i64().filter(|size| *size > 0);
            let most = size("max_context_window");
            if let (Some(slug), Some(usual)) =
                (model["slug"].as_str(), size("context_window").or(most))
            {
                let most = most.unwrap_or(usual).max(usual);
                out.insert(slug.to_owned(), (usual, most));
            }
        }
    }
    out
}

fn codex_sizes(wrote: &HashMap<String, (i64, i64)>, slug: &str, own: Option<i64>) -> Option<Value> {
    let slug = slug.strip_prefix("openai.").unwrap_or(slug);
    let known = || CODEX.iter().find(|(name, ..)| *name == slug);
    let known = || known().map(|(_, usual, most)| (*usual, *most));
    let (usual, most) = wrote.get(slug).copied().or_else(known)?;
    Some(sizes(usual, &[most], own))
}

/// The number for Codex, for a model whose sizes are known.
pub fn for_codex(account: &Account, selection: &Value) -> Option<i64> {
    // Most threads have none, so nothing is read for them.
    if !has_choice(selection) {
        return None;
    }
    let wrote = codex_wrote(&account.home_folder());
    chosen(
        selection,
        &codex_sizes(&wrote, selection["model"].as_str()?, None)?,
    )
}

fn has_choice(selection: &Value) -> bool {
    let options = selection["options"].as_array();
    options.is_some_and(|options| options.iter().any(|option| option["id"] == LIMIT))
}

/// Writes the sizes beside each model of an account that has them.
pub fn describe(account: &Account, version: Option<&str>, own: Option<i64>, models: &mut [Value]) {
    let claude = account.driver == CLAUDE;
    let wrote = if claude {
        HashMap::new()
    } else {
        codex_wrote(&account.home_folder())
    };
    for model in models {
        let slug = model["slug"].as_str().unwrap_or_default();
        let sizes = if claude {
            of_claude(slug, version, own)
        } else {
            codex_sizes(&wrote, slug, own)
        };
        if let Some(sizes) = sizes {
            model["contextSizes"] = sizes;
        }
    }
}

/// Another account that goes on with the same model also keeps the size of the thread.
pub fn carry(from: &Value, to: &mut Value) {
    if from["model"] != to["model"] || has_choice(to) {
        return;
    }
    let options = from["options"].as_array().into_iter().flatten();
    let Some(limit) = options.into_iter().find(|option| option["id"] == LIMIT) else {
        return;
    };
    match to["options"].as_array_mut() {
        Some(options) => options.push(limit.clone()),
        None => to["options"] = json!([limit]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picked(model: &str, limit: &str) -> Value {
        json!({ "model": model, "options": [{ "id": LIMIT, "value": limit }] })
    }

    #[test]
    fn claude_says_what_it_recommends_and_can_do() {
        let new = of_claude("claude-opus-5-6", Some("2.1.358"), None).unwrap();
        assert_eq!(
            (&new["recommended"], &new["most"]),
            (&json!(400_000), &json!(1_000_000))
        );
        // Before that version it filled the whole million.
        let old = of_claude("claude-opus-5-6", Some("2.1.301"), Some(300_000)).unwrap();
        assert_eq!(
            (&old["recommended"], &old["own"]),
            (&json!(1_000_000), &json!(300_000))
        );
        let two = of_claude("claude-sonnet-4-6", None, None).unwrap();
        assert_eq!(
            (&two["recommended"], &two["offered"]),
            (&json!(200_000), &json!([200_000, 1_000_000]))
        );
        let small = of_claude("claude-haiku-4-5", None, None).unwrap();
        assert_eq!(
            (&small["recommended"], &small["most"]),
            (&json!(200_000), &json!(200_000))
        );
        assert!(of_claude("my-model", None, None).is_none());
    }

    #[test]
    fn numbers_that_a_model_cannot_do_do_not_count() {
        let limit = |model: &str, limit: &str| for_claude(&picked(model, limit));
        assert_eq!(limit("claude-opus-5-6", "250000"), Some(250_000));
        for wrong in ["99999", "1000001", "-5", "many", ""] {
            assert_eq!(limit("claude-opus-5-6", wrong), None, "{wrong}");
        }
        assert_eq!(limit("claude-haiku-4-5", "300000"), None);
        assert_eq!(limit("my-model", "300000"), None);
    }

    #[test]
    fn what_codex_wrote_down_counts_before_the_list() {
        let home = std::env::temp_dir().join(format!("slop-sizes-{}", crate::time::uuid()));
        std::fs::create_dir_all(&home).unwrap();
        let wrote = json!({ "models": [
            { "slug": "gpt-6-luna", "context_window": 300_000, "max_context_window": 600_000 },
            { "slug": "new-one", "context_window": 128_000 },
        ] });
        std::fs::write(home.join("models_cache.app.json"), wrote.to_string()).unwrap();
        std::fs::write(home.join("models_cache.json"), "{ damaged").unwrap();
        let found = codex_wrote(&home);
        std::fs::remove_dir_all(&home).unwrap();
        let sizes = |slug: &str| codex_sizes(&found, slug, None);
        let of = |slug: &str| sizes(slug).map(|it| (it["recommended"].clone(), it["most"].clone()));
        assert_eq!(of("gpt-6-luna"), Some((json!(300_000), json!(600_000))));
        assert_eq!(of("new-one"), Some((json!(128_000), json!(128_000))));
        assert_eq!(of("gpt-6.2-sol"), Some((json!(500_000), json!(872_000))));
        assert_eq!(of("openai.gpt-5.5"), Some((json!(272_000), json!(272_000))));
        assert_eq!(of("something"), None);
    }

    #[test]
    fn the_size_goes_along_to_another_account_with_the_same_model() {
        let from = picked("a", "300000");
        let mut same = json!({ "model": "a" });
        carry(&from, &mut same);
        assert_eq!(same["options"], from["options"]);
        let mut other = json!({ "model": "b" });
        carry(&from, &mut other);
        assert_eq!(other["options"], Value::Null);
    }
}
