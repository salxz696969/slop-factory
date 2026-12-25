//! How much of its plan an account has used. As `claudeUsageLimits.ts`, `codexUsageLimits.ts` and
//! `usageLimits.ts`: Claude and Codex say it themselves, when they are asked and while they work.

use super::runs::text;
use super::turn::merge;
use crate::time;
use serde_json::{Value, json};
use std::collections::HashMap;

const SESSION: i64 = 5 * 60;
const WEEK: i64 = 7 * 24 * 60;
const MONTH: i64 = 30 * 24 * 60;

/// Between two looks at accounts that do not tell by themselves what changed.
pub const PAUSE: std::time::Duration = std::time::Duration::from_secs(5 * 60);

pub fn unavailable(reason: &str, message: Option<&str>) -> Value {
    let mut out = json!({
        "checkedAt": time::now(), "windows": [], "unavailable": { "reason": reason },
    });
    if let Some(message) = message {
        out["unavailable"]["message"] = json!(message);
    }
    out
}

fn is_failed(limits: &Value) -> bool {
    limits["unavailable"]["reason"] == "probeFailed"
}

fn window(id: &str, kind: &str, label: &str, minutes: Option<i64>, used: f64) -> Value {
    let mut out = json!({ "id": id, "kind": kind, "label": label });
    if let Some(minutes) = minutes {
        out["windowDurationMins"] = json!(minutes);
    }
    out["usedPercent"] = json!(used.clamp(0.0, 100.0));
    out
}

fn resets(mut window: Value, at: Option<String>) -> Value {
    if let Some(at) = at {
        window["resetsAt"] = json!(at);
    }
    window
}

fn from_seconds(value: &Value) -> Option<String> {
    let seconds = value.as_f64().filter(|seconds| *seconds > 0.0)?;
    Some(time::iso((seconds * 1000.0) as i64))
}

fn from_text(value: &Value) -> Option<String> {
    let at: jiff::Timestamp = value.as_str()?.parse().ok()?;
    Some(time::iso(at.as_millisecond()))
}

fn in_order(mut windows: Vec<Value>) -> Vec<Value> {
    windows.sort_by_key(|window| {
        let kind = ["session", "weekly", "monthly", "other"];
        let kind = kind.iter().position(|kind| window["kind"] == *kind);
        (kind, text(window, "id").to_owned())
    });
    windows
}

// --- Claude ---

const CLAUDE_WINDOWS: [(&str, &str, &str, i64); 2] = [
    ("five_hour", "session", "Session", SESSION),
    ("seven_day", "weekly", "Weekly", WEEK),
];

/// The weekly limit of one model.
fn of_model(name: &str, used: f64) -> Value {
    let mut id = String::from("seven_day_");
    for letter in name.to_lowercase().chars() {
        if letter.is_ascii_alphanumeric() {
            id.push(letter);
        } else if !id.ends_with('_') || id == "seven_day_" {
            id.push('_');
        }
    }
    window(&id, "weekly", name, Some(WEEK), used)
}

fn share(used: &Value, limit: &Value) -> Option<f64> {
    let (used, limit) = (used.as_f64()?, limit.as_f64()?);
    (used >= 0.0 && limit > 0.0).then(|| used / limit * 100.0)
}

fn spent(limits: &Value) -> Option<f64> {
    let spend = &limits["spend"];
    let (used, limit) = (&spend["used"], &spend["limit"]);
    let currency = |money: &Value| text(money, "currency").trim().to_owned();
    if spend["enabled"] == true
        && !currency(used).is_empty()
        && currency(used) == currency(limit)
        && used["exponent"].is_u64()
        && used["exponent"] == limit["exponent"]
        && let Some(share) = share(&used["amount_minor"], &limit["amount_minor"])
    {
        return Some(share);
    }
    let extra = &limits["extra_usage"];
    if extra["is_enabled"] != true {
        return None;
    }
    share(&extra["used_credits"], &extra["monthly_limit"])
        .or_else(|| extra["utilization"].as_f64().filter(|share| *share >= 0.0))
}

fn models_of(limits: &Value) -> impl Iterator<Item = (&str, f64, &Value)> {
    let all = limits["model_scoped"].as_array().into_iter().flatten();
    all.filter_map(|one| {
        let used = one["utilization"].as_f64()?;
        Some((one["display_name"].as_str()?, used, &one["resets_at"]))
    })
}

/// The answer to `get_usage`, or `None` when there was none.
pub fn of_claude(answer: Option<&Value>) -> Value {
    let Some(answer) = answer else {
        return unavailable("probeFailed", None);
    };
    let limits = &answer["rate_limits"];
    if answer["rate_limits_available"] != true {
        return unavailable("unsupported", None);
    }
    if !limits.is_object() {
        return unavailable("probeFailed", None);
    }
    let mut windows = Vec::new();
    for (id, kind, label, minutes) in CLAUDE_WINDOWS {
        if let Some(used) = limits[id]["utilization"].as_f64() {
            let window = window(id, kind, label, Some(minutes), used);
            windows.push(resets(window, from_text(&limits[id]["resets_at"])));
        }
    }
    for (name, used, at) in models_of(limits) {
        windows.push(resets(of_model(name, used), from_text(at)));
    }
    if let Some(used) = spent(limits) {
        windows.push(window(
            "monthly_spend",
            "monthly",
            "Monthly spend",
            None,
            used,
        ));
    }
    let mut out = json!({ "checkedAt": time::now(), "windows": in_order(windows) });
    let extra = &limits["extra_usage"];
    if extra["is_enabled"] == true && extra["monthly_limit"].as_f64() == Some(0.0) {
        out["zeroSpendCap"] = json!(true);
    }
    out
}

/// The model that has a limit of its own, as Claude calls it in `claude_event`.
pub fn own_model(answer: Option<&Value>) -> Option<String> {
    let limits = &answer?["rate_limits"];
    models_of(limits).next().map(|(name, ..)| name.to_owned())
}

/// What Claude says about its limits while it works.
pub fn claude_event(info: &Value, own_model: Option<&str>) -> Option<Value> {
    let used = info["utilization"].as_f64()? * 100.0;
    let id = info["rateLimitType"].as_str()?;
    let known = CLAUDE_WINDOWS.iter().find(|(known, ..)| *known == id);
    let window = match known {
        Some((id, kind, label, minutes)) => window(id, kind, label, Some(*minutes), used),
        None if id == "seven_day_overage_included" => of_model(own_model?, used),
        None => return None,
    };
    Some(resets(window, from_seconds(&info["resetsAt"])))
}

// --- Codex ---

/// The limits of the plan. Those of a single model are not shown.
pub fn codex_windows(limits: &Value) -> Vec<Value> {
    if let Some(id) = limits["limitId"].as_str()
        && !id.is_empty()
        && id != "codex"
    {
        return Vec::new();
    }
    let first = if matches!(limits["planType"].as_str(), Some("free" | "go")) {
        MONTH
    } else {
        SESSION
    };
    let mut out = Vec::new();
    for (id, usual) in [("primary", first), ("secondary", WEEK)] {
        let Some(used) = limits[id]["usedPercent"].as_f64() else {
            continue;
        };
        let minutes = limits[id]["windowDurationMins"].as_i64().unwrap_or(usual);
        let (kind, label) = match minutes {
            MONTH.. => ("monthly", "Monthly"),
            WEEK.. => ("weekly", "Weekly"),
            _ => ("session", "Session"),
        };
        let window = window(id, kind, label, Some(minutes), used);
        out.push(resets(window, from_seconds(&limits[id]["resetsAt"])));
    }
    let own = &limits["individualLimit"];
    if let Some(left) = own["remainingPercent"].as_f64() {
        let window = window(
            "individual",
            "monthly",
            "Monthly credit limit",
            None,
            100.0 - left,
        );
        out.push(resets(window, from_seconds(&own["resetsAt"])));
    }
    out
}

/// The answer to `account/rateLimits/read`.
pub fn of_codex(answer: &Value) -> Value {
    let named = &answer["rateLimitsByLimitId"]["codex"];
    let limits = if named.is_null() {
        &answer["rateLimits"]
    } else {
        named
    };
    let mut out = json!({ "checkedAt": time::now(), "windows": in_order(codex_windows(limits)) });
    let credits = &answer["rateLimitResetCredits"];
    if credits.is_object() {
        let count = credits["availableCount"].as_i64().unwrap_or(0).max(0);
        out["resetCredits"] = json!({ "availableCount": count });
        let all = credits["credits"].as_array().into_iter().flatten();
        let next = all
            .filter(|credit| credit["status"] == "available")
            .filter_map(|credit| credit["expiresAt"].as_i64())
            .min();
        if let Some(next) = next.and_then(|next| from_seconds(&json!(next))) {
            out["resetCredits"]["nextExpiresAt"] = json!(next);
        }
    }
    out
}

/// Whether this Codex uses the plan of the account it is signed in with, and not another service.
pub fn uses_plan(account: &Value, config: &Value) -> bool {
    if account["requiresOpenaiAuth"] != true || account["account"]["type"] == "apiKey" {
        return false;
    }
    let provider = config["model_provider"].as_str().unwrap_or("openai");
    let address = if provider == "openai" {
        &config["openai_base_url"]
    } else {
        match config["model_providers"].get(provider) {
            Some(provider) => &provider["base_url"],
            None => return false,
        }
    };
    let Some(address) = address.as_str().filter(|address| !address.is_empty()) else {
        return address.is_null() || address == "";
    };
    address.parse::<axum::http::Uri>().is_ok_and(|address| {
        address.scheme_str() == Some("https")
            && matches!(address.host(), Some("api.openai.com" | "chatgpt.com"))
    })
}

/// What Codex said last while it works. It names only what changed.
#[derive(Default)]
pub struct Heard(Value);

impl Heard {
    /// The limits that are others now.
    pub fn take(&mut self, limits: &Value) -> Vec<Value> {
        if limits["limitId"].as_str().is_some_and(|id| id != "codex") {
            return Vec::new();
        }
        let before = codex_windows(&self.0);
        if self.0.is_object() {
            for (name, value) in limits.as_object().into_iter().flatten() {
                self.0[name] = value.clone();
            }
        } else {
            self.0 = limits.clone();
        }
        let mut now = codex_windows(&self.0);
        now.retain(|window| !before.contains(window));
        now
    }
}

// --- What the app shows ---

/// Puts new values in the limits of an account. `None` when nothing changed.
pub fn changed(before: &Value, windows: Vec<Value>) -> Option<Value> {
    if windows.is_empty() || before["unavailable"]["reason"] == "unsupported" {
        return None;
    }
    let mut all: HashMap<String, Value> = HashMap::new();
    for window in before["windows"].as_array().into_iter().flatten() {
        all.insert(text(window, "id").to_owned(), window.clone());
    }
    let mut is_other = false;
    for window in windows {
        let held = all.entry(text(&window, "id").to_owned()).or_default();
        let mut next = if held.is_object() {
            held.clone()
        } else {
            json!({})
        };
        merge(&mut next, &window);
        is_other |= *held != next;
        *held = next;
    }
    if !is_other {
        return None;
    }
    let mut out = if before.is_object() {
        before.clone()
    } else {
        json!({ "unavailable": { "reason": "probeFailed" } })
    };
    out["checkedAt"] = json!(time::now());
    out["windows"] = json!(in_order(all.into_values().collect()));
    Some(out)
}

/// A look that failed does not take away what was known.
pub fn after_look(before: &Value, now: Value) -> Value {
    if before.is_object() && before["unavailable"].is_null() && is_failed(&now) {
        before.clone()
    } else {
        now
    }
}

/// Whether to look at this account again after `PAUSE`. As `refreshOnInterval`: Codex says itself
/// what changed, as long as it works.
pub fn looks_again(provider: &Value) -> bool {
    provider["enabled"] == true
        && (provider["driver"] != "codex"
            || (provider["auth"]["status"] != "unauthenticated"
                && (provider["status"] != "ready" || is_failed(&provider["usageLimits"]))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_tells_only_what_changed() {
        let mut heard = Heard::default();
        let first = heard.take(&json!({ "planType": "pro",
            "primary": { "usedPercent": 10, "resetsAt": 1_800_000_000 },
            "secondary": { "usedPercent": 101, "windowDurationMins": 10_080 } }));
        assert_eq!((first.len(), &first[1]["usedPercent"]), (2, &json!(100.0)));
        assert_eq!(first[0]["resetsAt"], "2027-01-15T08:00:00.000Z");
        let more = heard.take(&json!({ "primary": { "usedPercent": 20 } }));
        assert_eq!((more.len(), &more[0]["id"]), (1, &json!("primary")));
        assert!(
            heard
                .take(&json!({ "limitId": "other", "primary": { "usedPercent": 90 } }))
                .is_empty()
        );

        let before = json!({ "checkedAt": "", "windows": first });
        let after = changed(&before, more).unwrap();
        assert_eq!(after["windows"][0]["resetsAt"], "2027-01-15T08:00:00.000Z");
        assert_eq!(after["windows"][0]["usedPercent"], 20.0);
        assert!(changed(&after, after["windows"].as_array().unwrap().clone()).is_none());
    }

    #[test]
    fn only_a_plan_of_openai_counts() {
        let account = json!({ "requiresOpenaiAuth": true, "account": { "type": "chatgpt" } });
        for (config, uses) in [
            (json!({}), true),
            (json!({ "openai_base_url": "https://chatgpt.com/x" }), true),
            (json!({ "openai_base_url": "http://127.0.0.1:1" }), false),
            (json!({ "model_provider": "mine" }), false),
            (
                json!({ "model_provider": "mine", "model_providers": { "mine": {} } }),
                true,
            ),
        ] {
            assert_eq!(uses_plan(&account, &config), uses, "{config}");
        }
        assert!(!uses_plan(
            &json!({ "requiresOpenaiAuth": false }),
            &json!({})
        ));
    }
}
