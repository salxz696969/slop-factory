use super::accounts::{self, Account, GOOGLE};
use super::events::Event;
use super::ids;
use super::limits;
use super::program::{self, Output, Program};
use super::runs::{self, End, Plan, text};
use super::streaming::{self, Mode, Writing};
use super::turn::{Asked, Item, Turn, failure};
use super::{prompt, store};
use crate::App;
use crate::db::Failure;
use crate::time;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::time::timeout;

/// Standard Gemini context window in tokens.
const GEMINI_WINDOW: i64 = 1_000_000;
const LEAST_WINDOW: i64 = 100_000;
const MAX_TOOL_OUTPUT: usize = 16_000;
/// `agy acp` 1.5.0+ treats an overlapping `session/prompt` as a mid-turn steer.
const PROMPT_STEERING_VERSION: (u64, u64, u64) = (1, 5, 0);
/// Maximum time to keep listening after a prompt settles while a non-daemon background tool runs.
const POST_SETTLE_HOLD: Duration = Duration::from_secs(30 * 60);
/// Grace period after the last outliving tool finishes to let `agy` start a follow-up reply.
const POST_SETTLE_GRACE: Duration = Duration::from_secs(5);

fn parse_acp_version(raw: &str) -> Option<(u64, u64, u64)> {
    for (idx, ch) in raw.char_indices() {
        if !ch.is_ascii_digit() {
            continue;
        }
        let rest = &raw[idx..];
        let mut parts = rest.split('.');
        let (Some(a), Some(b), Some(c)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let (Ok(major), Ok(minor)) = (a.parse::<u64>(), b.parse::<u64>()) else {
            continue;
        };
        let patch_digits: String = c.chars().take_while(|ch| ch.is_ascii_digit()).collect();
        if let Ok(patch) = patch_digits.parse::<u64>() {
            return Some((major, minor, patch));
        }
    }
    None
}

fn supports_prompt_steering(init: &Value) -> bool {
    let version = text(&init["agentInfo"], "version");
    parse_acp_version(version).is_some_and(|v| v >= PROMPT_STEERING_VERSION)
}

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

fn resolve_model(selection: &Value, discovered: &[Value]) -> Result<String, Failure> {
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
    let mut auth = json!({ "status": "authenticated", "label": "Google" });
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

async fn discover(program: &Path, account: &Account) -> Result<Vec<Value>, Failure> {
    let Some((ok, text)) = run_agy(program, account, &["models"]).await else {
        return Err("Could not run Google Antigravity CLI.".into());
    };
    let found = models(&text);
    if !ok || found.is_empty() {
        return Err(
            "Google returned no Gemini models. Run agy login and refresh providers.".into(),
        );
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
        "setup": { "canAuthenticate": false, "canInstall": false },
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
                        out["auth"] = json!({ "status": "authenticated", "label": "Google" });
                    }
                    out["models"] = json!(found);
                }
                Err(err) => {
                    out["status"] = json!("error");
                    out["message"] = if out["auth"]["status"] == "unauthenticated" {
                        json!(
                            "Sign in to Google Antigravity by running agy login, then refresh providers."
                        )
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

struct PermissionOption {
    id: String,
    kind: String,
    name: String,
}

struct ElicitationChoice {
    const_val: String,
    label: String,
}

struct ElicitationField {
    id: String,
    multi_select: bool,
    has_other: bool,
    choices: Vec<ElicitationChoice>,
}

impl ElicitationField {
    fn resolve_choice(&self, raw: &str) -> Option<String> {
        self.choices
            .iter()
            .find(|c| c.const_val == raw || c.label == raw)
            .map(|c| c.const_val.clone())
    }

    fn apply_answer(&self, answers: &Value, content: &mut serde_json::Map<String, Value>) {
        let Some(raw) = answers.get(&self.id) else {
            return;
        };
        if self.choices.is_empty() {
            if let Some(s) = raw.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                content.insert(self.id.clone(), json!(s));
            }
            return;
        }
        if self.multi_select {
            let items: Vec<&str> = match raw {
                Value::Array(arr) => arr.iter().filter_map(Value::as_str).collect(),
                Value::String(s) => vec![s.as_str()],
                _ => Vec::new(),
            };
            let mut selected = Vec::new();
            let mut custom = Vec::new();
            for item in items {
                let trimmed = item.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Some(val) = self.resolve_choice(trimmed) {
                    if !selected.contains(&val) {
                        selected.push(val);
                    }
                } else if self.has_other {
                    custom.push(trimmed.to_owned());
                }
            }
            if !selected.is_empty() {
                content.insert(self.id.clone(), json!(selected));
            }
            if !custom.is_empty() {
                content.insert(format!("{}_other", self.id), json!(custom.join(", ")));
            }
            return;
        }
        let chosen = raw
            .as_str()
            .or_else(|| {
                raw.as_array()
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
            })
            .map(str::trim)
            .unwrap_or_default();
        if chosen.is_empty() {
            return;
        }
        if let Some(val) = self.resolve_choice(chosen) {
            content.insert(self.id.clone(), json!(val));
        } else if self.has_other {
            content.insert(format!("{}_other", self.id), json!(chosen));
        }
    }
}

enum WaitingKind {
    Permission {
        question_id: Option<String>,
        options: Vec<PermissionOption>,
    },
    Elicitation {
        fields: Vec<ElicitationField>,
    },
}

struct Waiting {
    rpc_id: Value,
    kind: WaitingKind,
}

impl Waiting {
    fn cancel(&self) -> Value {
        match &self.kind {
            WaitingKind::Permission { .. } => json!({
                "jsonrpc": "2.0",
                "id": self.rpc_id,
                "result": { "outcome": { "outcome": "cancelled" } },
            }),
            WaitingKind::Elicitation { .. } => json!({
                "jsonrpc": "2.0",
                "id": self.rpc_id,
                "result": { "action": "cancel" },
            }),
        }
    }

    fn respond(&self, answer: &Value) -> Value {
        match &self.kind {
            WaitingKind::Elicitation { fields } => {
                let mut content = serde_json::Map::new();
                for field in fields {
                    field.apply_answer(&answer["answers"], &mut content);
                }
                if content.is_empty() {
                    return self.cancel();
                }
                json!({
                    "jsonrpc": "2.0",
                    "id": self.rpc_id,
                    "result": { "action": "accept", "content": Value::Object(content) },
                })
            }
            WaitingKind::Permission {
                question_id,
                options,
            } => {
                if let Some(question_id) = question_id {
                    let chosen = answer["answers"][question_id]
                        .as_str()
                        .or_else(|| {
                            answer["answers"][question_id]
                                .as_array()
                                .and_then(|list| list.first())
                                .and_then(Value::as_str)
                        })
                        .unwrap_or_default();
                    let picked = options
                        .iter()
                        .find(|opt| opt.id == chosen || opt.name == chosen);
                    let outcome = match picked {
                        Some(opt) => json!({ "outcome": "selected", "optionId": opt.id }),
                        None => json!({ "outcome": "cancelled" }),
                    };
                    return json!({
                        "jsonrpc": "2.0",
                        "id": self.rpc_id,
                        "result": { "outcome": outcome },
                    });
                }
                let find_kind = |kind: &str| {
                    options
                        .iter()
                        .find(|opt| opt.kind == kind && !opt.id.is_empty())
                        .map(|opt| opt.id.as_str())
                };
                let decision = text(answer, "decision");
                let outcome = match decision {
                    "acceptForSession" | "acceptAlways" => find_kind("allow_always")
                        .or_else(|| find_kind("allow_once"))
                        .map(|id| json!({ "outcome": "selected", "optionId": id }))
                        .unwrap_or_else(|| json!({ "outcome": "cancelled" })),
                    "accept" => find_kind("allow_once")
                        .or_else(|| find_kind("allow_always"))
                        .map(|id| json!({ "outcome": "selected", "optionId": id }))
                        .unwrap_or_else(|| json!({ "outcome": "cancelled" })),
                    "decline" => find_kind("reject_once")
                        .or_else(|| find_kind("reject_always"))
                        .map(|id| json!({ "outcome": "selected", "optionId": id }))
                        .unwrap_or_else(|| json!({ "outcome": "cancelled" })),
                    _ => json!({ "outcome": "cancelled" }),
                };
                json!({
                    "jsonrpc": "2.0",
                    "id": self.rpc_id,
                    "result": { "outcome": outcome },
                })
            }
        }
    }
}

struct PendingSteer {
    prompt_id: u64,
    message_id: String,
    ready: bool,
}

struct PromptOutcome {
    all_done: bool,
    steered: Vec<String>,
}

struct SessionState {
    next_id: u64,
    in_flight: Vec<u64>,
    steers: Vec<PendingSteer>,
    ended: bool,
}

impl SessionState {
    fn new(next_id: u64, prompt_id: u64) -> Self {
        Self {
            next_id,
            in_flight: vec![prompt_id],
            steers: Vec::new(),
            ended: false,
        }
    }

    fn has_pending_steers(&self) -> bool {
        !self.steers.is_empty()
    }

    fn mark_steers_ready(&mut self) {
        for steer in &mut self.steers {
            steer.ready = true;
        }
    }

    fn take_ready_steers(&mut self, idle: bool) -> Vec<String> {
        if self.steers.is_empty() {
            return Vec::new();
        }
        let mut ready = Vec::new();
        let mut remaining = Vec::new();
        for steer in std::mem::take(&mut self.steers) {
            if idle || steer.ready {
                ready.push(steer.message_id);
            } else {
                remaining.push(steer);
            }
        }
        self.steers = remaining;
        ready
    }

    fn finish_prompt(&mut self, resp_id: u64, ok: bool, hold_open: bool) -> Option<PromptOutcome> {
        let pos = self.in_flight.iter().position(|id| *id == resp_id)?;
        self.in_flight.remove(pos);
        let mut steered = Vec::new();
        if let Some(idx) = self.steers.iter().position(|s| s.prompt_id == resp_id) {
            let steer = self.steers.remove(idx);
            if ok {
                steered.push(steer.message_id);
            }
        }
        let all_done = self.in_flight.is_empty();
        if all_done {
            if !hold_open {
                self.ended = true;
            }
            if ok {
                for steer in std::mem::take(&mut self.steers) {
                    steered.push(steer.message_id);
                }
            }
        } else {
            self.mark_steers_ready();
        }
        Some(PromptOutcome { all_done, steered })
    }
}

/// What a live `agy acp` process was started with. Changing any of these needs a fresh process.
#[derive(Clone, PartialEq)]
struct Launch {
    program: PathBuf,
    account: Account,
    cwd: String,
    full_access: bool,
}

/// Live session metadata kept between turns while the `agy acp` process stays warm.
struct Idle {
    next_id: u64,
    model: String,
    mode: String,
}

pub struct Session {
    pub instance: String,
    session_id: String,
    launch: Launch,
    program: Program,
    can_steer: bool,
    gone: AtomicBool,
    stopped: AtomicBool,
    waiting: Mutex<HashMap<String, Waiting>>,
    state: Mutex<SessionState>,
    /// Receives parsed JSON-RPC messages from the background stdout reader during an active turn.
    sink: Mutex<Option<mpsc::UnboundedSender<Value>>>,
    /// Present only while the session is idle between turns and ready to be reused.
    idle: tokio::sync::Mutex<Option<Idle>>,
    /// Counts finished turns so `stop` can wait for the active turn to settle.
    ends: watch::Sender<u64>,
}

impl Session {
    /// Sends a follow-up `session/prompt` on the live `agy acp` session while a turn is running.
    pub async fn steer(&self, app: &App, message: &Value) -> Result<bool, Failure> {
        if !self.can_steer
            || self.stopped.load(Ordering::Acquire)
            || self.gone.load(Ordering::Acquire)
        {
            return Ok(false);
        }
        let read = prompt::read(&app.identity.data_dir, message);
        let body = read.text.clone();
        let blocks = read.for_acp(body).await;
        let mut state = self.state.lock().unwrap_or_else(|held| held.into_inner());
        if state.ended || self.stopped.load(Ordering::Acquire) || self.gone.load(Ordering::Acquire)
        {
            return Ok(false);
        }
        let prompt_id = state.next_id;
        state.next_id += 1;
        let sent = self.program.send(&json!({
            "jsonrpc": "2.0",
            "id": prompt_id,
            "method": "session/prompt",
            "params": {
                "sessionId": self.session_id,
                "prompt": blocks,
            },
        }));
        if !sent {
            return Ok(false);
        }
        state.in_flight.push(prompt_id);
        state.steers.push(PendingSteer {
            prompt_id,
            message_id: text(message, "id").to_owned(),
            ready: false,
        });
        Ok(true)
    }

    pub fn answer(&self, request: &str, answer: &Value) -> bool {
        let waiting = self
            .waiting
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .remove(request);
        let Some(waiting) = waiting else {
            return false;
        };
        self.program.send(&waiting.respond(answer))
    }

    fn cancel_waiting(&self) {
        let drained: Vec<Waiting> = {
            let mut waiting = self.waiting.lock().unwrap_or_else(|held| held.into_inner());
            waiting.drain().map(|(_, item)| item).collect()
        };
        for item in drained {
            let _ = self.program.send(&item.cancel());
        }
    }

    pub async fn stop(&self) -> bool {
        self.stopped.store(true, Ordering::Release);
        self.gone.store(true, Ordering::Release);
        self.cancel_waiting();
        let mut ends = self.ends.subscribe();
        let before = *ends.borrow_and_update();
        let active = !self
            .state
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .ended;
        if active
            && self.program.send(&json!({
                "jsonrpc": "2.0",
                "method": "session/cancel",
                "params": { "sessionId": self.session_id },
            }))
        {
            let _ = timeout(
                Duration::from_secs(3),
                ends.wait_for(|count| *count > before),
            )
            .await;
        }
        self.sink
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .take();
        self.idle.lock().await.take();
        self.program.kill().await;
        true
    }

    /// Closes an idle or retired `agy acp` process immediately.
    pub async fn close(&self) {
        self.gone.store(true, Ordering::Release);
        self.cancel_waiting();
        self.sink
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .take();
        self.idle.lock().await.take();
        self.program.kill().await;
    }
}

fn non_empty_error(program: &Program, fallback: &str) -> String {
    let complaint = program.complaint();
    let last = complaint
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty());
    match last {
        Some(detail) => format!("{fallback}: {detail}"),
        None => fallback.to_owned(),
    }
}

fn rpc_error_message(error: &Value) -> String {
    let message = text(error, "message");
    let detail = error["data"]
        .as_str()
        .or_else(|| error["data"]["details"].as_str())
        .unwrap_or_default()
        .trim();
    match (message.is_empty(), detail.is_empty()) {
        (false, false) if !message.contains(detail) => format!("{message}: {detail}"),
        (false, _) => message.to_owned(),
        (true, false) => detail.to_owned(),
        (true, true) => "Google could not complete the request.".to_owned(),
    }
}

async fn next_event(output: &mut Output) -> Result<Option<Value>, Failure> {
    loop {
        let Some(line) = output.next_line().await? else {
            return Ok(None);
        };
        // Skip any non-JSON startup or launcher noise on stdout.
        if let Ok(value) = serde_json::from_str::<Value>(&line) {
            return Ok(Some(value));
        }
    }
}

async fn rpc_call(
    program: &Program,
    output: &mut Output,
    next_id: &mut u64,
    method: &str,
    params: Value,
    wait: Duration,
) -> Result<Value, Failure> {
    let id = *next_id;
    *next_id += 1;
    if !program.send(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method,
        "params": params,
    })) {
        return Err(non_empty_error(program, "Google closed before answering").into());
    }
    let received = timeout(wait, async {
        loop {
            let Some(value) = next_event(output).await? else {
                return Err(Failure::from(non_empty_error(
                    program,
                    "Google closed before answering. Check agy login",
                )));
            };
            if value["method"].is_string() {
                if !value["id"].is_null() {
                    let _ = program.send(&json!({
                        "jsonrpc": "2.0",
                        "id": value["id"],
                        "error": { "code": -32601, "message": "Method not supported during setup" },
                    }));
                }
                continue;
            }
            if value["id"].as_u64() == Some(id) {
                if !value["error"].is_null() {
                    return Err(rpc_error_message(&value["error"]).into());
                }
                return Ok(value["result"].clone());
            }
        }
    })
    .await;
    match received {
        Ok(result) => result,
        Err(_) => Err(format!("Google timed out during {method}.").into()),
    }
}

fn mode_of(plan: &Plan) -> Result<(&'static str, &'static str), Failure> {
    match (
        text(&plan.thread, "interactionMode"),
        text(&plan.thread, "runtimeMode"),
    ) {
        ("plan", _) => Ok(("plan", "plan")),
        ("default", "auto") => Ok(("auto", "auto")),
        ("default", "auto-accept-edits") => Ok(("default", "auto-accept-edits")),
        ("default", "full-access") => Ok(("default", "full-access")),
        ("default", "approval-required") => Ok(("default", "approval-required")),
        _ => Err(super::UNKNOWN_MODE.into()),
    }
}

fn build_command(
    program_path: &Path,
    account: &Account,
    cwd: &str,
    full_access: bool,
) -> tokio::process::Command {
    let mut command = program::command(program_path);
    account.prepare(&mut command);
    command.current_dir(cwd).arg("acp");
    if full_access {
        command.arg("--dangerously-skip-permissions");
    }
    command
}

struct Started {
    program: Program,
    output: Output,
    next_id: u64,
    session_id: String,
    resumed: bool,
    can_steer: bool,
}

async fn start_acp(
    program_path: &Path,
    account: &Account,
    plan: &mut Plan,
    model: &str,
    mode: &str,
    full_access: bool,
    resume: Option<&str>,
) -> Result<Started, Failure> {
    let command = build_command(program_path, account, &plan.turn.cwd, full_access);
    let (program, mut output) = Program::start(command)?;
    let mut next_id = 1u64;
    let setup = async {
        let init = rpc_call(
            &program,
            &mut output,
            &mut next_id,
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": { "readTextFile": false, "writeTextFile": false },
                    "terminal": false,
                },
                "clientInfo": {
                    "name": "slop-factory",
                    "title": "Slop Factory",
                    "version": env!("CARGO_PKG_VERSION"),
                },
            }),
            Duration::from_secs(45),
        )
        .await?;
        let can_steer = supports_prompt_steering(&init);
        if let Some(methods) = init["authMethods"].as_array()
            && !methods.is_empty()
        {
            let method_id = methods
                .iter()
                .filter_map(|m| m["id"].as_str())
                .find(|id| *id == "oauth-personal")
                .or_else(|| methods.first().and_then(|m| m["id"].as_str()))
                .unwrap_or("oauth-personal");
            rpc_call(
                &program,
                &mut output,
                &mut next_id,
                "authenticate",
                json!({ "methodId": method_id }),
                Duration::from_secs(30),
            )
            .await?;
        }
        let (session_id, resumed) = if let Some(native) = resume {
            match rpc_call(
                &program,
                &mut output,
                &mut next_id,
                "session/resume",
                json!({
                    "sessionId": native,
                    "cwd": plan.turn.cwd,
                    "mcpServers": [],
                }),
                Duration::from_secs(30),
            )
            .await
            {
                Ok(res) => {
                    let id = res["sessionId"]
                        .as_str()
                        .filter(|id| !id.is_empty())
                        .unwrap_or(native)
                        .to_owned();
                    (id, true)
                }
                Err(_) => {
                    // Saved conversation is gone or unusable; start fresh and hand off prior history.
                    plan.lost = true;
                    plan.provider_thread["nativeThreadRef"] = Value::Null;
                    let created = rpc_call(
                        &program,
                        &mut output,
                        &mut next_id,
                        "session/new",
                        json!({
                            "cwd": plan.turn.cwd,
                            "mcpServers": [],
                        }),
                        Duration::from_secs(30),
                    )
                    .await?;
                    let id = created["sessionId"]
                        .as_str()
                        .filter(|id| !id.is_empty())
                        .ok_or("Google did not return a session ID.")?
                        .to_owned();
                    (id, false)
                }
            }
        } else {
            let created = rpc_call(
                &program,
                &mut output,
                &mut next_id,
                "session/new",
                json!({
                    "cwd": plan.turn.cwd,
                    "mcpServers": [],
                }),
                Duration::from_secs(30),
            )
            .await?;
            let id = created["sessionId"]
                .as_str()
                .filter(|id| !id.is_empty())
                .ok_or("Google did not return a session ID.")?
                .to_owned();
            (id, false)
        };
        rpc_call(
            &program,
            &mut output,
            &mut next_id,
            "session/set_model",
            json!({
                "sessionId": session_id,
                "modelId": model,
            }),
            Duration::from_secs(20),
        )
        .await?;
        if mode != "default" {
            let set = rpc_call(
                &program,
                &mut output,
                &mut next_id,
                "session/set_mode",
                json!({
                    "sessionId": session_id,
                    "modeId": mode,
                }),
                Duration::from_secs(20),
            )
            .await;
            // Sessions without native Auto reject `auto`; stay in `default` and handle approvals.
            if mode != "auto" {
                set?;
            }
        }
        Ok::<_, Failure>((session_id, resumed, can_steer))
    }
    .await;
    match setup {
        Ok((session_id, resumed, can_steer)) => Ok(Started {
            program,
            output,
            next_id,
            session_id,
            resumed,
            can_steer,
        }),
        Err(error) => {
            program.kill().await;
            Err(error)
        }
    }
}

async fn rpc_call_rx(
    program: &Program,
    rx: &mut mpsc::UnboundedReceiver<Value>,
    next_id: &mut u64,
    method: &str,
    params: Value,
    wait: Duration,
) -> Result<Value, Failure> {
    let id = *next_id;
    *next_id += 1;
    if !program.send(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method,
        "params": params,
    })) {
        return Err(non_empty_error(program, "Google closed before answering").into());
    }
    let received = timeout(wait, async {
        loop {
            let Some(value) = rx.recv().await else {
                return Err(Failure::from(non_empty_error(
                    program,
                    "Google closed before answering. Check agy login",
                )));
            };
            if value["method"].is_string() {
                if !value["id"].is_null() {
                    let _ = program.send(&json!({
                        "jsonrpc": "2.0",
                        "id": value["id"],
                        "error": { "code": -32601, "message": "Method not supported during setup" },
                    }));
                }
                continue;
            }
            if value["id"].as_u64() == Some(id) {
                if !value["error"].is_null() {
                    return Err(rpc_error_message(&value["error"]).into());
                }
                return Ok(value["result"].clone());
            }
        }
    })
    .await;
    match received {
        Ok(result) => result,
        Err(_) => Err(format!("Google timed out during {method}.").into()),
    }
}

fn spawn_reader(session: Arc<Session>, mut output: Output) {
    tokio::spawn(async move {
        while let Ok(Some(value)) = next_event(&mut output).await {
            let mut rejected = None;
            {
                let mut sink = session.sink.lock().unwrap_or_else(|held| held.into_inner());
                match sink.as_ref() {
                    Some(tx) => {
                        if let Err(err) = tx.send(value) {
                            *sink = None;
                            rejected = Some(err.0);
                        }
                    }
                    None => rejected = Some(value),
                }
            }
            if let Some(value) = rejected
                && value["method"].is_string()
                && !value["id"].is_null()
            {
                let _ = session.program.send(&json!({
                    "jsonrpc": "2.0",
                    "id": value["id"],
                    "error": { "code": -32601, "message": "Session is idle" },
                }));
            }
        }
        session.gone.store(true, Ordering::Release);
        session
            .sink
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .take();
    });
}

fn spawn_turn(
    session: Arc<Session>,
    app: App,
    turn: Turn,
    model: String,
    mode: String,
    runtime_mode: &'static str,
    mut rx: mpsc::UnboundedReceiver<Value>,
) {
    tokio::spawn(async move {
        let mut tracker = Active::new(turn.clone(), Mode::of(&app), model.clone());
        let result = listen(&app, &session, &mut tracker, &mut rx, runtime_mode).await;
        session
            .sink
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .take();
        let next_id = {
            let mut state = session
                .state
                .lock()
                .unwrap_or_else(|held| held.into_inner());
            state.ended = true;
            state.next_id
        };
        let (status, problem) = if session.stopped.load(Ordering::Acquire) {
            ("interrupted", None)
        } else if let Err(error) = &result {
            let text = error.to_string();
            let detail = if text.is_empty() {
                non_empty_error(&session.program, "Google could not complete the turn")
            } else {
                text
            };
            ("failed", Some(classify_error(&detail)))
        } else if let Some(limit) = quota_notice(&tracker.said, time::now_ms()) {
            // Antigravity ends a turn at its quota as if it were done, with a warning as its reply.
            ("failed", Some(limit))
        } else {
            ("completed", None)
        };
        let reusable = matches!(result, Ok(true))
            && status == "completed"
            && !session.stopped.load(Ordering::Acquire)
            && !session.gone.load(Ordering::Acquire);
        if reusable {
            *session.idle.lock().await = Some(Idle {
                next_id,
                model,
                mode,
            });
        } else {
            session.gone.store(true, Ordering::Release);
            session.cancel_waiting();
            session.program.kill().await;
        }
        session.ends.send_modify(|count| *count += 1);
        let (events, turn_fields, conversation) = tracker.finish(status);
        let end = End {
            status,
            failure: problem,
            turn: turn_fields,
            conversation,
        };
        if runs::finish(&app, &turn, end, events).await.is_err() {
            eprintln!("Could not store the end of a Google turn");
        }
        let refresh_app = app.clone();
        let instance_id = turn.instance.clone();
        tokio::spawn(async move {
            super::providers::look_at_instance_limits(&refresh_app, &instance_id).await;
        });
    });
}

async fn try_reuse(
    session: &Arc<Session>,
    app: &App,
    plan: &Plan,
    model: &str,
    mode: &str,
    runtime_mode: &'static str,
) -> Result<bool, Failure> {
    let Some(mut idle) = session.idle.lock().await.take() else {
        return Ok(false);
    };
    let (tx, mut rx) = mpsc::unbounded_channel();
    {
        let mut sink = session.sink.lock().unwrap_or_else(|held| held.into_inner());
        *sink = Some(tx);
    }
    let configured = async {
        if idle.model != model {
            rpc_call_rx(
                &session.program,
                &mut rx,
                &mut idle.next_id,
                "session/set_model",
                json!({
                    "sessionId": session.session_id,
                    "modelId": model,
                }),
                Duration::from_secs(20),
            )
            .await?;
        }
        if idle.mode != mode {
            let set = rpc_call_rx(
                &session.program,
                &mut rx,
                &mut idle.next_id,
                "session/set_mode",
                json!({
                    "sessionId": session.session_id,
                    "modeId": mode,
                }),
                Duration::from_secs(20),
            )
            .await;
            if mode != "auto" {
                set?;
            }
        }
        Ok::<_, Failure>(())
    }
    .await;
    if configured.is_err() || session.gone.load(Ordering::Acquire) {
        session
            .sink
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .take();
        return Ok(false);
    }
    let prompt_blocks = match prepare(app, plan, &session.session_id, true, false).await {
        Ok(blocks) => blocks,
        Err(error) => {
            session.close().await;
            return Err(error);
        }
    };
    let prompt_id = idle.next_id;
    session.stopped.store(false, Ordering::Release);
    {
        let mut state = session
            .state
            .lock()
            .unwrap_or_else(|held| held.into_inner());
        *state = SessionState::new(prompt_id + 1, prompt_id);
    }
    let sent = session.program.send(&json!({
        "jsonrpc": "2.0",
        "id": prompt_id,
        "method": "session/prompt",
        "params": {
            "sessionId": session.session_id,
            "prompt": prompt_blocks,
        },
    }));
    if !sent {
        session.close().await;
        return Err("Google closed before receiving the prompt.".into());
    }
    spawn_turn(
        session.clone(),
        app.clone(),
        plan.turn.clone(),
        model.to_owned(),
        mode.to_owned(),
        runtime_mode,
        rx,
    );
    Ok(true)
}

/// Starts a turn, reusing the live `agy acp` process when it fits.
pub async fn begin(
    app: &App,
    plan: &Plan,
    known: Option<Arc<Session>>,
) -> Result<Arc<Session>, Failure> {
    let account = accounts::find(app, &plan.turn.instance).ok_or(accounts::GONE)?;
    let program_path = account.program()?;
    if !text(&plan.run["modelSelection"], "model").starts_with("gemini-") {
        return Err("Choose a Gemini model for Google.".into());
    }
    let mut discovered: Vec<Value> = app
        .shared::<super::Core>()
        .providers
        .all()
        .into_iter()
        .find(|one| one["instanceId"] == account.id)
        .and_then(|one| one["models"].as_array().cloned())
        .unwrap_or_default();
    if discovered.is_empty() {
        discovered = discover(&program_path, &account).await.unwrap_or_default();
    }
    let model = resolve_model(&plan.run["modelSelection"], &discovered)?;
    let (mode, runtime_mode) = mode_of(plan)?;
    let full_access = runtime_mode == "full-access";
    let launch = Launch {
        program: program_path.clone(),
        account: account.clone(),
        cwd: plan.turn.cwd.clone(),
        full_access,
    };
    let mut plan = plan.clone();
    plan.without_copy();
    if let Some(known) = known {
        let fits = known.launch == launch
            && plan.native_thread() == Some(known.session_id.as_str())
            && !known.gone.load(Ordering::Acquire);
        if fits && try_reuse(&known, app, &plan, &model, mode, runtime_mode).await? {
            return Ok(known);
        }
        known.close().await;
    }
    let resume = plan.native_thread().map(str::to_owned);
    let started = start_acp(
        &program_path,
        &account,
        &mut plan,
        &model,
        mode,
        full_access,
        resume.as_deref(),
    )
    .await?;
    let prompt_blocks = match prepare(app, &plan, &started.session_id, started.resumed, true).await
    {
        Ok(blocks) => blocks,
        Err(error) => {
            started.program.kill().await;
            return Err(error);
        }
    };
    let prompt_id = started.next_id;
    let (tx, rx) = mpsc::unbounded_channel();
    let session = Arc::new(Session {
        instance: account.id,
        session_id: started.session_id,
        launch,
        program: started.program,
        can_steer: started.can_steer,
        gone: AtomicBool::new(false),
        stopped: AtomicBool::new(false),
        waiting: Mutex::new(HashMap::new()),
        state: Mutex::new(SessionState::new(prompt_id + 1, prompt_id)),
        sink: Mutex::new(Some(tx)),
        idle: tokio::sync::Mutex::new(None),
        ends: watch::Sender::new(0),
    });
    spawn_reader(session.clone(), started.output);
    let sent = session.program.send(&json!({
        "jsonrpc": "2.0",
        "id": prompt_id,
        "method": "session/prompt",
        "params": {
            "sessionId": session.session_id,
            "prompt": prompt_blocks,
        },
    }));
    if !sent {
        session.close().await;
        return Err("Google closed before receiving the prompt.".into());
    }
    spawn_turn(
        session.clone(),
        app.clone(),
        plan.turn.clone(),
        model,
        mode.to_owned(),
        runtime_mode,
        rx,
    );
    Ok(session)
}

async fn prepare(
    app: &App,
    plan: &Plan,
    native: &str,
    resumed: bool,
    attach_session: bool,
) -> Result<Value, Failure> {
    let (whole, id, scratch) = (
        plan.clone(),
        native.to_owned(),
        app.identity.scratch.to_string(),
    );
    let (before, computer) = app
        .db
        .read(move |tx| {
            let computer = prompt::whole_computer(
                tx,
                &scratch,
                text(&whole.thread, "projectId"),
                &whole.turn.cwd,
            )?;
            Ok((prompt::earlier(tx, &whole, &id)?, computer))
        })
        .await?;
    let message = prompt::read(&app.identity.data_dir, &plan.message);
    let body = before.note + &before.earlier.before(&message.text);
    let turn = &plan.turn;
    let now = time::now();
    let session = attach_session.then(|| {
        json!({
            "id": turn.session,
            "driver": GOOGLE,
            "providerInstanceId": turn.instance,
            "status": "ready",
            "cwd": turn.cwd,
            "model": plan.run["modelSelection"]["model"],
            "lastError": null,
            "capabilities": super::providers::capabilities(GOOGLE),
            "startupPhase": if resumed { "resume" } else { "launch" },
            "createdAt": now,
            "updatedAt": now,
        })
    });
    let mut events = runs::running(plan, native, session, &json!({}));
    events.push(turn.record(&json!({})));
    events.extend(before.earlier.delivered(native, "inline", &turn.run_meta()));
    runs::store_running(app, plan, native, events).await?;
    let full_text = if resumed {
        body
    } else {
        let about = prompt::about_this_app("Google Antigravity");
        format!("{about}\n{computer}\n{body}")
    };
    Ok(message.for_acp(full_text).await)
}

struct ToolState {
    name: String,
    kind_hint: String,
    title_hint: String,
    started: String,
    params: Value,
}

struct ThoughtState {
    id: String,
    native: String,
    started: String,
    text: String,
}

struct Active {
    turn: Turn,
    mode: Mode,
    model: String,
    writing: Option<(String, Writing)>,
    thought: Option<ThoughtState>,
    tools: HashMap<String, ToolState>,
    plan_id: Option<(String, String)>,
    reply_open: bool,
    segment: u64,
    window: i64,
    /// Latest per-call context window usage reported by `usage_update`, kept separate from cumulative turn totals.
    context_used: Option<i64>,
    last_usage: Value,
    /// Usage accumulated from earlier `session/prompt` calls in a steered turn.
    base_input: i64,
    base_cached: i64,
    base_output: i64,
    base_thinking: i64,
    turn_input: i64,
    turn_cached: i64,
    turn_output: i64,
    turn_thinking: i64,
    has_usage: bool,
    /// What the agent wrote in this turn, up to `SAID`, to see whether it only says that a limit is reached.
    said: String,
}

/// How much of a reply is kept to read a notice of a limit in it.
const SAID: usize = 600;

impl Active {
    fn new(turn: Turn, mode: Mode, model: String) -> Self {
        Self {
            turn,
            mode,
            model,
            writing: None,
            thought: None,
            tools: HashMap::new(),
            plan_id: None,
            reply_open: false,
            segment: 0,
            window: GEMINI_WINDOW,
            context_used: None,
            last_usage: Value::Null,
            base_input: 0,
            base_cached: 0,
            base_output: 0,
            base_thinking: 0,
            turn_input: 0,
            turn_cached: 0,
            turn_output: 0,
            turn_thinking: 0,
            has_usage: false,
            said: String::new(),
        }
    }

    /// Commits the current prompt's token totals before a follow-up prompt reports its own.
    fn commit_prompt_usage(&mut self) {
        self.base_input += self.turn_input;
        self.base_cached += self.turn_cached;
        self.base_output += self.turn_output;
        self.base_thinking += self.turn_thinking;
        self.turn_input = 0;
        self.turn_cached = 0;
        self.turn_output = 0;
        self.turn_thinking = 0;
    }

    /// Whether a non-daemon background command or scheduled wake is still running after a prompt settles.
    fn has_outliving_tools(&self) -> bool {
        self.tools.values().any(|tool| {
            if tool.name == "schedule"
                || matches!(
                    tool.title_hint.as_str(),
                    "Run schedule" | "Running schedule"
                )
            {
                return true;
            }
            let is_exec = tool.name == "run_command" || tool.kind_hint == "execute";
            is_exec && tool.params["IsDaemon"] != true
        })
    }

    /// Closes any open reply/thought at a steer boundary so post-steer output starts a fresh segment.
    fn begin_new_segment(&mut self) -> Vec<Event> {
        let mut events = self.close_thought("completed");
        events.extend(self.close_writing("completed"));
        self.segment += 1;
        self.reply_open = false;
        self.said.clear();
        events
    }

    fn due(&self) -> Option<std::time::Instant> {
        self.writing.as_ref().and_then(|(_, writing)| writing.due())
    }

    fn flush(&mut self) -> Vec<Event> {
        let Some((_, writing)) = self.writing.as_mut() else {
            return Vec::new();
        };
        let (native, started) = (writing.native.clone(), writing.started.clone());
        match writing.flush() {
            Some(shown) => self
                .turn
                .reply(&native, shown, "running", &started, &json!({})),
            None => Vec::new(),
        }
    }

    fn close_writing(&mut self, status: &str) -> Vec<Event> {
        let Some((_, writing)) = self.writing.take() else {
            return Vec::new();
        };
        if writing.text().is_empty() {
            return Vec::new();
        }
        self.turn.reply(
            &writing.native,
            writing.text(),
            status,
            &writing.started,
            &json!({}),
        )
    }

    fn close_thought(&mut self, status: &str) -> Vec<Event> {
        let Some(thought) = self.thought.take() else {
            return Vec::new();
        };
        let trimmed = thought.text.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let item = Item {
            native: &thought.native,
            reference: None,
            node: &self.turn.node,
            kind: "reasoning",
            status,
            started: &thought.started,
            title: json!("Thinking"),
            fields: json!({ "text": trimmed, "streaming": false }),
        };
        let id = ids::item("turn-item", self.turn.driver, &thought.native);
        vec![self.turn.item(&id, &item)]
    }

    fn record_usage(&mut self, used: Option<i64>, size: Option<i64>, usage: &Value) -> Vec<Event> {
        if let Some(size) = size.filter(|n| *n > 0) {
            self.window = size;
        }
        if let Some(used) = used.filter(|n| *n > 0) {
            self.context_used = Some(used);
        }
        let context_used = self.context_used;
        if let Some(counted) = counted_usage(usage, self.window, context_used) {
            self.has_usage = true;
            self.turn_input = counted.input_total;
            self.turn_cached = counted.cached;
            self.turn_output = counted.output;
            self.turn_thinking = counted.thinking;
            self.last_usage = counted.token_usage.clone();
            return vec![self.turn.record(&json!({
                "tokenUsage": counted.token_usage,
                "model": self.model,
            }))];
        }
        if let Some(used) = context_used {
            let token_usage = json!({
                "usedTokens": used,
                "maxTokens": self.window,
                "updatedAt": time::now(),
            });
            self.last_usage = token_usage.clone();
            return vec![self.turn.record(&json!({
                "tokenUsage": token_usage,
                "model": self.model,
            }))];
        }
        Vec::new()
    }

    fn handle_update(&mut self, update: &Value) -> Vec<Event> {
        match text(update, "sessionUpdate") {
            "agent_message_chunk" => {
                let mut events = self.close_thought("completed");
                let delta = chunk_text(&update["content"]);
                if delta.is_empty() {
                    return events;
                }
                self.reply_open = true;
                if self.said.len() < SAID {
                    self.said.push_str(delta);
                }
                let id = text(update, "messageId");
                let key = if id.is_empty() { "reply" } else { id };
                if self
                    .writing
                    .as_ref()
                    .is_some_and(|(current, _)| current != key)
                {
                    events.extend(self.close_writing("completed"));
                }
                let created = self.writing.is_none();
                let segment = self.segment;
                let (_, writing) = self.writing.get_or_insert_with(|| {
                    let native = if segment == 0 {
                        format!("{}:msg:{key}", self.turn.native)
                    } else {
                        format!("{}:msg:s{segment}:{key}", self.turn.native)
                    };
                    (key.to_owned(), Writing::new(native, self.mode))
                });
                if created {
                    events.push(self.turn.place(&writing.native));
                }
                let (native, started) = (writing.native.clone(), writing.started.clone());
                if let Some(shown) = writing.add(delta) {
                    events.extend(
                        self.turn
                            .reply(&native, shown, "running", &started, &json!({})),
                    );
                }
                events
            }
            "agent_thought_chunk" => {
                let mut events = self.close_writing("completed");
                let delta = chunk_text(&update["content"]);
                if delta.is_empty() {
                    return events;
                }
                self.reply_open = true;
                let id = text(update, "messageId");
                let key = if id.is_empty() { "thought" } else { id };
                if self
                    .thought
                    .as_ref()
                    .is_some_and(|current| current.id != key)
                {
                    events.extend(self.close_thought("completed"));
                }
                let segment = self.segment;
                let thought = self.thought.get_or_insert_with(|| ThoughtState {
                    id: key.to_owned(),
                    native: if segment == 0 {
                        format!("{}:thought:{key}", self.turn.native)
                    } else {
                        format!("{}:thought:s{segment}:{key}", self.turn.native)
                    },
                    started: time::now(),
                    text: String::new(),
                });
                thought.text.push_str(delta);
                events
            }
            "tool_call" | "tool_call_update" => {
                let mut events = self.close_thought("completed");
                events.extend(self.close_writing("completed"));
                let tool_id = text(update, "toolCallId");
                if tool_id.is_empty() {
                    return events;
                }
                let name = text(update, "name");
                let kind_hint = text(update, "kind");
                let title_hint = text(update, "title");
                let params = update
                    .get("rawInput")
                    .filter(|value| value.is_object())
                    .or_else(|| update.get("args").filter(|value| value.is_object()))
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let first = !self.tools.contains_key(tool_id);
                let tool = self
                    .tools
                    .entry(tool_id.to_owned())
                    .or_insert_with(|| ToolState {
                        name: name.to_owned(),
                        kind_hint: kind_hint.to_owned(),
                        title_hint: title_hint.to_owned(),
                        started: time::now(),
                        params: params.clone(),
                    });
                if !name.is_empty() {
                    tool.name = name.to_owned();
                }
                if !kind_hint.is_empty() {
                    tool.kind_hint = kind_hint.to_owned();
                }
                if !title_hint.is_empty() {
                    tool.title_hint = title_hint.to_owned();
                }
                if !params.as_object().is_none_or(serde_json::Map::is_empty) {
                    tool.params = params;
                }
                let status = match text(update, "status") {
                    "completed" => "completed",
                    "failed" => "failed",
                    _ => "running",
                };
                let finished = status != "running";
                let output = finished.then(|| acp_tool_output(update));
                let (kind, title, fields) = tool_fields(
                    &tool.name,
                    &tool.kind_hint,
                    &tool.title_hint,
                    &tool.params,
                    output.as_deref(),
                );
                let native = format!("{}:tool:{tool_id}", self.turn.native);
                let mut shown = self.turn.tool(&Item {
                    native: &native,
                    reference: Some(tool_id),
                    node: &ids::item("node", self.turn.driver, &native),
                    kind,
                    status,
                    started: &tool.started,
                    title,
                    fields,
                });
                if !first && !finished {
                    shown.remove(0);
                }
                events.extend(shown);
                if finished {
                    self.tools.remove(tool_id);
                    self.reply_open = false;
                }
                events
            }
            "plan" => {
                let Some(entries) = update["entries"].as_array() else {
                    return Vec::new();
                };
                let steps: Vec<(String, String, String)> = entries
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, entry)| {
                        let content = text(entry, "content").trim();
                        if content.is_empty() {
                            return None;
                        }
                        let status = match text(entry, "status") {
                            "completed" => "completed",
                            "in_progress" => "in_progress",
                            _ => "pending",
                        };
                        Some((
                            format!("step-{}", idx + 1),
                            content.to_owned(),
                            status.to_owned(),
                        ))
                    })
                    .collect();
                if steps.is_empty() {
                    return Vec::new();
                }
                let (plan_id, started) = self
                    .plan_id
                    .get_or_insert_with(|| (self.turn.plan_id(), time::now()))
                    .clone();
                let native = format!("{}:plan", self.turn.native);
                self.turn
                    .todo((&native, None), &plan_id, &started, &steps, None)
            }
            "usage_update" => {
                self.reply_open = false;
                self.record_usage(
                    update["used"].as_i64(),
                    update["size"].as_i64(),
                    &update["_meta"]["antigravity"]["turnUsage"],
                )
            }
            _ => Vec::new(),
        }
    }

    fn finish(mut self, status: &str) -> (Vec<Event>, Value, Value) {
        let part = if status == "completed" {
            "completed"
        } else {
            "interrupted"
        };
        let mut events = self.close_thought(part);
        events.extend(self.close_writing(part));
        for (tool_id, tool) in std::mem::take(&mut self.tools) {
            let native = format!("{}:tool:{tool_id}", self.turn.native);
            let (kind, title, fields) = tool_fields(
                &tool.name,
                &tool.kind_hint,
                &tool.title_hint,
                &tool.params,
                None,
            );
            events.extend(self.turn.tool(&Item {
                native: &native,
                reference: Some(&tool_id),
                node: &ids::item("node", self.turn.driver, &native),
                kind,
                status: part,
                started: &tool.started,
                title,
                fields,
            }));
        }
        let mut turn_fields = json!({ "model": self.model });
        let mut conversation = json!({});
        if self.has_usage {
            turn_fields["turnTokenUsage"] = json!({
                "usageScope": "main_agent",
                "usageStatus": "complete",
                "hasSubagents": false,
                "inputTokens": self.base_input + self.turn_input,
                "cachedInputTokens": self.base_cached + self.turn_cached,
                "outputTokens": self.base_output + self.turn_output,
                "reasoningOutputTokens": self.base_thinking + self.turn_thinking,
                "models": [self.model],
            });
        }
        if self.last_usage.is_object() {
            turn_fields["tokenUsage"] = self.last_usage.clone();
            conversation["contextUsage"] = json!({
                "usedTokens": self.last_usage["usedTokens"],
                "maxTokens": self.last_usage["maxTokens"],
            });
        }
        (events, turn_fields, conversation)
    }
}

fn parse_permission_options(params: &Value) -> Vec<PermissionOption> {
    params["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|opt| {
            let id = text(opt, "optionId").trim();
            if id.is_empty() {
                return None;
            }
            let kind = text(opt, "kind").trim().to_owned();
            let name = text(opt, "name").trim();
            let name = if name.is_empty() { id } else { name }.to_owned();
            Some(PermissionOption {
                id: id.to_owned(),
                kind,
                name,
            })
        })
        .collect()
}

fn permission_request_kind(tool_call: &Value) -> &'static str {
    match text(tool_call, "kind") {
        "read" | "search" => "file-read",
        "edit" => "file-change",
        _ => "command",
    }
}

fn should_auto_approve(runtime_mode: &str, tool_call: &Value) -> bool {
    if runtime_mode == "full-access" {
        return true;
    }
    if runtime_mode == "auto-accept-edits" {
        return matches!(text(tool_call, "kind"), "edit" | "read" | "search");
    }
    false
}

fn parse_elicitation_choices(entries: &Value) -> Vec<ElicitationChoice> {
    entries
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            if let Some(s) = entry.as_str() {
                let label = s.trim();
                if label.is_empty() {
                    return None;
                }
                return Some(ElicitationChoice {
                    const_val: s.to_owned(),
                    label: label.to_owned(),
                });
            }
            let const_val = entry["const"].as_str()?;
            let label = entry["title"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(const_val);
            Some(ElicitationChoice {
                const_val: const_val.to_owned(),
                label: label.to_owned(),
            })
        })
        .collect()
}

fn parse_elicitation_form(params: &Value) -> Option<(Vec<Value>, Vec<ElicitationField>)> {
    if text(params, "mode") != "form" {
        return None;
    }
    let props = params["requestedSchema"]["properties"].as_object()?;
    let is_other = |key: &str| {
        props
            .get(key)
            .is_some_and(|v| v["type"] == "string" && v["title"] == "Other")
    };
    let mut keys: Vec<&String> = props
        .keys()
        .filter(|key| {
            !key.strip_suffix("_other")
                .is_some_and(|base| props.contains_key(base) && is_other(key))
        })
        .collect();
    // `agy` sends `q1`, `q10`, `q2` in lexical order; sort numerically when all keys are `qN`.
    let q_index = |key: &str| key.strip_prefix('q').and_then(|n| n.parse::<usize>().ok());
    if keys.iter().all(|k| q_index(k).is_some()) {
        keys.sort_by_key(|k| q_index(k).unwrap_or(usize::MAX));
    }
    let mut questions = Vec::new();
    let mut fields = Vec::new();
    for (idx, key) in keys.into_iter().enumerate() {
        let Some(prop) = props.get(key) else {
            continue;
        };
        let other_key = format!("{key}_other");
        let has_other = is_other(&other_key);
        let field_type = text(prop, "type");
        let (multi_select, choices) = match field_type {
            "string" => {
                let choices = if prop["oneOf"].is_array() {
                    parse_elicitation_choices(&prop["oneOf"])
                } else {
                    parse_elicitation_choices(&prop["enum"])
                };
                (false, choices)
            }
            "array" => {
                let items = &prop["items"];
                let choices = if items["anyOf"].is_array() {
                    parse_elicitation_choices(&items["anyOf"])
                } else {
                    parse_elicitation_choices(&items["enum"])
                };
                (true, choices)
            }
            _ => continue,
        };
        let title = text(prop, "title").trim();
        let desc = text(prop, "description").trim();
        let question_text = if !desc.is_empty() {
            desc
        } else if !title.is_empty() {
            title
        } else {
            key.as_str()
        };
        let options: Vec<Value> = choices
            .iter()
            .map(|c| {
                json!({
                    "value": c.const_val,
                    "label": c.label,
                    "description": c.label,
                })
            })
            .collect();
        let allow_custom = choices.is_empty() || has_other;
        questions.push(json!({
            "id": key,
            "header": format!("Question {}", idx + 1),
            "question": question_text,
            "multiSelect": multi_select,
            "allowCustomAnswer": allow_custom,
            "options": options,
        }));
        fields.push(ElicitationField {
            id: key.clone(),
            multi_select,
            has_other,
            choices,
        });
    }
    if questions.is_empty() {
        return None;
    }
    Some((questions, fields))
}

async fn handle_elicitation(
    app: &App,
    session: &Session,
    active: &Active,
    rpc_id: Value,
    params: &Value,
) -> Result<(), Failure> {
    let Some((questions, fields)) = parse_elicitation_form(params) else {
        let _ = session.program.send(&json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "result": { "action": "cancel" },
        }));
        return Ok(());
    };
    let native = format!("{}:elicit:{}", active.turn.native, time::uuid());
    let asked = Asked::new(
        &active.turn,
        &native,
        "user_input",
        json!({ "questions": questions }),
    );
    let waiting = Waiting {
        rpc_id,
        kind: WaitingKind::Elicitation { fields },
    };
    let events = active.turn.request(&asked, &json!({}));
    session
        .waiting
        .lock()
        .unwrap_or_else(|held| held.into_inner())
        .insert(asked.id.clone(), waiting);
    store(app, &active.turn.thread, events).await
}

async fn handle_permission(
    app: &App,
    session: &Session,
    active: &Active,
    rpc_id: Value,
    params: &Value,
    runtime_mode: &str,
) -> Result<(), Failure> {
    let options = parse_permission_options(params);
    let tool_call = &params["toolCall"];
    let tool_id = text(tool_call, "toolCallId");
    let is_question = tool_id.starts_with("interaction_");
    if !is_question && should_auto_approve(runtime_mode, tool_call) {
        let picked = options
            .iter()
            .find(|opt| opt.kind == "allow_always")
            .or_else(|| options.iter().find(|opt| opt.kind == "allow_once"))
            .or_else(|| options.first());
        let outcome = match picked {
            Some(opt) => json!({ "outcome": "selected", "optionId": opt.id }),
            None => json!({ "outcome": "cancelled" }),
        };
        let _ = session.program.send(&json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "result": { "outcome": outcome },
        }));
        return Ok(());
    }
    let native = if tool_id.is_empty() {
        format!("{}:perm:{}", active.turn.native, time::uuid())
    } else {
        format!("{}:tool:{tool_id}", active.turn.native)
    };
    let (asked, waiting) = if is_question && !options.is_empty() {
        let question_text = text(tool_call, "title").trim();
        let question_text = if question_text.is_empty() {
            "Choose an option."
        } else {
            question_text
        };
        let choices: Vec<Value> = options
            .iter()
            .map(|opt| {
                json!({
                    "value": opt.id,
                    "label": opt.name,
                    "description": opt.name,
                })
            })
            .collect();
        let asked = Asked::new(
            &active.turn,
            &native,
            "user_input",
            json!({
                "questions": [{
                    "id": tool_id,
                    "header": "Question",
                    "question": question_text,
                    "multiSelect": false,
                    "allowCustomAnswer": false,
                    "options": choices,
                }]
            }),
        );
        let waiting = Waiting {
            rpc_id,
            kind: WaitingKind::Permission {
                question_id: Some(tool_id.to_owned()),
                options,
            },
        };
        (asked, waiting)
    } else {
        let raw_input = &tool_call["rawInput"];
        let prompt = first_text(
            raw_input,
            &[
                "CommandLine",
                "command_line",
                "commandLine",
                "command",
                "TargetFile",
                "Path",
                "path",
            ],
        )
        .or_else(|| {
            let title = text(tool_call, "title").trim();
            (!title.is_empty()).then_some(title)
        })
        .unwrap_or("Approve action");
        let mut ui_options = Vec::new();
        if options.iter().any(|opt| opt.kind == "allow_once") {
            ui_options.push(json!({ "decision": "accept", "label": "Allow once" }));
        }
        if options.iter().any(|opt| opt.kind == "allow_always") {
            ui_options.push(json!({
                "decision": "acceptForSession",
                "label": "Allow for this thread",
            }));
        }
        if options.iter().any(|opt| opt.kind == "reject_once") {
            ui_options.push(json!({ "decision": "decline", "label": "Deny" }));
        }
        ui_options.push(json!({ "decision": "cancel", "label": "Cancel" }));
        let asked = Asked::new(
            &active.turn,
            &native,
            permission_request_kind(tool_call),
            json!({
                "prompt": prompt,
                "options": ui_options,
            }),
        );
        let waiting = Waiting {
            rpc_id,
            kind: WaitingKind::Permission {
                question_id: None,
                options,
            },
        };
        (asked, waiting)
    };
    let events = active.turn.request(&asked, &json!({}));
    session
        .waiting
        .lock()
        .unwrap_or_else(|held| held.into_inner())
        .insert(asked.id.clone(), waiting);
    store(app, &active.turn.thread, events).await
}

fn is_forwarded_child_update(session_id: &str, params: &Value) -> bool {
    let sid = text(params, "sessionId");
    if !sid.is_empty() && sid != session_id {
        return true;
    }
    params["update"]["_meta"]["antigravity"]["subagentSessionId"].is_string()
}

fn earliest_instant(
    a: Option<std::time::Instant>,
    b: Option<std::time::Instant>,
) -> Option<std::time::Instant> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

async fn release_steers(
    app: &App,
    session: &Session,
    active: &mut Active,
    idle: bool,
) -> Result<(), Failure> {
    let ready = session
        .state
        .lock()
        .unwrap_or_else(|held| held.into_inner())
        .take_ready_steers(idle);
    if ready.is_empty() {
        return Ok(());
    }
    let mut events = active.begin_new_segment();
    events.extend(runs::steered(app, &active.turn, ready.into_iter()).await?);
    if !events.is_empty() {
        store(app, &active.turn.thread, events).await?;
    }
    Ok(())
}

async fn listen(
    app: &App,
    session: &Session,
    active: &mut Active,
    rx: &mut mpsc::UnboundedReceiver<Value>,
    runtime_mode: &str,
) -> Result<bool, Failure> {
    let mut post_settle_deadline: Option<std::time::Instant> = None;
    let mut post_settle_idle_at: Option<std::time::Instant> = None;
    loop {
        let flush_due = active.due();
        let hold_due = earliest_instant(post_settle_deadline, post_settle_idle_at);
        let next = tokio::select! {
            item = rx.recv() => item,
            () = streaming::until(flush_due) => {
                let events = active.flush();
                if !events.is_empty() {
                    store(app, &active.turn.thread, events).await?;
                }
                continue;
            }
            () = streaming::until(hold_due) => {
                let mut state = session
                    .state
                    .lock()
                    .unwrap_or_else(|held| held.into_inner());
                if state.in_flight.is_empty() {
                    state.ended = true;
                    return Ok(true);
                }
                post_settle_deadline = None;
                post_settle_idle_at = None;
                continue;
            }
        };
        let Some(value) = next else {
            if session.stopped.load(Ordering::Acquire) || post_settle_deadline.is_some() {
                return Ok(false);
            }
            return Err("Google closed the conversation unexpectedly. Check agy login.".into());
        };
        let method = text(&value, "method");
        if method.is_empty() {
            let Some(resp_id) = value["id"].as_u64() else {
                continue;
            };
            let has_error = !value["error"].is_null();
            let result = &value["result"];
            let cancelled = text(result, "stopReason") == "cancelled";
            let ok = !has_error && !cancelled;
            let hold_open = ok && active.has_outliving_tools();
            let outcome = session
                .state
                .lock()
                .unwrap_or_else(|held| held.into_inner())
                .finish_prompt(resp_id, ok, hold_open);
            let Some(outcome) = outcome else {
                continue;
            };
            let mut events = Vec::new();
            if result["usage"].is_object() {
                events.extend(active.record_usage(None, None, &result["usage"]));
            }
            if !outcome.all_done || hold_open {
                active.commit_prompt_usage();
                if !outcome.all_done {
                    events.extend(active.begin_new_segment());
                }
            }
            if !outcome.steered.is_empty() {
                let ids = outcome.steered.into_iter();
                events.extend(runs::steered(app, &active.turn, ids).await?);
            }
            if !events.is_empty() {
                store(app, &active.turn.thread, events).await?;
            }
            if !outcome.all_done {
                post_settle_deadline = None;
                post_settle_idle_at = None;
                continue;
            }
            if hold_open {
                post_settle_deadline = Some(std::time::Instant::now() + POST_SETTLE_HOLD);
                post_settle_idle_at = None;
                continue;
            }
            if has_error {
                return Err(rpc_error_message(&value["error"]).into());
            }
            if cancelled {
                session.stopped.store(true, Ordering::Release);
                return Ok(false);
            }
            return Ok(true);
        }
        if !value["id"].is_null() {
            let rpc_id = value["id"].clone();
            post_settle_idle_at = None;
            match method {
                "session/request_permission" => {
                    release_steers(app, session, active, !active.reply_open).await?;
                    handle_permission(app, session, active, rpc_id, &value["params"], runtime_mode)
                        .await?;
                }
                "elicitation/create" => {
                    release_steers(app, session, active, !active.reply_open).await?;
                    handle_elicitation(app, session, active, rpc_id, &value["params"]).await?;
                }
                _ => {
                    let _ = session.program.send(&json!({
                        "jsonrpc": "2.0",
                        "id": rpc_id,
                        "error": { "code": -32601, "message": "Method not found" },
                    }));
                }
            }
            continue;
        }
        if method == "session/update" {
            let is_child = is_forwarded_child_update(&session.session_id, &value["params"]);
            let update = &value["params"]["update"];
            let kind = text(update, "sessionUpdate");
            let is_known_tool = matches!(kind, "tool_call" | "tool_call_update")
                && active.tools.contains_key(text(update, "toolCallId"));
            let starts_new_step = !is_child
                && (matches!(kind, "agent_message_chunk" | "agent_thought_chunk")
                    || (matches!(kind, "tool_call" | "tool_call_update") && !is_known_tool));
            if starts_new_step {
                post_settle_idle_at = None;
                release_steers(app, session, active, !active.reply_open).await?;
            }
            let mut events = active.handle_update(update);
            if !is_child && kind == "usage_update" {
                let (had_steers, finish_hold) = {
                    let mut state = session
                        .state
                        .lock()
                        .unwrap_or_else(|held| held.into_inner());
                    if state.has_pending_steers() {
                        state.mark_steers_ready();
                        (true, false)
                    } else if post_settle_deadline.is_some()
                        && state.in_flight.is_empty()
                        && !active.has_outliving_tools()
                    {
                        state.ended = true;
                        (false, true)
                    } else {
                        (false, false)
                    }
                };
                if had_steers {
                    events.extend(active.begin_new_segment());
                } else if finish_hold {
                    if !events.is_empty() {
                        store(app, &active.turn.thread, events).await?;
                    }
                    return Ok(true);
                }
            } else if !is_child
                && is_known_tool
                && matches!(text(update, "status"), "completed" | "failed")
                && !active.reply_open
            {
                let mut state = session
                    .state
                    .lock()
                    .unwrap_or_else(|held| held.into_inner());
                if state.has_pending_steers() {
                    state.mark_steers_ready();
                } else if post_settle_deadline.is_some()
                    && state.in_flight.is_empty()
                    && !active.has_outliving_tools()
                {
                    post_settle_idle_at = Some(std::time::Instant::now() + POST_SETTLE_GRACE);
                }
            }
            if !events.is_empty() {
                store(app, &active.turn.thread, events).await?;
            }
        }
    }
}

fn chunk_text(content: &Value) -> &str {
    if content["type"] == "text" {
        text(content, "text")
    } else {
        content.as_str().unwrap_or_default()
    }
}

struct CountedUsage {
    input_total: i64,
    cached: i64,
    output: i64,
    thinking: i64,
    token_usage: Value,
}

fn counted_usage(usage: &Value, window: i64, used: Option<i64>) -> Option<CountedUsage> {
    if !usage.is_object() {
        return None;
    }
    let count = |camel: &str, snake: &str| {
        usage[camel]
            .as_i64()
            .or_else(|| usage[snake].as_i64())
            .unwrap_or(0)
            .max(0)
    };
    let uncached = count("inputTokens", "input_tokens");
    let cached_read = count("cachedReadTokens", "cache_read_tokens");
    let cached_write = count("cachedWriteTokens", "cache_write_tokens");
    let input_total = uncached + cached_read + cached_write;
    let output = count("outputTokens", "output_tokens");
    let thinking = count("thoughtTokens", "thinking_tokens");
    if input_total + output == 0 {
        return None;
    }
    let used_tokens = used.filter(|n| *n > 0).unwrap_or(input_total + output);
    let token_usage = json!({
        "usedTokens": used_tokens,
        "maxTokens": window,
        "inputTokens": input_total,
        "cachedInputTokens": cached_read,
        "outputTokens": output,
        "reasoningOutputTokens": thinking,
        "updatedAt": time::now(),
    });
    Some(CountedUsage {
        input_total,
        cached: cached_read,
        output,
        thinking,
        token_usage,
    })
}

/// A reply that only says that the quota is reached, such as "⚠️ Individual quota reached. … Resets in 2h8m55s.",
/// as the failure of a limit, with its reset time when it gives one.
fn quota_notice(said: &str, now_ms: i64) -> Option<Value> {
    let words = said
        .trim()
        .trim_start_matches(|letter: char| !letter.is_alphanumeric())
        .trim();
    let lower = words.to_ascii_lowercase();
    let quota = lower.contains("quota reached")
        || lower.contains("quota exceeded")
        || lower.contains("quota exhausted");
    if !quota || words.len() > 400 || words.contains("```") {
        return None;
    }
    let mut limit = failure("usage_limit", Some("rate_limit"), words);
    if let Some(after) = lower.split("resets in").nth(1) {
        let (mut seconds, mut number) = (0i64, None::<i64>);
        for letter in after.trim_start().chars() {
            match letter {
                '0'..='9' => {
                    number = Some(number.unwrap_or(0) * 10 + i64::from(letter as u8 - b'0'))
                }
                'h' | 'm' | 's' if number.is_some() => {
                    let unit = match letter {
                        'h' => 3600,
                        'm' => 60,
                        _ => 1,
                    };
                    seconds += number.take().unwrap_or(0) * unit;
                }
                ' ' => {}
                _ => break,
            }
        }
        if seconds > 0 {
            limit["resetAt"] = json!(time::iso(now_ms + seconds * 1000));
        }
    }
    Some(limit)
}

fn classify_error(message: &str) -> Value {
    let lower = message.to_ascii_lowercase();
    if lower.contains("rate limit")
        || lower.contains("quota")
        || lower.contains("resource_exhausted")
        || lower.contains("usage limit")
        || lower.contains("429")
    {
        failure("usage_limit", Some("rate_limit"), message)
    } else {
        failure("provider_error", None, message)
    }
}

fn first_text<'a>(input: &'a Value, names: &[&str]) -> Option<&'a str> {
    names
        .iter()
        .find_map(|name| input[name].as_str())
        .filter(|text| !text.is_empty())
}

fn clip_tail(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    format!("[Earlier output truncated]\n{}", &text[start..])
}

fn acp_tool_output(update: &Value) -> String {
    let raw = &update["rawOutput"];
    let text_out = if let Some(obj) = raw.as_object() {
        let from_obj = obj
            .get("error")
            .and_then(|err| err.as_str().or_else(|| err["message"].as_str()))
            .or_else(|| obj.get("output").and_then(Value::as_str))
            .or_else(|| obj.get("combinedOutput").and_then(Value::as_str))
            .or_else(|| obj.get("combined_output").and_then(Value::as_str))
            .or_else(|| obj.get("diff").and_then(Value::as_str))
            .filter(|s| !s.is_empty());
        from_obj.map(str::to_owned)
    } else {
        raw.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
    };
    if let Some(found) = text_out {
        return clip_tail(&found, MAX_TOOL_OUTPUT);
    }
    let parts: Vec<&str> = update["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            entry["content"]["text"]
                .as_str()
                .or_else(|| entry["text"].as_str())
                .filter(|s| !s.is_empty())
        })
        .collect();
    if parts.is_empty() {
        String::new()
    } else {
        clip_tail(&parts.join("\n"), MAX_TOOL_OUTPUT)
    }
}

fn tool_fields(
    name: &str,
    kind_hint: &str,
    title_hint: &str,
    params: &Value,
    output: Option<&str>,
) -> (&'static str, Value, Value) {
    match name {
        "run_command" => {
            let command = first_text(
                params,
                &[
                    "CommandLine",
                    "command_line",
                    "commandLine",
                    "command",
                    "cmd",
                ],
            )
            .or_else(|| (!title_hint.is_empty()).then_some(title_hint))
            .unwrap_or_default();
            let mut fields = json!({ "input": command });
            if let Some(about) = first_text(params, &["toolSummary", "description"]) {
                fields["description"] = json!(about);
            }
            if let Some(out) = output.filter(|s| !s.is_empty()) {
                fields["output"] = json!(out);
            }
            ("command_execution", Value::Null, fields)
        }
        "write_to_file"
        | "write_file"
        | "replace_file_content"
        | "multi_replace_file_content"
        | "edit_file"
        | "sed_file"
        | "notebook_edit" => {
            let path = first_text(
                params,
                &["Path", "TargetFile", "NotebookPath", "file_path", "path"],
            )
            .or_else(|| (!title_hint.is_empty()).then_some(title_hint))
            .unwrap_or("file");
            let operation = if matches!(name, "write_to_file" | "write_file") {
                "create"
            } else {
                "edit"
            };
            let mut fields = json!({ "fileName": path, "operation": operation });
            if let Some(out) = output.filter(|s| !s.is_empty()) {
                fields["diffStr"] = json!(out);
            }
            ("file_change", Value::Null, fields)
        }
        "search_web" | "read_url_content" | "read_browser_page" => {
            let asked = first_text(params, &["query", "Url", "url"]);
            let mut fields = json!({});
            if let Some(asked) = asked {
                fields["patterns"] = json!([asked]);
            }
            if let Some(out) = output.filter(|s| !s.trim().is_empty()) {
                let short: String = out.chars().take(2000).collect();
                let mut page = json!({ "snippet": short });
                if let Some(url) = first_text(params, &["Url", "url"]) {
                    page["url"] = json!(url);
                }
                fields["results"] = json!([page]);
            }
            let title = asked
                .map(|q| json!(format!("Searched {q}")))
                .unwrap_or_else(|| {
                    if title_hint.is_empty() {
                        Value::Null
                    } else {
                        json!(title_hint)
                    }
                });
            ("web_search", title, fields)
        }
        "read_file" | "view_file" => {
            let path = first_text(params, &["Path", "AbsolutePath", "file_path", "path"]);
            let mut fields = json!({ "toolName": "Read", "input": params });
            if let Some(out) = output.filter(|s| !s.is_empty()) {
                fields["output"] = json!(out);
            }
            let title = path
                .map(|p| json!(format!("Read {p}")))
                .unwrap_or(Value::Null);
            ("dynamic_tool", title, fields)
        }
        "grep_search" | "find_by_name" | "list_dir" => {
            let mapped = if name == "grep_search" {
                "Grep"
            } else {
                "Glob"
            };
            let target = first_text(
                params,
                &[
                    "Query",
                    "Pattern",
                    "DirectoryPath",
                    "SearchPath",
                    "SearchDirectory",
                ],
            );
            let mut fields = json!({ "toolName": mapped, "input": params });
            if let Some(out) = output.filter(|s| !s.is_empty()) {
                fields["output"] = json!(out);
            }
            let title = target
                .map(|t| json!(format!("{mapped} {t}")))
                .unwrap_or(Value::Null);
            ("dynamic_tool", title, fields)
        }
        "invoke_subagent" => {
            let label = first_text(params, &["Role", "TypeName"]).unwrap_or("Subagent");
            let mut fields = json!({ "input": params });
            if let Some(out) = output.filter(|s| !s.is_empty()) {
                fields["output"] = json!(out);
            }
            ("subagent", json!(label), fields)
        }
        other => match kind_hint {
            "execute" => {
                let command = first_text(
                    params,
                    &[
                        "CommandLine",
                        "command_line",
                        "commandLine",
                        "command",
                        "cmd",
                    ],
                )
                .or_else(|| (!title_hint.is_empty()).then_some(title_hint))
                .unwrap_or_default();
                let mut fields = json!({ "input": command });
                if let Some(out) = output.filter(|s| !s.is_empty()) {
                    fields["output"] = json!(out);
                }
                ("command_execution", Value::Null, fields)
            }
            "edit" => {
                let path = first_text(params, &["Path", "TargetFile", "file_path", "path"])
                    .or_else(|| (!title_hint.is_empty()).then_some(title_hint))
                    .unwrap_or("file");
                let mut fields = json!({ "fileName": path, "operation": "edit" });
                if let Some(out) = output.filter(|s| !s.is_empty()) {
                    fields["diffStr"] = json!(out);
                }
                ("file_change", Value::Null, fields)
            }
            _ => {
                let label = if other.is_empty() { "tool" } else { other };
                let mut fields = json!({ "toolName": label, "input": params });
                if let Some(out) = output.filter(|s| !s.is_empty()) {
                    fields["output"] = json!(out);
                }
                let title = if title_hint.is_empty() {
                    Value::Null
                } else {
                    json!(title_hint)
                };
                ("dynamic_tool", title, fields)
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_that_only_says_the_quota_is_reached_is_a_limit() {
        let said = "⚠️ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 2h8m55s.";
        let limit = quota_notice(said, 1_000).unwrap();
        assert_eq!(limit["class"], "usage_limit");
        assert_eq!(
            limit["resetAt"],
            json!(time::iso(1_000 + (2 * 3600 + 8 * 60 + 55) * 1000))
        );
        assert!(
            limit["message"]
                .as_str()
                .unwrap()
                .starts_with("Individual quota reached.")
        );
        assert!(quota_notice("I checked the quota code and fixed it.", 0).is_none());
        assert!(quota_notice("Quota reached.", 0).unwrap()["resetAt"].is_null());
    }

    fn sample_turn() -> Turn {
        Turn {
            thread: "thread-1".to_owned(),
            run: "run-1".to_owned(),
            run_ordinal: 1,
            attempt: "attempt-1".to_owned(),
            node: "node-1".to_owned(),
            driver: GOOGLE,
            instance: GOOGLE.to_owned(),
            provider_thread: "pt-1".to_owned(),
            session: "sess-1".to_owned(),
            cwd: "/tmp".to_owned(),
            started_at: "2026-12-28T00:00:00.000Z".to_owned(),
            ordinal: 1,
            native: "turn:1".to_owned(),
        }
    }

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

    #[test]
    fn counts_acp_turn_usage_and_context_window() {
        let usage = json!({
            "inputTokens": 14414,
            "outputTokens": 275,
            "cachedReadTokens": 9460,
            "cachedWriteTokens": 0,
            "thoughtTokens": 177,
            "totalTokens": 24149
        });
        let counted = counted_usage(&usage, 1_048_576, Some(12_181)).unwrap();
        assert_eq!(counted.input_total, 23_874);
        assert_eq!(counted.cached, 9_460);
        assert_eq!(counted.output, 275);
        assert_eq!(counted.thinking, 177);
        assert_eq!(counted.token_usage["usedTokens"], 12_181);
        assert_eq!(counted.token_usage["maxTokens"], 1_048_576);
    }

    #[test]
    fn final_turn_usage_keeps_context_window_from_usage_update() {
        let mut active = Active::new(sample_turn(), Mode::Paragraphs, "gemini-4-neon".to_owned());
        active.record_usage(
            Some(42_000),
            Some(1_048_576),
            &json!({
                "inputTokens": 30_000,
                "cachedReadTokens": 10_000,
                "outputTokens": 2_000,
                "thoughtTokens": 500
            }),
        );
        // Prompt result carries cumulative turn totals across multiple tool calls without `used`.
        active.record_usage(
            None,
            None,
            &json!({
                "inputTokens": 180_000,
                "cachedReadTokens": 420_000,
                "outputTokens": 12_000,
                "thoughtTokens": 4_000
            }),
        );
        let (_, turn_fields, conversation) = active.finish("completed");
        assert_eq!(turn_fields["tokenUsage"]["usedTokens"], 42_000);
        assert_eq!(turn_fields["tokenUsage"]["maxTokens"], 1_048_576);
        assert_eq!(conversation["contextUsage"]["usedTokens"], 42_000);
        assert_eq!(turn_fields["turnTokenUsage"]["inputTokens"], 600_000);
        assert_eq!(turn_fields["turnTokenUsage"]["cachedInputTokens"], 420_000);
        assert_eq!(turn_fields["turnTokenUsage"]["outputTokens"], 12_000);
    }

    #[test]
    fn streams_concurrent_background_tools_without_blocking() {
        let mut active = Active::new(sample_turn(), Mode::Paragraphs, "gemini-4-neon".to_owned());
        // Tool A starts and remains in_progress in the background.
        let ev1 = active.handle_update(&json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_bg",
            "name": "run_command",
            "kind": "execute",
            "status": "in_progress",
            "title": "sleep 20",
            "rawInput": { "CommandLine": "sleep 20" }
        }));
        assert!(!ev1.is_empty());
        assert!(active.tools.contains_key("call_bg"));

        // Tool B starts and finishes while Tool A is still running.
        let ev2 = active.handle_update(&json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_fast",
            "name": "run_command",
            "kind": "execute",
            "status": "in_progress",
            "title": "echo hi",
            "rawInput": { "CommandLine": "echo hi" }
        }));
        assert!(!ev2.is_empty());
        let ev3 = active.handle_update(&json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call_fast",
            "status": "completed",
            "rawOutput": { "output": "hi\n" }
        }));
        assert!(ev3.iter().any(|ev| {
            ev.kind == "turn-item.updated"
                && ev.payload["status"] == "completed"
                && ev.payload["output"] == "hi\n"
        }));
        assert!(!active.tools.contains_key("call_fast"));
        assert!(active.tools.contains_key("call_bg"));

        // Assistant text also streams while Tool A is still open.
        let ev4 = active.handle_update(&json!({
            "sessionUpdate": "agent_message_chunk",
            "messageId": "step-4",
            "content": { "type": "text", "text": "Done!\n\n" }
        }));
        assert!(ev4.iter().any(|ev| ev.kind == "message.updated"));
    }

    #[test]
    fn maps_permission_and_question_responses() {
        let waiting = Waiting {
            rpc_id: json!(9),
            kind: WaitingKind::Permission {
                question_id: None,
                options: vec![
                    PermissionOption {
                        id: "allow-1".to_owned(),
                        kind: "allow_once".to_owned(),
                        name: "Allow once".to_owned(),
                    },
                    PermissionOption {
                        id: "always-1".to_owned(),
                        kind: "allow_always".to_owned(),
                        name: "Allow always".to_owned(),
                    },
                    PermissionOption {
                        id: "deny-1".to_owned(),
                        kind: "reject_once".to_owned(),
                        name: "Deny".to_owned(),
                    },
                ],
            },
        };
        assert_eq!(
            waiting.respond(&json!({ "decision": "accept" }))["result"]["outcome"]["optionId"],
            "allow-1"
        );
        assert_eq!(
            waiting.respond(&json!({ "decision": "acceptForSession" }))["result"]["outcome"]["optionId"],
            "always-1"
        );
        assert_eq!(
            waiting.respond(&json!({ "decision": "decline" }))["result"]["outcome"]["optionId"],
            "deny-1"
        );
        assert_eq!(
            waiting.respond(&json!({ "decision": "cancel" }))["result"]["outcome"]["outcome"],
            "cancelled"
        );
    }

    #[test]
    fn maps_agy_tools_to_timeline_items() {
        let (kind, _, fields) = tool_fields(
            "run_command",
            "execute",
            "echo hi",
            &json!({ "CommandLine": "echo hi", "toolSummary": "Print hi" }),
            Some("hi\n"),
        );
        assert_eq!(kind, "command_execution");
        assert_eq!(fields["input"], "echo hi");
        assert_eq!(fields["description"], "Print hi");
        assert_eq!(fields["output"], "hi\n");

        let (kind, _, fields) = tool_fields(
            "replace_file_content",
            "edit",
            "src/main.rs",
            &json!({ "TargetFile": "src/main.rs" }),
            None,
        );
        assert_eq!(kind, "file_change");
        assert_eq!(fields["fileName"], "src/main.rs");
        assert_eq!(fields["operation"], "edit");

        let (kind, title, fields) = tool_fields(
            "read_file",
            "read",
            "a.rs",
            &json!({ "Path": "a.rs" }),
            Some("ok"),
        );
        assert_eq!(kind, "dynamic_tool");
        assert_eq!(fields["toolName"], "Read");
        assert_eq!(title, "Read a.rs");
    }

    #[test]
    fn detects_agy_acp_prompt_steering_support_from_version() {
        assert!(!supports_prompt_steering(&json!({
            "agentInfo": { "version": "agy_acp_server_1.1.1" }
        })));
        assert!(!supports_prompt_steering(&json!({
            "agentInfo": { "version": "agy_acp_server_1.4.9" }
        })));
        assert!(supports_prompt_steering(&json!({
            "agentInfo": { "version": "agy_acp_server_1.5.0" }
        })));
        assert!(supports_prompt_steering(&json!({
            "agentInfo": { "version": "1.6.5" }
        })));
        assert!(supports_prompt_steering(&json!({
            "agentInfo": { "version": "agy_v2_1.5.26-rc1" }
        })));
        assert!(!supports_prompt_steering(&json!({})));
        assert_eq!(
            super::super::providers::capabilities(GOOGLE)["turns"]["supportsActiveSteering"],
            true
        );
    }

    #[test]
    fn tracks_overlapping_steer_prompts_until_all_complete() {
        let mut state = SessionState::new(6, 5);
        state.in_flight.push(6);
        state.steers.push(PendingSteer {
            prompt_id: 6,
            message_id: "msg-steer-1".to_owned(),
            ready: false,
        });
        assert!(state.take_ready_steers(false).is_empty());
        state.mark_steers_ready();
        assert_eq!(state.take_ready_steers(false), vec!["msg-steer-1"]);

        // First prompt settles while steer prompt 6 is still running.
        let first = state.finish_prompt(5, true, false).unwrap();
        assert!(!first.all_done);
        assert!(!state.ended);

        // Second steer arrives and finishes without an earlier boundary release.
        state.in_flight.push(7);
        state.steers.push(PendingSteer {
            prompt_id: 7,
            message_id: "msg-steer-2".to_owned(),
            ready: false,
        });
        let second = state.finish_prompt(6, true, false).unwrap();
        assert!(!second.all_done);
        assert!(state.steers[0].ready);

        // Cancelled prompt does not mark its unread steer as delivered.
        let cancelled = state.finish_prompt(7, false, false).unwrap();
        assert!(cancelled.all_done);
        assert!(cancelled.steered.is_empty());
        assert!(state.ended);
    }

    #[test]
    fn accumulates_usage_across_steered_prompts() {
        let mut active = Active::new(sample_turn(), Mode::Paragraphs, "gemini-4-neon".to_owned());
        active.record_usage(
            Some(10_000),
            Some(1_000_000),
            &json!({
                "inputTokens": 8_000,
                "cachedReadTokens": 2_000,
                "outputTokens": 500,
                "thoughtTokens": 100
            }),
        );
        active.commit_prompt_usage();
        active.record_usage(
            Some(14_000),
            Some(1_000_000),
            &json!({
                "inputTokens": 4_000,
                "cachedReadTokens": 9_000,
                "outputTokens": 700,
                "thoughtTokens": 200
            }),
        );
        let (_, turn_fields, conversation) = active.finish("completed");
        assert_eq!(turn_fields["turnTokenUsage"]["inputTokens"], 23_000);
        assert_eq!(turn_fields["turnTokenUsage"]["cachedInputTokens"], 11_000);
        assert_eq!(turn_fields["turnTokenUsage"]["outputTokens"], 1_200);
        assert_eq!(turn_fields["turnTokenUsage"]["reasoningOutputTokens"], 300);
        assert_eq!(conversation["contextUsage"]["usedTokens"], 14_000);
    }

    #[test]
    fn parses_and_answers_elicitation_ask_question_forms() {
        let params = json!({
            "mode": "form",
            "message": "2 questions",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "q2": {
                        "type": "array",
                        "title": "Pick tags",
                        "items": {
                            "anyOf": [
                                { "const": "1", "title": "Fast" },
                                { "const": "2", "title": "Safe" }
                            ]
                        }
                    },
                    "q2_other": { "type": "string", "title": "Other" },
                    "q1": {
                        "type": "string",
                        "title": "Pick color",
                        "oneOf": [
                            { "const": "1", "title": "Red" },
                            { "const": "2", "title": "Blue" }
                        ]
                    },
                    "q1_other": { "type": "string", "title": "Other" }
                }
            }
        });
        let (questions, fields) = parse_elicitation_form(&params).unwrap();
        assert_eq!(questions.len(), 2);
        assert_eq!(questions[0]["id"], "q1");
        assert_eq!(questions[0]["question"], "Pick color");
        assert_eq!(questions[0]["allowCustomAnswer"], true);
        assert_eq!(questions[1]["id"], "q2");
        assert_eq!(questions[1]["multiSelect"], true);

        let waiting = Waiting {
            rpc_id: json!(12),
            kind: WaitingKind::Elicitation { fields },
        };
        let reply = waiting.respond(&json!({
            "answers": {
                "q1": "Blue",
                "q2": ["Fast", "Custom tag"]
            }
        }));
        assert_eq!(reply["result"]["action"], "accept");
        assert_eq!(reply["result"]["content"]["q1"], "2");
        assert_eq!(reply["result"]["content"]["q2"], json!(["1"]));
        assert_eq!(reply["result"]["content"]["q2_other"], "Custom tag");
        assert_eq!(waiting.cancel()["result"]["action"], "cancel");
    }

    #[test]
    fn auto_approves_edits_only_in_auto_accept_edits_mode() {
        assert!(should_auto_approve(
            "full-access",
            &json!({ "kind": "execute" })
        ));
        assert!(should_auto_approve(
            "auto-accept-edits",
            &json!({ "kind": "edit" })
        ));
        assert!(should_auto_approve(
            "auto-accept-edits",
            &json!({ "kind": "read" })
        ));
        assert!(!should_auto_approve(
            "auto-accept-edits",
            &json!({ "kind": "execute" })
        ));
        assert!(!should_auto_approve(
            "approval-required",
            &json!({ "kind": "edit" })
        ));
    }

    #[test]
    fn holds_open_for_non_daemon_background_tools_and_schedules() {
        let mut active = Active::new(sample_turn(), Mode::Paragraphs, "gemini-4-neon".to_owned());
        assert!(!active.has_outliving_tools());

        // Daemon command does not hold the turn open.
        active.handle_update(&json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_daemon",
            "name": "run_command",
            "kind": "execute",
            "status": "in_progress",
            "rawInput": { "CommandLine": "npm run dev", "IsDaemon": true }
        }));
        assert!(!active.has_outliving_tools());

        // Non-daemon command holds the turn open.
        active.handle_update(&json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_build",
            "name": "run_command",
            "kind": "execute",
            "status": "in_progress",
            "rawInput": { "CommandLine": "cargo test" }
        }));
        assert!(active.has_outliving_tools());

        let mut state = SessionState::new(6, 5);
        let outcome = state.finish_prompt(5, true, true).unwrap();
        assert!(outcome.all_done);
        assert!(!state.ended);

        assert!(is_forwarded_child_update(
            "sess-root",
            &json!({ "sessionId": "sess-child", "update": {} })
        ));
        assert!(is_forwarded_child_update(
            "sess-root",
            &json!({
                "sessionId": "sess-root",
                "update": { "_meta": { "antigravity": { "subagentSessionId": "sub-1" } } }
            })
        ));
        assert!(!is_forwarded_child_update(
            "sess-root",
            &json!({ "sessionId": "sess-root", "update": {} })
        ));
    }

    #[test]
    fn post_steer_reply_starts_a_new_message_segment() {
        let mut active = Active::new(sample_turn(), Mode::Paragraphs, "gemini-4-neon".to_owned());
        let pre = active.handle_update(&json!({
            "sessionUpdate": "agent_message_chunk",
            "content": { "type": "text", "text": "First reply.\n\n" }
        }));
        let pre_id = pre
            .iter()
            .find(|ev| ev.kind == "message.updated")
            .unwrap()
            .payload["id"]
            .clone();
        let closed = active.begin_new_segment();
        assert!(!closed.is_empty());
        assert!(active.said.is_empty());

        let post = active.handle_update(&json!({
            "sessionUpdate": "agent_message_chunk",
            "content": { "type": "text", "text": "After steer.\n\n" }
        }));
        let post_id = post
            .iter()
            .find(|ev| ev.kind == "message.updated")
            .unwrap()
            .payload["id"]
            .clone();
        assert_ne!(pre_id, post_id);
    }
}
