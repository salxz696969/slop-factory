use super::accounts::{self, Account, GOOGLE};
use super::events::Event;
use super::ids;
use super::limits;
use super::program::{self, Output, Program};
use super::runs::{self, End, Plan, text};
use super::streaming::{self, Mode, Writing};
use super::turn::{Item, Turn, failure};
use super::{prompt, store};
use crate::App;
use crate::db::Failure;
use crate::time;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::time::timeout;

/// Standard Gemini context window in tokens.
const GEMINI_WINDOW: i64 = 1_000_000;
const LEAST_WINDOW: i64 = 100_000;

fn models(list: &str) -> Vec<Value> {
    list.lines()
        .filter_map(|line| {
            let (slug, name) = line.split_once('\t')?;
            slug.starts_with("gemini-").then(|| {
                json!({
                    "slug": slug,
                    "name": name.trim(),
                    "capabilities": null,
                    "contextSizes": {
                        "recommended": GEMINI_WINDOW,
                        "offered": [GEMINI_WINDOW],
                        "least": LEAST_WINDOW,
                        "most": GEMINI_WINDOW,
                    }
                })
            })
        })
        .collect()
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

pub struct Session {
    pub instance: String,
    program: Program,
    stopped: AtomicBool,
}

impl Session {
    pub async fn stop(&self) -> bool {
        self.stopped.store(true, Ordering::Release);
        self.program.kill().await;
        true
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

fn build_command(
    program_path: &Path,
    account: &Account,
    plan: &Plan,
    model: &str,
    resume: Option<&str>,
) -> Result<tokio::process::Command, Failure> {
    let mut command = program::command(program_path);
    account.prepare(&mut command);
    command.current_dir(&plan.turn.cwd).args([
        "--print=",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--model",
        model,
    ]);
    match (
        text(&plan.thread, "interactionMode"),
        text(&plan.thread, "runtimeMode"),
    ) {
        ("plan", _) => command.args(["--mode", "plan"]),
        ("default", "auto") => command.args(["--mode", "auto"]),
        ("default", "auto-accept-edits") => command.args(["--mode", "accept-edits"]),
        ("default", "full-access") => command.arg("--dangerously-skip-permissions"),
        ("default", "approval-required") => &mut command,
        _ => return Err(super::UNKNOWN_MODE.into()),
    };
    if let Some(native) = resume {
        command.args(["--conversation", native]);
    }
    Ok(command)
}

async fn start_and_init(
    program_path: &Path,
    account: &Account,
    plan: &Plan,
    model: &str,
    resume: Option<&str>,
) -> Result<(Program, Output, Value), Failure> {
    let command = build_command(program_path, account, plan, model, resume)?;
    let (program, mut output) = Program::start(command)?;
    let initialized = timeout(Duration::from_secs(45), next_event(&mut output)).await;
    match initialized {
        Ok(Ok(Some(value))) if value["event"] == "init" => Ok((program, output, value)),
        other => {
            program.kill().await;
            let message = match other {
                Ok(Ok(Some(value))) => {
                    let msg = text(&value["result"], "error");
                    if msg.is_empty() {
                        non_empty_error(&program, "Google could not start the conversation")
                    } else {
                        msg.to_owned()
                    }
                }
                Ok(Ok(None)) => {
                    non_empty_error(&program, "Google closed before starting. Check agy login")
                }
                Ok(Err(error)) => error.to_string(),
                Err(_) => "Google took too long to start.".to_owned(),
            };
            Err(message.into())
        }
    }
}

pub async fn begin(app: &App, plan: &Plan) -> Result<Arc<Session>, Failure> {
    let account = accounts::find(app, &plan.turn.instance).ok_or(accounts::GONE)?;
    let program_path = account.program()?;
    let model = text(&plan.run["modelSelection"], "model").to_owned();
    if !model.starts_with("gemini-") {
        return Err("Choose a Gemini model for Google.".into());
    }
    let mut plan = plan.clone();
    plan.without_copy();
    let resume = plan.native_thread().map(str::to_owned);
    let (mut program, mut output, init) =
        match start_and_init(&program_path, &account, &plan, &model, resume.as_deref()).await {
            Ok(started) => started,
            Err(_) if resume.is_some() => {
                // Saved conversation is gone or unusable; start fresh and hand off prior history.
                plan.lost = true;
                plan.provider_thread["nativeThreadRef"] = Value::Null;
                start_and_init(&program_path, &account, &plan, &model, None).await?
            }
            Err(error) => return Err(error),
        };
    let prepared = prepare(app, &plan, &init, resume.is_some() && !plan.lost).await;
    let message = match prepared {
        Ok(message) => message,
        Err(error) => {
            program.kill().await;
            return Err(error);
        }
    };
    program.send_last(&json!({
        "event": "user",
        "message": { "role": "user", "content": message }
    }));
    let session = Arc::new(Session {
        instance: account.id,
        program,
        stopped: AtomicBool::new(false),
    });
    let active = session.clone();
    let app = app.clone();
    tokio::spawn(async move {
        let turn = plan.turn.clone();
        let mut tracker = Active::new(turn.clone(), Mode::of(&app), model);
        let result = listen(&app, &mut tracker, &mut output).await;
        if result.is_err() || active.program.exit_code().await.is_none() {
            active.program.kill().await;
        }
        let (status, problem) = if active.stopped.load(Ordering::Acquire) {
            ("interrupted", None)
        } else if let Err(error) = result {
            let text = error.to_string();
            let detail = if text.is_empty() {
                non_empty_error(&active.program, "Google could not complete the turn")
            } else {
                text
            };
            ("failed", Some(classify_error(&detail)))
        } else {
            ("completed", None)
        };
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
    Ok(session)
}

async fn prepare(app: &App, plan: &Plan, init: &Value, resumed: bool) -> Result<String, Failure> {
    let native = init["conversation_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or("Google did not return a conversation ID.")?;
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
    let mut message = prompt::read(&app.identity.data_dir, &plan.message);
    for (path, _) in message.pictures {
        message
            .text
            .push_str(&format!("\nAttached image: {}", path.display()));
    }
    let body = before.note + &before.earlier.before(&message.text);
    let turn = &plan.turn;
    let now = time::now();
    let session = json!({
        "id": turn.session,
        "driver": GOOGLE,
        "providerInstanceId": turn.instance,
        "status": "ready",
        "cwd": turn.cwd,
        "model": plan.run["modelSelection"]["model"],
        "lastError": null,
        "capabilities": {},
        "startupPhase": if resumed { "resume" } else { "launch" },
        "createdAt": now,
        "updatedAt": now,
    });
    let mut events = runs::running(plan, native, Some(session), &json!({}));
    events.push(turn.record(&json!({})));
    events.extend(before.earlier.delivered(native, "inline", &turn.run_meta()));
    runs::store_running(app, plan, native, events).await?;
    if resumed {
        Ok(body)
    } else {
        let about = prompt::about_this_app("Google Antigravity");
        Ok(format!("{about}\n{computer}\n{body}"))
    }
}

struct ToolState {
    name: String,
    started: String,
    params: Value,
}

struct Active {
    turn: Turn,
    mode: Mode,
    model: String,
    writing: Option<(i64, Writing)>,
    wrote_any: bool,
    tools: HashMap<i64, ToolState>,
    last_usage: Value,
    turn_input: i64,
    turn_cached: i64,
    turn_output: i64,
    turn_thinking: i64,
    has_usage: bool,
}

impl Active {
    fn new(turn: Turn, mode: Mode, model: String) -> Self {
        Self {
            turn,
            mode,
            model,
            writing: None,
            wrote_any: false,
            tools: HashMap::new(),
            last_usage: Value::Null,
            turn_input: 0,
            turn_cached: 0,
            turn_output: 0,
            turn_thinking: 0,
            has_usage: false,
        }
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
        self.wrote_any = true;
        self.turn.reply(
            &writing.native,
            writing.text(),
            status,
            &writing.started,
            &json!({}),
        )
    }

    fn record_step_usage(&mut self, usage: &Value) -> Vec<Event> {
        let Some(counted) = counted_usage(usage, GEMINI_WINDOW) else {
            return Vec::new();
        };
        self.has_usage = true;
        self.turn_input += counted.input_total;
        self.turn_cached += counted.cached;
        self.turn_output += counted.output;
        self.turn_thinking += counted.thinking;
        self.last_usage = counted.token_usage.clone();
        vec![self.turn.record(&json!({
            "tokenUsage": counted.token_usage,
            "model": self.model,
        }))]
    }

    fn handle_step(&mut self, step: &Value) -> Vec<Event> {
        let index = step["step_index"].as_i64().unwrap_or(0);
        let state = text(step, "state");
        match text(step, "step_type") {
            "agent_response" => {
                let mut events = Vec::new();
                if self
                    .writing
                    .as_ref()
                    .is_some_and(|(current, _)| *current != index)
                {
                    events.extend(self.close_writing("completed"));
                }
                let delta = text(step, "text_delta");
                if !delta.is_empty() {
                    let created = self.writing.is_none();
                    let (_, writing) = self.writing.get_or_insert_with(|| {
                        let native = format!("{}:step:{index}", self.turn.native);
                        (index, Writing::new(native, self.mode))
                    });
                    if created {
                        events.push(self.turn.place(&writing.native));
                    }
                    let (native, started) = (writing.native.clone(), writing.started.clone());
                    if let Some(shown) = writing.add(delta) {
                        events.extend(self.turn.reply(
                            &native,
                            shown,
                            "running",
                            &started,
                            &json!({}),
                        ));
                    }
                }
                if state == "DONE" {
                    events.extend(self.close_writing("completed"));
                    if step["usage"].is_object() {
                        events.extend(self.record_step_usage(&step["usage"]));
                    }
                }
                events
            }
            "tool" => {
                let mut events = self.close_writing("completed");
                let info = &step["tool_info"];
                let name = text(step, "tool_name");
                let name = if name.is_empty() {
                    text(info, "name")
                } else {
                    name
                };
                if name.is_empty() {
                    return events;
                }
                let params = info
                    .get("parameters")
                    .filter(|value| value.is_object())
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let first = !self.tools.contains_key(&index);
                let tool = self.tools.entry(index).or_insert_with(|| ToolState {
                    name: name.to_owned(),
                    started: time::now(),
                    params: params.clone(),
                });
                if !params.as_object().is_none_or(serde_json::Map::is_empty) {
                    tool.params = params;
                }
                let status = match state {
                    "DONE" => "completed",
                    "ERROR" => "failed",
                    _ => "running",
                };
                let finished = status != "running";
                let output = finished.then(|| tool_output(info));
                let (kind, title, fields) =
                    tool_fields(&tool.name, &tool.params, output.as_deref());
                let native = format!("{}:tool:{index}", self.turn.native);
                let mut shown = self.turn.tool(&Item {
                    native: &native,
                    reference: None,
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
                    self.tools.remove(&index);
                }
                events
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
        let mut events = self.close_writing(part);
        for (index, tool) in std::mem::take(&mut self.tools) {
            let native = format!("{}:tool:{index}", self.turn.native);
            let (kind, title, fields) = tool_fields(&tool.name, &tool.params, None);
            events.extend(self.turn.tool(&Item {
                native: &native,
                reference: None,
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
                "inputTokens": self.turn_input,
                "cachedInputTokens": self.turn_cached,
                "outputTokens": self.turn_output,
                "reasoningOutputTokens": self.turn_thinking,
                "models": [self.model],
            });
            if self.last_usage.is_object() {
                turn_fields["tokenUsage"] = self.last_usage.clone();
                conversation["contextUsage"] = json!({
                    "usedTokens": self.last_usage["usedTokens"],
                    "maxTokens": self.last_usage["maxTokens"],
                });
            }
        }
        (events, turn_fields, conversation)
    }
}

async fn listen(app: &App, active: &mut Active, output: &mut Output) -> Result<(), Failure> {
    loop {
        let due = active.due();
        let next = tokio::select! {
            item = next_event(output) => item?,
            () = streaming::until(due) => {
                let events = active.flush();
                if !events.is_empty() {
                    store(app, &active.turn.thread, events).await?;
                }
                continue;
            }
        };
        let Some(value) = next else {
            return Err("Google closed the conversation unexpectedly. Check agy login.".into());
        };
        match text(&value, "event") {
            "step_update" => {
                let events = active.handle_step(&value["step_update"]);
                if !events.is_empty() {
                    store(app, &active.turn.thread, events).await?;
                }
            }
            "result" => {
                let result = &value["result"];
                if result["status"] != "SUCCESS" {
                    return Err(result["error"]
                        .as_str()
                        .unwrap_or("Google could not complete the turn.")
                        .to_owned()
                        .into());
                }
                if !active.wrote_any && active.writing.is_none() {
                    let response = text(result, "response");
                    if !response.is_empty() {
                        let native = format!("{}:reply", active.turn.native);
                        let events = active.turn.reply(
                            &native,
                            response,
                            "completed",
                            &time::now(),
                            &json!({}),
                        );
                        store(app, &active.turn.thread, events).await?;
                    }
                }
                if !active.has_usage && result["usage"].is_object() {
                    let events = active.record_step_usage(&result["usage"]);
                    if !events.is_empty() {
                        store(app, &active.turn.thread, events).await?;
                    }
                }
                return Ok(());
            }
            _ => {}
        }
    }
}

struct CountedUsage {
    input_total: i64,
    cached: i64,
    output: i64,
    thinking: i64,
    token_usage: Value,
}

fn counted_usage(usage: &Value, window: i64) -> Option<CountedUsage> {
    if !usage.is_object() {
        return None;
    }
    let count = |name: &str| usage[name].as_i64().unwrap_or(0).max(0);
    let uncached = count("input_tokens");
    let cached = count("cache_read_tokens");
    let input_total = uncached + cached;
    let output = count("output_tokens");
    let thinking = count("thinking_tokens");
    if input_total + output == 0 {
        return None;
    }
    let token_usage = json!({
        "usedTokens": input_total + output,
        "maxTokens": window,
        "inputTokens": input_total,
        "cachedInputTokens": cached,
        "outputTokens": output,
        "reasoningOutputTokens": thinking,
        "updatedAt": time::now(),
    });
    Some(CountedUsage {
        input_total,
        cached,
        output,
        thinking,
        token_usage,
    })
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

fn tool_output(info: &Value) -> String {
    if let Some(error) = info["error"]["message"].as_str().filter(|s| !s.is_empty()) {
        return error.to_owned();
    }
    match &info["output"] {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn tool_fields(name: &str, params: &Value, output: Option<&str>) -> (&'static str, Value, Value) {
    match name {
        "run_command" => {
            let command =
                first_text(params, &["CommandLine", "command", "cmd"]).unwrap_or_default();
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
                .unwrap_or(Value::Null);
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
        other => {
            let mut fields = json!({ "toolName": other, "input": params });
            if let Some(out) = output.filter(|s| !s.is_empty()) {
                fields["output"] = json!(out);
            }
            ("dynamic_tool", Value::Null, fields)
        }
    }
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
    fn counts_gemini_step_usage_including_cached_input() {
        let usage = json!({
            "input_tokens": 2310,
            "output_tokens": 14,
            "thinking_tokens": 4,
            "cache_read_tokens": 15501,
            "total_tokens": 2324
        });
        let counted = counted_usage(&usage, GEMINI_WINDOW).unwrap();
        assert_eq!(counted.input_total, 17811);
        assert_eq!(counted.cached, 15501);
        assert_eq!(counted.output, 14);
        assert_eq!(counted.thinking, 4);
        assert_eq!(counted.token_usage["usedTokens"], 17825);
        assert_eq!(counted.token_usage["maxTokens"], GEMINI_WINDOW);
    }

    #[test]
    fn maps_agy_tools_to_timeline_items() {
        let (kind, _, fields) = tool_fields(
            "run_command",
            &json!({ "CommandLine": "echo hi", "toolSummary": "Print hi" }),
            Some("hi\n"),
        );
        assert_eq!(kind, "command_execution");
        assert_eq!(fields["input"], "echo hi");
        assert_eq!(fields["description"], "Print hi");
        assert_eq!(fields["output"], "hi\n");

        let (kind, _, fields) = tool_fields(
            "replace_file_content",
            &json!({ "TargetFile": "src/main.rs" }),
            None,
        );
        assert_eq!(kind, "file_change");
        assert_eq!(fields["fileName"], "src/main.rs");
        assert_eq!(fields["operation"], "edit");

        let (kind, title, fields) =
            tool_fields("read_file", &json!({ "Path": "a.rs" }), Some("ok"));
        assert_eq!(kind, "dynamic_tool");
        assert_eq!(fields["toolName"], "Read");
        assert_eq!(title, "Read a.rs");
    }
}
