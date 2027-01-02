//! How much of its plan an account has used. As `claudeUsageLimits.ts`, `codexUsageLimits.ts` and
//! `usageLimits.ts`: Claude and Codex say it themselves, when they are asked and while they work.

use super::runs::text;
use super::turn::merge;
use crate::time;
use jiff::tz::TimeZone;
use regex::Regex;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

const SESSION: i64 = 5 * 60;
const WEEK: i64 = 7 * 24 * 60;
const MONTH: i64 = 30 * 24 * 60;

/// Between two looks at accounts that do not tell by themselves what changed.
pub const PAUSE: Duration = Duration::from_secs(5 * 60);

/// Between two questions to a Claude that works. After an answer of the model it knows its limits without a request.
const BREATH: Duration = Duration::from_secs(5);

/// How long to wait with the next question to a Claude that works, after so many without a useful answer.
pub fn wait(failures: u32, is_end: bool) -> Duration {
    match failures {
        // The last answer of a turn always counts.
        0 if is_end => Duration::ZERO,
        _ => (BREATH * 2_u32.pow(failures.min(8))).min(PAUSE),
    }
}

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
    // Claude gives another part of a second each time, so the same reset would look like a new one.
    Some(time::iso(
        (at.as_millisecond() + 500).div_euclid(1000) * 1000,
    ))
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
    (used >= 0.0 && limit > 0.0).then_some(used / limit * 100.0)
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
        // Newer ones round up in the first number, and what Claude says while it works is not rounded up.
        let exact = limits[id]["utilization_precise"].as_f64();
        if let Some(used) = exact.or_else(|| limits[id]["utilization"].as_f64()) {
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

/// What Claude says about its limits after an answer: all of them, or from an older one the limit that is closest.
pub fn claude_event(info: &Value, own_model: Option<&str>) -> Vec<Value> {
    let mut windows = Vec::new();
    for (id, kind, label, minutes) in CLAUDE_WINDOWS {
        let now = &info["unifiedWindows"][id];
        if let Some(used) = now["utilization"].as_f64() {
            let window = window(id, kind, label, Some(minutes), used * 100.0);
            windows.push(resets(window, from_seconds(&now["resetsAt"])));
        }
    }
    if let Some(one) = closest(info, own_model)
        && windows.iter().all(|window| window["id"] != one["id"])
    {
        windows.push(one);
    }
    windows
}

fn closest(info: &Value, own_model: Option<&str>) -> Option<Value> {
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

/// The limits of the plan in the answer to `account/rateLimits/read`.
pub fn of_plan(answer: &Value) -> &Value {
    let named = &answer["rateLimitsByLimitId"]["codex"];
    if named.is_null() {
        &answer["rateLimits"]
    } else {
        named
    }
}

/// The answer to `account/rateLimits/read`.
pub fn of_codex(answer: &Value) -> Value {
    let limits = of_plan(answer);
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

// --- Google Antigravity ---

fn is_gemini_group(group: &Value) -> bool {
    group["name"]
        .as_str()
        .is_some_and(|name| name.to_ascii_lowercase().contains("gemini"))
}

/// The answer to `agy usage --json`, or `None` when it could not be read.
pub fn of_google(answer: Option<&Value>) -> Value {
    let Some(groups) = answer.and_then(|value| value["command"]["data"]["groups"].as_array())
    else {
        return unavailable("probeFailed", None);
    };
    let ordered = groups
        .iter()
        .filter(|group| is_gemini_group(group))
        .chain(groups.iter().filter(|group| !is_gemini_group(group)));
    let mut windows = Vec::new();
    let mut saw_buckets = false;
    for (group_index, group) in ordered.enumerate() {
        let Some(buckets) = group["buckets"].as_array() else {
            continue;
        };
        saw_buckets = true;
        let group_name = group["name"]
            .as_str()
            .map(str::trim)
            .filter(|name| !name.is_empty());
        let mut group_windows = Vec::new();
        for (index, bucket) in buckets.iter().enumerate() {
            let Some(remaining) = bucket["remaining_fraction"].as_f64() else {
                continue;
            };
            let used = ((1.0 - remaining) * 100.0).clamp(0.0, 100.0);
            let id = bucket["id"]
                .as_str()
                .filter(|id| !id.is_empty())
                .map_or_else(|| format!("google-{group_index}-{index}"), str::to_owned);
            let name = bucket["name"].as_str().unwrap_or("Limit");
            let (kind, label, minutes) = match bucket["window"].as_str() {
                Some("5h") => ("session", "Session", Some(SESSION)),
                Some("weekly") => ("weekly", "Weekly", Some(WEEK)),
                Some("monthly") => ("monthly", "Monthly", Some(MONTH)),
                _ => ("other", name, None),
            };
            let mut one = window(&id, kind, label, minutes, used);
            if let Some(group_name) = group_name {
                one["group"] = json!(group_name);
            }
            group_windows.push(resets(one, from_text(&bucket["reset_time"])));
        }
        windows.extend(in_order(group_windows));
    }
    if !saw_buckets {
        return unavailable("probeFailed", None);
    }
    json!({ "checkedAt": time::now(), "windows": windows })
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

    /// When all limits that are used up now are over. `None` also when one of them does not say it.
    pub fn reset(&self, now: i64) -> Option<String> {
        let mut windows = codex_windows(&self.0);
        if windows.iter().any(|window| window["id"] != "individual") {
            windows.retain(|window| window["id"] != "individual");
        }
        windows.retain(|window| window["usedPercent"].as_f64() >= Some(100.0));
        let mut last = None;
        for window in windows {
            let at = time::millis(window["resetsAt"].as_str()?)?;
            if at > now {
                last = last.max(Some(at));
            }
        }
        last.map(time::iso)
    }
}

/// The zone in which Codex writes times: its own `TZ`, else the one of this computer.
pub fn zone(name: Option<&str>) -> TimeZone {
    let name = name.map(|name| name.strip_prefix(':').unwrap_or(name));
    name.filter(|name| !name.is_empty())
        .and_then(|name| TimeZone::get(name).ok())
        .unwrap_or_else(TimeZone::system)
}

/// The time that Codex writes into its message: "try again at 3:37 PM." for today, else "try again at
/// Nov 11th, 2026 3:37 PM.". As `codexMessageResetAt`.
pub fn reset_in_words(message: &str, now: i64, zone: &TimeZone) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    static FORM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[Tt]ry again at (?:([A-Z][a-z]{2}) ([0-9]{1,2})(?:st|nd|rd|th), ([0-9]{4}) )?([0-9]{1,2}):([0-9]{2}) ([AP]M)\.")
            .expect("the expression is valid")
    });
    let found = FORM.captures(message)?;
    let number = |place: usize| found.get(place)?.as_str().parse::<i8>().ok();
    let today = jiff::Timestamp::from_millisecond(now).ok()?;
    let today = zone.to_datetime(today).date();
    let day = match found.get(1) {
        Some(name) => {
            let month = MONTHS.iter().position(|month| *month == name.as_str())?;
            let year = found[3].parse().ok()?;
            jiff::civil::Date::new(year, month as i8 + 1, number(2)?).ok()?
        }
        None => today,
    };
    let hour = number(4)? % 12 + if &found[6] == "PM" { 12 } else { 0 };
    let time = jiff::civil::Time::new(hour, number(5)?, 0, 0).ok()?;
    // An hour that comes twice counts as the later one, so that nothing goes on too early.
    let reset = zone.to_ambiguous_timestamp(day.to_datetime(time));
    // Codex leaves out the seconds, so only the next minute is surely after the reset.
    let at = reset.later().ok()?.as_millisecond() + 60_000;
    (at > now).then(|| time::iso(at))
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

/// How long after a known `resetsAt` to wait before polling so the provider has rolled over.
const RESET_GRACE_MS: i64 = 3_000;

/// Minimum used percent for a window to count as having been used before a reset.
const USED_MIN: f64 = 0.5;

/// Reset times (ms) of used 5-hour or weekly windows for an enabled provider.
fn reset_windows(provider: &Value) -> impl Iterator<Item = i64> + '_ {
    let enabled = provider["enabled"] == true;
    provider["usageLimits"]["windows"]
        .as_array()
        .filter(|_| enabled)
        .into_iter()
        .flatten()
        .filter(|window| {
            matches!(window["kind"].as_str(), Some("session" | "weekly"))
                && window["usedPercent"].as_f64().unwrap_or(0.0) >= USED_MIN
        })
        .filter_map(|window| window["resetsAt"].as_str().and_then(time::millis))
}

/// The latest 5-hour or weekly reset timestamp that has already passed for this account.
pub fn due_reset_at(provider: &Value, now: i64) -> Option<i64> {
    reset_windows(provider).filter(|at| *at <= now).max()
}

/// How long to wait before the next periodic look, waking early right after a 5-hour or weekly reset.
pub fn next_wait(providers: &[Value], now: i64, limit: Duration) -> Duration {
    let earliest = providers
        .iter()
        .flat_map(reset_windows)
        .filter(|at| *at > now)
        .min();
    match earliest {
        Some(at) => {
            let ms = (at - now).saturating_add(RESET_GRACE_MS).max(1) as u64;
            Duration::from_millis(ms).min(limit)
        }
        None => limit,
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
    fn claude_tells_all_limits_after_an_answer() {
        let info = json!({ "status": "allowed", "resetsAt": 1_798_240_800, "rateLimitType": "five_hour",
            "unifiedWindows": {
                "five_hour": { "utilization": 0.08, "resetsAt": 1_798_240_800, "status": "allowed" },
                "seven_day": { "utilization": 0.66, "resetsAt": 1_798_700_400, "status": "allowed" } } });
        let told = claude_event(&info, None);
        assert_eq!((told.len(), &told[0]["usedPercent"]), (2, &json!(8.0)));
        assert_eq!(
            (&told[1]["id"], &told[1]["usedPercent"]),
            (&json!("seven_day"), &json!(66.0))
        );
        // An older one names one limit, and says how much is used only when that is a lot.
        let old =
            json!({ "rateLimitType": "seven_day", "utilization": 0.5, "resetsAt": 1_798_700_400 });
        assert_eq!(claude_event(&old, None)[0]["usedPercent"], 50.0);
        assert!(claude_event(&json!({ "rateLimitType": "five_hour" }), None).is_empty());
        // What Claude answers when it is asked is the same number.
        let asked = json!({ "rate_limits_available": true, "rate_limits": {
            "five_hour": { "utilization": 9, "utilization_precise": 8.4 } } });
        assert_eq!(of_claude(Some(&asked))["windows"][0]["usedPercent"], 8.4);
        let reset = |at: &str| from_text(&json!(at));
        assert_eq!(
            reset("2026-12-26T08:59:59.912Z"),
            reset("2026-12-26T09:00:00.204Z")
        );
    }

    #[test]
    fn a_claude_that_does_not_answer_is_asked_less_often() {
        assert_eq!((wait(0, false), wait(0, true)), (BREATH, Duration::ZERO));
        assert_eq!((wait(1, true), wait(1, false)), (BREATH * 2, BREATH * 2));
        assert_eq!(wait(100, true), PAUSE);
    }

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
    fn codex_writes_its_reset_into_the_message() {
        let zone = |name| zone(Some(name));
        let said = |time: &str| {
            format!("You\u{2019}ve hit your usage limit. Upgrade to Pro or try again at {time}.")
        };
        let at = |time: &str, now: &str, name| {
            reset_in_words(&said(time), time::millis(now).unwrap(), &zone(name))
        };
        let seen = "2026-12-25T09:41:12.000Z";
        let bangkok = "Asia/Bangkok";
        assert_eq!(
            at("7:07 PM", seen, bangkok).as_deref(),
            Some("2026-12-25T12:08:00.000Z")
        );
        // It is the 26th there already.
        assert_eq!(
            at("1:00 AM", "2026-12-25T17:30:00.000Z", bangkok).as_deref(),
            Some("2026-12-25T18:01:00.000Z")
        );
        assert_eq!(
            at("Jan 2nd, 2027 12:59 AM", seen, bangkok).as_deref(),
            Some("2027-01-01T18:00:00.000Z")
        );
        // 1:30 comes twice on this day, first at 5:30 UTC and then at 6:30.
        assert_eq!(
            at("1:30 AM", "2026-11-01T04:30:00.000Z", ":America/New_York").as_deref(),
            Some("2026-11-01T06:31:00.000Z")
        );
        assert_eq!(at("4:00 PM", seen, bangkok), None, "it is over");
        assert_eq!(at("Jan 32nd, 2027 1:00 AM", seen, bangkok), None);
        assert_eq!(at("later", seen, bangkok), None);
    }

    #[test]
    fn the_last_limit_that_is_used_up_counts() {
        let second = |used: u32, at: Value| json!({ "usedPercent": used, "resetsAt": at });
        let reset = |first: Value, next: Value| {
            let mut heard = Heard::default();
            heard.take(&json!({ "primary": first, "secondary": next,
                "individualLimit": { "remainingPercent": 0, "resetsAt": 9000 } }));
            heard.reset(1_000_000)
        };
        let at = |seconds: i64| Some(time::iso(seconds * 1000));
        assert_eq!(
            reset(second(100, json!(2000)), second(40, json!(3000))),
            at(2000)
        );
        assert_eq!(
            reset(second(100, json!(2000)), second(100, json!(3000))),
            at(3000)
        );
        assert_eq!(
            reset(second(100, json!(2000)), second(100, Value::Null)),
            None
        );
        assert_eq!(
            reset(second(100, json!(900)), second(40, json!(3000))),
            None
        );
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

    #[test]
    fn google_usage_limits_read_remaining_fraction_and_reset_time() {
        let answer = json!({
            "command": {
                "name": "usage",
                "data": {
                    "groups": [
                        {
                            "name": "Gemini Models",
                            "buckets": [
                                {
                                    "id": "gemini-weekly",
                                    "name": "Weekly Limit Remaining",
                                    "window": "weekly",
                                    "remaining_fraction": 0.96,
                                    "reset_time": "2027-01-04T09:57:16Z"
                                },
                                {
                                    "id": "gemini-5h",
                                    "name": "Five Hour Limit Remaining",
                                    "window": "5h",
                                    "remaining_fraction": 0.85,
                                    "reset_time": "2026-12-28T14:57:16Z"
                                }
                            ]
                        },
                        {
                            "name": "Claude and GPT models",
                            "buckets": [
                                {
                                    "id": "3p-weekly",
                                    "name": "Weekly Limit Remaining",
                                    "window": "weekly",
                                    "remaining_fraction": 0.25,
                                    "reset_time": "2027-01-04T15:01:47Z"
                                },
                                {
                                    "id": "3p-5h",
                                    "name": "Five Hour Limit Remaining",
                                    "window": "5h",
                                    "remaining_fraction": 0.45,
                                    "reset_time": "2026-12-29T12:47:57Z"
                                }
                            ]
                        }
                    ]
                }
            }
        });
        let read = of_google(Some(&answer));
        let windows = read["windows"].as_array().unwrap();
        assert_eq!(windows.len(), 4);
        assert_eq!(windows[0]["id"], "gemini-5h");
        assert_eq!(windows[0]["kind"], "session");
        assert_eq!(windows[0]["group"], "Gemini Models");
        assert!((windows[0]["usedPercent"].as_f64().unwrap() - 15.0).abs() < 1e-6);
        assert_eq!(windows[0]["resetsAt"], "2026-12-28T14:57:16.000Z");
        assert_eq!(windows[1]["id"], "gemini-weekly");
        assert_eq!(windows[1]["kind"], "weekly");
        assert_eq!(windows[1]["group"], "Gemini Models");
        assert!((windows[1]["usedPercent"].as_f64().unwrap() - 4.0).abs() < 1e-6);
        assert_eq!(windows[2]["id"], "3p-5h");
        assert_eq!(windows[2]["kind"], "session");
        assert_eq!(windows[2]["group"], "Claude and GPT models");
        assert!((windows[2]["usedPercent"].as_f64().unwrap() - 55.0).abs() < 1e-6);
        assert_eq!(windows[2]["resetsAt"], "2026-12-29T12:47:57.000Z");
        assert_eq!(windows[3]["id"], "3p-weekly");
        assert_eq!(windows[3]["kind"], "weekly");
        assert_eq!(windows[3]["group"], "Claude and GPT models");
        assert!((windows[3]["usedPercent"].as_f64().unwrap() - 75.0).abs() < 1e-6);
        assert_eq!(of_google(None)["unavailable"]["reason"], "probeFailed");
    }

    #[test]
    fn wakes_early_for_upcoming_five_hour_and_weekly_resets() {
        let now = time::millis("2027-01-01T12:00:00.000Z").unwrap();
        let codex = json!({
            "enabled": true,
            "driver": "codex",
            "usageLimits": { "windows": [
                { "id": "primary", "kind": "session", "usedPercent": 40.0, "resetsAt": "2027-01-01T12:01:00.000Z" },
                { "id": "secondary", "kind": "weekly", "usedPercent": 10.0, "resetsAt": "2027-01-03T12:00:00.000Z" }
            ]}
        });
        let unused = json!({
            "enabled": true,
            "driver": "claudeAgent",
            "usageLimits": { "windows": [
                { "id": "five_hour", "kind": "session", "usedPercent": 0.0, "resetsAt": "2027-01-01T12:00:10.000Z" }
            ]}
        });
        assert_eq!(
            next_wait(&[codex.clone(), unused], now, PAUSE),
            Duration::from_secs(63)
        );
        assert_eq!(due_reset_at(&codex, now), None);
        let after = time::millis("2027-01-01T12:01:00.000Z").unwrap();
        assert_eq!(due_reset_at(&codex, after), Some(after));
        // Once passed, next_wait falls back to PAUSE instead of tight-looping.
        assert_eq!(next_wait(&[codex], after, PAUSE), PAUSE);
    }
}
