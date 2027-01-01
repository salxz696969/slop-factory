//! What only Google's Antigravity has: its models, limits and sign-in. It runs as the other agents of `acp.rs`.

use super::accounts::{Account, GOOGLE};
use super::limits;
use super::program;
use super::runs::text;
use crate::db::Failure;
use crate::time;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;
use tokio::time::timeout;

/// Standard Gemini context window in tokens.
pub(super) const GEMINI_WINDOW: i64 = 1_000_000;
const LEAST_WINDOW: i64 = 100_000;

/// Effort levels recognized on `agy models` entries, in display order.
const EFFORTS: [(&str, &str, &str, &[&str]); 6] = [
    ("minimal", "Minimal", "-minimal", &["(Minimal)"]),
    ("low", "Low", "-low", &["(Low)"]),
    ("medium", "Medium", "-medium", &["(Medium)"]),
    ("high", "High", "-high", &["(High)"]),
    (
        "xhigh",
        "Extra High",
        "-xhigh",
        &["(XHigh)", "(Extra High)"],
    ),
    ("max", "Max", "-max", &["(Max)"]),
];

fn strip_ascii_suffix<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let split = text.len().checked_sub(suffix.len())?;
    let (head, tail) = text.split_at_checked(split)?;
    tail.eq_ignore_ascii_case(suffix).then_some(head)
}

fn parse_effort_variant<'a>(slug: &'a str, name: &'a str) -> Option<(&'a str, &'a str, usize)> {
    let trimmed = name.trim();
    for (rank, &(_, _, slug_suffix, name_suffixes)) in EFFORTS.iter().enumerate() {
        let Some(base_slug) = slug.strip_suffix(slug_suffix) else {
            continue;
        };
        if !base_slug.starts_with("gemini-") || base_slug == "gemini-" {
            continue;
        }
        for &name_suffix in name_suffixes {
            if let Some(head) = strip_ascii_suffix(trimmed, name_suffix) {
                let base_name = head.trim();
                if !base_name.is_empty() {
                    return Some((base_slug, base_name, rank));
                }
            }
        }
    }
    None
}

fn context_sizes() -> Value {
    json!({
        "recommended": GEMINI_WINDOW,
        "offered": [GEMINI_WINDOW],
        "least": LEAST_WINDOW,
        "most": GEMINI_WINDOW,
    })
}

fn models(list: &str) -> Vec<Value> {
    struct Group {
        slug: String,
        name: String,
        default_rank: usize,
        variants: Vec<(usize, String)>,
    }

    enum Entry {
        Plain { slug: String, name: String },
        Grouped(Group),
    }

    let mut entries: Vec<Entry> = Vec::new();
    let mut group_at: HashMap<String, usize> = HashMap::new();
    let mut plain_slugs: HashMap<String, usize> = HashMap::new();

    for line in list.lines() {
        let Some((slug, name)) = line.split_once('\t') else {
            continue;
        };
        let slug = slug.trim();
        let name = name.trim();
        if !slug.starts_with("gemini-") {
            continue;
        }
        if let Some((base_slug, base_name, rank)) = parse_effort_variant(slug, name)
            && !plain_slugs.contains_key(base_slug)
        {
            if let Some(&index) = group_at.get(base_slug) {
                if let Entry::Grouped(group) = &mut entries[index]
                    && !group.variants.iter().any(|(seen, _)| *seen == rank)
                {
                    group.variants.push((rank, slug.to_owned()));
                }
            } else {
                let index = entries.len();
                group_at.insert(base_slug.to_owned(), index);
                entries.push(Entry::Grouped(Group {
                    slug: base_slug.to_owned(),
                    name: base_name.to_owned(),
                    default_rank: rank,
                    variants: vec![(rank, slug.to_owned())],
                }));
            }
            continue;
        }
        if !plain_slugs.contains_key(slug) && !group_at.contains_key(slug) {
            plain_slugs.insert(slug.to_owned(), entries.len());
            entries.push(Entry::Plain {
                slug: slug.to_owned(),
                name: name.to_owned(),
            });
        }
    }

    entries
        .into_iter()
        .map(|entry| match entry {
            Entry::Plain { slug, name } => json!({
                "slug": slug,
                "name": name,
                "capabilities": null,
                "contextSizes": context_sizes(),
            }),
            Entry::Grouped(mut group) => {
                let aliases: Vec<String> = group
                    .variants
                    .iter()
                    .map(|(_, slug)| slug.clone())
                    .collect();
                group.variants.sort_by_key(|(rank, _)| *rank);
                let default_id = EFFORTS[group.default_rank].0;
                let options: Vec<Value> = group
                    .variants
                    .iter()
                    .map(|&(rank, _)| {
                        let (id, label, _, _) = EFFORTS[rank];
                        let mut out = json!({ "id": id, "label": label });
                        if rank == group.default_rank {
                            out["isDefault"] = json!(true);
                        }
                        out
                    })
                    .collect();
                json!({
                    "slug": group.slug,
                    "name": group.name,
                    "aliases": aliases,
                    "capabilities": {
                        "optionDescriptors": [{
                            "id": "effort",
                            "label": "Reasoning",
                            "type": "select",
                            "options": options,
                            "currentValue": default_id,
                        }]
                    },
                    "contextSizes": context_sizes(),
                })
            }
        })
        .collect()
}

pub(super) fn resolve_model(selection: &Value, discovered: &[Value]) -> Result<String, Failure> {
    let raw = text(selection, "model");
    if !raw.starts_with("gemini-") {
        return Err("Choose a Gemini model for Google.".into());
    }
    let explicit = selection["options"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|option| option["id"] == "effort")
        .and_then(|option| option["value"].as_str());
    if let Some(entry) = discovered.iter().find(|model| {
        model["slug"] == raw
            || model["aliases"]
                .as_array()
                .is_some_and(|all| all.iter().any(|alias| alias == raw))
    }) {
        let base = entry["slug"].as_str().unwrap_or(raw);
        let descriptor = entry["capabilities"]["optionDescriptors"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|option| option["id"] == "effort");
        let Some(descriptor) = descriptor else {
            return Ok(base.to_owned());
        };
        let options = descriptor["options"].as_array();
        let offered = |id: &str| options.into_iter().flatten().any(|value| value["id"] == id);
        let implied = raw
            .strip_prefix(base)
            .and_then(|rest| rest.strip_prefix('-'))
            .filter(|id| offered(id));
        let first = options
            .into_iter()
            .flatten()
            .find_map(|value| value["id"].as_str());
        let usual = options
            .into_iter()
            .flatten()
            .find(|value| value["isDefault"] == true)
            .and_then(|value| value["id"].as_str())
            .or_else(|| descriptor["currentValue"].as_str())
            .or(first);
        let chosen = explicit.filter(|id| offered(id)).or(implied).or(usual);
        if let Some(effort) = chosen {
            let candidate = format!("{base}-{effort}");
            if let Some(alias) = entry["aliases"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .find(|alias| *alias == candidate)
            {
                return Ok(alias.to_owned());
            }
            return Ok(candidate);
        }
        return Ok(base.to_owned());
    }
    if let Some(effort) = explicit
        && let Some(&(_, _, suffix, _)) = EFFORTS.iter().find(|&&(id, ..)| id == effort)
    {
        let base = EFFORTS
            .iter()
            .find_map(|&(_, _, known, _)| raw.strip_suffix(known))
            .unwrap_or(raw);
        return Ok(format!("{base}{suffix}"));
    }
    Ok(raw.to_owned())
}

fn parse_version(output: &str) -> Option<String> {
    let line = output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let version = line.strip_prefix('v').unwrap_or(line);
    (!version.is_empty()).then(|| version.to_owned())
}

fn parse_login_status(success: bool, output: &str) -> Value {
    if !success {
        return json!({ "status": "unauthenticated" });
    }
    let email = output
        .split_whitespace()
        .map(|word| word.trim_matches(|ch: char| matches!(ch, '.' | ',' | '(' | ')' | ':' | ';')))
        .find(|word| {
            let Some((left, right)) = word.split_once('@') else {
                return false;
            };
            !left.is_empty() && right.contains('.')
        });
    let mut auth = json!({ "status": "authenticated", "label": "Google", "canLogout": false });
    if let Some(email) = email {
        auth["email"] = json!(email);
    }
    auth
}

async fn run_agy(program: &Path, account: &Account, args: &[&str]) -> Option<(bool, String)> {
    let mut command = program::command(program);
    account.prepare(&mut command);
    let result = command.args(args).kill_on_drop(true).output().await.ok()?;
    let stdout = String::from_utf8_lossy(&result.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&result.stderr);
    let combined = if stdout.trim().is_empty() {
        stderr.into_owned()
    } else {
        stdout
    };
    Some((result.status.success(), combined))
}

async fn read_limits(program: &Path, account: &Account) -> Value {
    let Some((ok, text)) = run_agy(program, account, &["usage", "--json"]).await else {
        return limits::unavailable("probeFailed", None);
    };
    if !ok {
        return limits::unavailable("probeFailed", None);
    }
    let parsed = serde_json::from_str::<Value>(&text).ok();
    limits::of_google(parsed.as_ref())
}

async fn read_auth(program: &Path, account: &Account) -> Option<Value> {
    let (ok, text) = run_agy(program, account, &["login", "--status"]).await?;
    Some(parse_login_status(ok, &text))
}

pub(super) async fn discover(program: &Path, account: &Account) -> Result<Vec<Value>, Failure> {
    let Some((ok, text)) = run_agy(program, account, &["models"]).await else {
        return Err("Could not run Google Antigravity CLI.".into());
    };
    let found = models(&text);
    if !ok || found.is_empty() {
        return Err("Google returned no Gemini models.".into());
    }
    Ok(found)
}

/// Fast refresh of only limits and sign-in status, without re-discovering models.
pub async fn provider_limits(account: &Account) -> Value {
    let mut out = json!({
        "instanceId": account.id,
        "driver": GOOGLE,
        "displayName": account.name,
        "enabled": account.enabled,
        "auth": { "status": "unknown" },
        "usageLimits": limits::unavailable("probeFailed", None),
    });
    if !account.enabled {
        return out;
    }
    let Ok(program) = account.program() else {
        return out;
    };
    let looked = timeout(Duration::from_secs(20), async {
        tokio::join!(read_auth(&program, account), read_limits(&program, account))
    })
    .await;
    if let Ok((auth, usage_limits)) = looked {
        if let Some(auth) = auth {
            out["auth"] = auth;
        }
        out["usageLimits"] = usage_limits;
    }
    out
}

pub async fn provider(account: &Account) -> Value {
    let mut out = json!({
        "instanceId": account.id,
        "driver": GOOGLE,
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
        "setup": { "canAuthenticate": true, "canInstall": false },
        "continuation": { "groupKey": "antigravity:default" },
    });
    if !account.enabled {
        return out;
    }
    let program = match account.program() {
        Ok(program) => program,
        Err(message) => {
            out["status"] = json!("error");
            out["message"] = json!(message);
            return out;
        }
    };
    out["installed"] = json!(true);
    let looked = timeout(Duration::from_secs(20), async {
        tokio::join!(
            discover(&program, account),
            read_auth(&program, account),
            read_limits(&program, account),
            run_agy(&program, account, &["--version"]),
        )
    })
    .await;
    match looked {
        Ok((found, auth, usage_limits, version)) => {
            if let Some((true, text)) = version
                && let Some(ver) = parse_version(&text)
            {
                out["version"] = json!(ver);
            }
            if let Some(auth) = auth {
                out["auth"] = auth;
            }
            out["usageLimits"] = usage_limits;
            match found {
                Ok(found) => {
                    out["status"] = json!("ready");
                    if out["auth"]["status"] != "authenticated" {
                        out["auth"] = json!({ "status": "authenticated", "label": "Google", "canLogout": false });
                    }
                    out["models"] = json!(found);
                }
                Err(err) => {
                    out["status"] = json!("error");
                    out["message"] = if out["auth"]["status"] == "unauthenticated" {
                        json!("Sign in to use it.")
                    } else {
                        json!(err.to_string())
                    };
                }
            }
        }
        Err(_) => {
            out["status"] = json!("error");
            out["message"] = json!("Google model discovery timed out.");
            out["usageLimits"] = limits::unavailable("probeFailed", None);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lists_gemini_models_reported_by_the_cli() {
        let list = models(
            "Fetching available models...\ngemini-example\tGemini Example\r\nother\tOther\n",
        );
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["slug"], "gemini-example");
        assert_eq!(list[0]["name"], "Gemini Example");
        assert_eq!(list[0]["contextSizes"]["recommended"], GEMINI_WINDOW);
    }

    #[test]
    fn groups_gemini_effort_variants_into_reasoning_options() {
        let raw = "\
Fetching available models...
gemini-4-neon-high\tGemini Neon (High)
gemini-4-neon-xhigh\tGemini Neon (XHigh)
gemini-4-neon-medium\tGemini Neon (Medium)
gemini-4-neon-low\tGemini Neon (Low)
gemini-4-carbon-medium\tGemini Carbon (Medium)
gemini-4-carbon-high\tGemini Carbon (High)
gemini-4-carbon-low\tGemini Carbon (Low)
gemini-pro-orchestrator-neon\tOrchestrator (Neon)
claude-opus-5-5-high\tClaude Opus 5.5 (High)
";
        let list = models(raw);
        assert_eq!(list.len(), 3);

        assert_eq!(list[0]["slug"], "gemini-4-neon");
        assert_eq!(list[0]["name"], "Gemini Neon");
        let neon_opt = &list[0]["capabilities"]["optionDescriptors"][0];
        assert_eq!(neon_opt["id"], "effort");
        assert_eq!(neon_opt["currentValue"], "high");
        let neon_ids: Vec<&str> = neon_opt["options"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v["id"].as_str())
            .collect();
        assert_eq!(neon_ids, ["low", "medium", "high", "xhigh"]);
        assert_eq!(neon_opt["options"][2]["isDefault"], true);
        assert_eq!(neon_opt["options"][3]["label"], "Extra High");

        assert_eq!(list[1]["slug"], "gemini-4-carbon");
        assert_eq!(list[1]["name"], "Gemini Carbon");
        assert_eq!(
            list[1]["capabilities"]["optionDescriptors"][0]["currentValue"],
            "medium"
        );

        assert_eq!(list[2]["slug"], "gemini-pro-orchestrator-neon");
        assert_eq!(list[2]["name"], "Orchestrator (Neon)");
        assert!(list[2]["capabilities"].is_null());

        assert_eq!(
            resolve_model(&json!({ "model": "gemini-4-neon" }), &list).unwrap(),
            "gemini-4-neon-high"
        );
        assert_eq!(
            resolve_model(
                &json!({
                    "model": "gemini-4-neon",
                    "options": [{ "id": "effort", "value": "xhigh" }]
                }),
                &list
            )
            .unwrap(),
            "gemini-4-neon-xhigh"
        );
        assert_eq!(
            resolve_model(
                &json!({
                    "model": "gemini-4-neon",
                    "options": [{ "id": "effort", "value": "max" }]
                }),
                &list
            )
            .unwrap(),
            "gemini-4-neon-high"
        );
        assert_eq!(
            resolve_model(&json!({ "model": "gemini-4-neon-low" }), &list).unwrap(),
            "gemini-4-neon-low"
        );
        assert_eq!(
            resolve_model(
                &json!({
                    "model": "gemini-4-neon-low",
                    "options": [{ "id": "effort", "value": "medium" }]
                }),
                &list
            )
            .unwrap(),
            "gemini-4-neon-medium"
        );
        assert_eq!(
            resolve_model(
                &json!({
                    "model": "gemini-pro-orchestrator-neon",
                    "options": [{ "id": "effort", "value": "high" }]
                }),
                &list
            )
            .unwrap(),
            "gemini-pro-orchestrator-neon"
        );
    }

    #[test]
    fn parses_agy_login_status_and_version() {
        let ok = parse_login_status(true, "Signed in as user@example.com (Google OAuth).\n");
        assert_eq!(ok["status"], "authenticated");
        assert_eq!(ok["email"], "user@example.com");
        assert_eq!(ok["label"], "Google");

        let out = parse_login_status(false, "Not signed in.\n");
        assert_eq!(out["status"], "unauthenticated");

        assert_eq!(parse_version("1.6.4\r\n").as_deref(), Some("1.6.4"));
        assert_eq!(parse_version("v2.0.0\n").as_deref(), Some("2.0.0"));
    }
}
