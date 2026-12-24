//! Claude, as the program `claude` with streaming JSON on its input and output. The original is
//! `ClaudeAdapter.ts`, which uses the Agent SDK for the same messages.

use super::events::{Event, Table, get};
use super::program::{self, Output, Program};
use super::runs::{self, End, Plan, text};
use super::turn::{Asked, Item, Turn, failure, merge, paragraphs};
use super::{ids, prompt, store};
use crate::App;
use crate::db::Failure;
use crate::extra::agent_tools::credentials::Credentials;
use crate::time;
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::{Mutex, watch};

const TOOLS_SERVER: &str = "t3-code";

/// What a program was started with. Another choice needs another program.
#[derive(Clone, PartialEq)]
struct Launch {
    program: PathBuf,
    model: String,
    effort: Option<String>,
    mode: &'static str,
    cwd: String,
    /// More for `--settings`, such as the fast mode.
    settings: Value,
    more: Vec<String>,
    home: Option<String>,
}

pub struct Session {
    program: Program,
    native: String,
    launch: Launch,
    credential: String,
    state: Mutex<State>,
    gone: AtomicBool,
    /// Counts the ends of turns, for whoever waits for one.
    ends: watch::Sender<u64>,
}

#[derive(Default)]
struct State {
    turn: Option<Active>,
    /// The turn before, which work that starts by itself goes on from.
    last: Option<Turn>,
    /// What the agent asked and still waits for, by our id.
    waiting: HashMap<String, Waiting>,
    /// Set until the program says its first word, while it opens an earlier conversation.
    reopening: Option<Box<Plan>>,
    heard: bool,
    stopping: bool,
    session: Value,
}

struct Active {
    turn: Turn,
    mode: Mode,
    message: String,
    /// Messages that came piece by piece, so the whole ones add nothing new.
    streamed: HashSet<String>,
    blocks: HashMap<i64, Block>,
    counts: HashMap<String, usize>,
    tools: HashMap<String, Tool>,
    model: Option<String>,
    usage: Value,
    last_message: Option<String>,
    said: Vec<String>,
    limited: bool,
    todo: Option<Value>,
}

/// How a reply shows while it is written (`responseStreamingMode`).
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Whole,
    Paragraphs,
}

impl Mode {
    pub fn of(app: &App) -> Self {
        match app.settings.get()["responseStreamingMode"].as_str() {
            Some("turn") => Mode::Whole,
            _ => Mode::Paragraphs,
        }
    }
}

/// Text that arrives in pieces.
pub struct Writing {
    pub native: String,
    pub text: String,
    pub started: String,
    shown: usize,
}

impl Writing {
    pub fn new(native: String) -> Self {
        Writing {
            native,
            text: String::new(),
            started: time::now(),
            shown: 0,
        }
    }

    /// Adds a piece. Gives back how far the text can be shown when that is further than before.
    pub fn add(&mut self, piece: &str, mode: Mode) -> Option<&str> {
        self.text.push_str(piece);
        let end = match mode {
            Mode::Whole => 0,
            Mode::Paragraphs if piece.contains(['\n', ' ', '\t', '.', ')']) => {
                paragraphs(&self.text)
            }
            Mode::Paragraphs => return None,
        };
        if end <= self.shown {
            return None;
        }
        self.shown = end;
        Some(&self.text[..end])
    }
}

enum Block {
    Text(Writing),
    Thought(Writing),
    Tool { id: String, input: String },
}

struct Tool {
    name: String,
    input: Value,
    started: String,
}

struct Waiting {
    /// The id of the control request that has to be answered.
    control: String,
    tool: String,
    tool_use: String,
    input: Value,
    suggestions: Value,
}

fn option<'a>(plan: &'a Plan, name: &str) -> Option<&'a Value> {
    plan.run["modelSelection"]["options"]
        .as_array()?
        .iter()
        .find(|option| option["id"] == name)
        .map(|option| &option["value"])
}

/// The settings of an account, such as where its program is.
pub fn account(app: &App, instance: &str, driver: &str) -> Value {
    let settings = app.settings.get();
    let own = &settings["providerInstances"][instance]["config"];
    if own.is_object() {
        own.clone()
    } else {
        settings["providers"][driver].clone()
    }
}

fn launch(app: &App, plan: &Plan) -> Result<Launch, Failure> {
    let account = account(app, &plan.turn.instance, "claudeAgent");
    let of = |name: &str| {
        account[name]
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty())
    };
    let name = of("binaryPath").unwrap_or("claude");
    let program = program::find(name).ok_or_else(|| {
        format!("Claude Code was not found ({name}). Install it, or set its path in Settings.")
    })?;
    let mode = match (
        text(&plan.thread, "interactionMode"),
        text(&plan.thread, "runtimeMode"),
    ) {
        ("plan", _) => "plan",
        (_, "approval-required") => "default",
        (_, "auto-accept-edits") => "acceptEdits",
        (_, "auto") => "auto",
        _ => "bypassPermissions",
    };
    let mut settings = json!({ "showThinkingSummaries": true });
    for name in ["fastMode", "ultracode"] {
        if option(plan, name).is_some_and(|value| *value == true) {
            settings[name] = json!(true);
        }
    }
    if let Some(window) = of("autoCompactWindow").and_then(|window| window.parse::<i64>().ok()) {
        settings["autoCompactWindow"] = json!(window);
    }
    // "ultrathink" is a word in the message, not a level.
    let effort = option(plan, "effort")
        .and_then(Value::as_str)
        .filter(|effort| *effort != "ultrathink")
        .unwrap_or("medium");
    let more = of("launchArgs")
        .map(shell_words::split)
        .transpose()?
        .unwrap_or_default();
    Ok(Launch {
        program,
        model: text(&plan.run["modelSelection"], "model").to_owned(),
        effort: Some(effort.to_owned()),
        mode,
        cwd: plan.turn.cwd.clone(),
        settings,
        more,
        home: of("homePath").map(str::to_owned),
    })
}

/// Variables of a Claude that started this server, which would confuse the one started here.
fn is_of_another_session(name: &str) -> bool {
    matches!(
        name,
        "CLAUDECODE"
            | "CLAUDE_CODE_ENTRYPOINT"
            | "CLAUDE_CODE_SESSION_ID"
            | "CLAUDE_CODE_CHILD_SESSION"
            | "CLAUDE_CODE_MESSAGING_SOCKET"
            | "CLAUDE_CODE_MESSAGING_TOKEN"
            | "CLAUDE_EFFORT"
            | "CLAUDE_CODE_EFFORT_LEVEL"
            | "CLAUDE_PID"
    )
}

fn start(
    app: &App,
    launch: &Launch,
    thread: &str,
    identity: &str,
) -> Result<(Program, Output), Failure> {
    let mut command = program::command(&launch.program);
    for name in std::env::vars_os().filter_map(|(name, _)| name.into_string().ok()) {
        if is_of_another_session(&name) {
            command.env_remove(name);
        }
    }
    command
        .current_dir(&launch.cwd)
        .env("T3CODE_THREAD_ID", thread)
        .env("CLAUDE_CODE_TASK_LIST_ID", thread)
        .args([
            "--output-format",
            "stream-json",
            "--verbose",
            "--input-format",
            "stream-json",
        ])
        .args(["--thinking=adaptive", "--thinking-display=summarized"])
        .arg(format!("--model={}", launch.model))
        .arg("--permission-prompt-tool=stdio")
        .arg(identity)
        .arg(format!("--allowedTools=mcp__{TOOLS_SERVER}__*"))
        .args([
            "--tools=default",
            &format!("--permission-mode={}", launch.mode),
        ])
        .arg("--include-partial-messages")
        .arg(format!("--add-dir={}", launch.cwd))
        .arg(format!(
            "--add-dir={}",
            app.identity.data_dir.join("attachments").display()
        ))
        .args(["--settings", &launch.settings.to_string()]);
    if let Some(home) = &launch.home {
        command.env("CLAUDE_CONFIG_DIR", home);
    }
    if let Some(effort) = &launch.effort {
        command.arg(format!("--effort={effort}"));
    }
    if launch.mode == "bypassPermissions" {
        command.arg("--allow-dangerously-skip-permissions");
    }
    command.args(&launch.more);
    Program::start(command)
}

fn control(request: Value) -> Value {
    json!({ "type": "control_request", "request_id": time::uuid(), "request": request })
}

fn session_record(plan: &Plan, launch: &Launch, reopening: bool) -> Value {
    let now = time::now();
    json!({
        "id": plan.turn.session, "driver": "claudeAgent", "providerInstanceId": plan.turn.instance,
        "status": "ready", "cwd": launch.cwd, "model": launch.model, "lastError": null,
        "capabilities": super::providers::capabilities("claudeAgent"),
        "startupPhase": if reopening { "resume" } else { "launch" },
        "createdAt": now, "updatedAt": now,
    })
}

/// Starts a turn, with the program that already runs when that fits.
pub async fn begin(
    app: &App,
    plan: &Plan,
    known: Option<Arc<Session>>,
) -> Result<Arc<Session>, Failure> {
    let launch = launch(app, plan)?;
    if let Some(known) = known {
        let fits = known.launch == launch && plan.native_thread() == Some(&known.native);
        if fits && !known.gone.load(Ordering::Acquire) && known.state.lock().await.turn.is_none() {
            known.turn(app, plan, None).await?;
            return Ok(known);
        }
        known.close().await;
    }
    let resume = plan
        .native_thread()
        .filter(|_| plan.earlier_turns)
        .map(str::to_owned);
    open(app, plan, launch, resume).await
}

async fn open(
    app: &App,
    plan: &Plan,
    launch: Launch,
    resume: Option<String>,
) -> Result<Arc<Session>, Failure> {
    let thread = plan.turn.thread.clone();
    let native = resume.clone().unwrap_or_else(time::uuid);
    let identity = if resume.is_some() {
        format!("--resume={native}")
    } else {
        format!("--session-id={native}")
    };
    let (program, output) = start(app, &launch, &thread, &identity)?;
    let issued = app
        .shared::<Credentials>()
        .issue(&thread, &plan.turn.instance, false, false);
    let (project, cwd, scratch) = (
        text(&plan.thread, "projectId").to_owned(),
        launch.cwd.clone(),
        app.identity.scratch.to_string(),
    );
    let computer = app
        .db
        .read(move |tx| prompt::whole_computer(tx, &scratch, &project, &cwd))
        .await?;
    let about = prompt::about_this_app("Claude Code");
    program.send(&control(json!({
        "subtype": "initialize",
        "appendSystemPrompt": format!("{about}\n\n{computer}").trim_end(),
        "title": plan.thread["title"],
    })));
    program.send(&control(json!({
        "subtype": "mcp_set_servers",
        "servers": { TOOLS_SERVER: {
            "type": "http",
            "url": format!("http://127.0.0.1:{}/mcp", app.identity.port),
            "headers": { "Authorization": issued.authorization },
        }},
    })));
    let record = session_record(plan, &launch, resume.is_some());
    let session = Arc::new(Session {
        program,
        native,
        launch,
        credential: issued.session_id,
        state: Mutex::new(State {
            reopening: resume.is_some().then(|| Box::new(plan.clone())),
            session: record.clone(),
            ..State::default()
        }),
        gone: AtomicBool::new(false),
        ends: watch::Sender::new(0),
    });
    tokio::spawn(session.clone().listen(app.clone(), output));
    session.turn(app, plan, Some(record)).await?;
    Ok(session)
}

impl Session {
    async fn turn(&self, app: &App, plan: &Plan, record: Option<Value>) -> Result<(), Failure> {
        app.shared::<Credentials>().touch(&plan.turn.thread);
        let mut message = prompt::read(&app.identity.data_dir, &plan.message);
        if option(plan, "effort").is_some_and(|effort| effort == "ultrathink") {
            message.text = format!("Ultrathink:\n{}", message.text);
        }
        // Nobody told this conversation what was said before, so it is told now.
        if plan.turn.run_ordinal > 1 && plan.native_thread() != Some(&self.native) {
            let (thread, ordinal) = (plan.turn.thread.clone(), plan.turn.run_ordinal);
            let earlier = app
                .db
                .read(move |tx| prompt::earlier(tx, &thread, ordinal))
                .await?;
            message.text = earlier + &message.text;
        }
        let content = message.for_claude().await;
        let mut state = self.state.lock().await;
        let title = json!({ "nativeMetadata": { "title": plan.thread["title"] } });
        let mut events = runs::running(plan, &self.native, record, &title);
        events.push(plan.turn.record(&json!({})));
        runs::store_running(app, plan, &self.native, events).await?;
        state.turn = Some(Active::new(plan.turn.clone(), Mode::of(app)));
        state.stopping = false;
        if !self.program.send(&user_message(&content)) {
            return Err("Claude Code ended before it got the message.".into());
        }
        Ok(())
    }

    /// Boxed, because it can open a program again, which listens in its turn.
    fn listen(self: Arc<Self>, app: App, output: Output) -> BoxFuture<'static, ()> {
        Box::pin(self.follow(app, output))
    }

    async fn follow(self: Arc<Self>, app: App, mut output: Output) {
        loop {
            let line = match output.next_line().await {
                Ok(Some(line)) => line,
                Ok(None) | Err(_) => break,
            };
            // Anything else is not for us, such as a warning of a launcher.
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if let Err(error) = self.hear(&app, message).await {
                eprintln!("a message of Claude could not be stored: {error}");
            }
        }
        self.gone.store(true, Ordering::Release);
        if let Err(error) = self.ended(&app).await {
            eprintln!("the end of Claude could not be stored: {error}");
        }
        app.shared::<Credentials>().revoke_session(&self.credential);
        self.ends.send_modify(|count| *count += 1);
    }

    /// The program is gone. A turn it had open failed, unless a person stopped it.
    async fn ended(self: &Arc<Self>, app: &App) -> Result<(), Failure> {
        let code = self.program.exit_code().await;
        let mut state = self.state.lock().await;
        if !state.heard
            && !state.stopping
            && let (Some(plan), Some(active)) = (state.reopening.take(), state.turn.take())
        {
            drop(state);
            return self.start_over(app, *plan, active.turn).await;
        }
        let Some(active) = state.turn.take() else {
            return Ok(());
        };
        let (status, why) = if state.stopping {
            ("interrupted", None)
        } else if state.heard {
            let how = code.map_or(
                "Claude Code process ended unexpectedly.".to_owned(),
                |code| format!("Claude Code process exited with code {code}."),
            );
            let kind = if code == Some(0) {
                "process_exited"
            } else {
                "process_exited_nonzero"
            };
            ("failed", Some(failure("transport_error", Some(kind), &how)))
        } else {
            let complaint = self.program.complaint();
            let last = complaint
                .lines()
                .rev()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("no reason given");
            (
                "failed",
                Some(failure(
                    "provider_error",
                    None,
                    &format!("Claude Code exited before it started: {last}"),
                )),
            )
        };
        self.finish(
            app,
            &mut state,
            active,
            status,
            why,
            &json!({ "usageStatus": "unavailable" }),
        )
        .await
    }

    /// Claude no longer has the conversation it should go on with, so it gets a new one that
    /// starts with what was said.
    async fn start_over(
        self: &Arc<Self>,
        app: &App,
        plan: Plan,
        turn: Turn,
    ) -> Result<(), Failure> {
        let slot = app.shared::<super::Core>().slot(&plan.turn.thread);
        let mut agent = slot.lock().await;
        let id = turn.run.clone();
        let run = app.db.read(move |tx| get(tx, Table::Runs, &id)).await?;
        let Some(run) = run.filter(runs::is_active) else {
            return Ok(());
        };
        let mut plan = Plan { run, turn, ..plan };
        plan.provider_thread["nativeThreadRef"] = Value::Null;
        match Box::pin(open(app, &plan, self.launch.clone(), None)).await {
            Ok(session) => {
                *agent = Some(super::Agent::Claude(session));
                Ok(())
            }
            Err(error) => {
                let why = failure("provider_error", None, &error.to_string());
                let end = End {
                    status: "failed",
                    failure: Some(why),
                    turn: json!({}),
                    conversation: json!({}),
                };
                runs::finish(app, &plan.turn, end, Vec::new()).await
            }
        }
    }

    async fn finish(
        &self,
        app: &App,
        state: &mut State,
        active: Active,
        status: &'static str,
        failure: Option<Value>,
        usage: &Value,
    ) -> Result<(), Failure> {
        let mut events = Vec::new();
        for (_, block) in active.blocks {
            let part = if status == "completed" {
                "completed"
            } else {
                "interrupted"
            };
            match block {
                Block::Text(writing) if !writing.text.is_empty() => {
                    events.extend(active.turn.reply(
                        &writing.native,
                        &writing.text,
                        part,
                        &writing.started,
                        &json!({}),
                    ));
                }
                Block::Thought(writing) if !writing.text.trim().is_empty() => {
                    events.push(thought(&active.turn, &writing, part));
                }
                _ => {}
            }
        }
        let mut spent =
            json!({ "usageScope": "main_agent", "usageStatus": "complete", "hasSubagents": false });
        merge(&mut spent, usage);
        if let Some(model) = &active.model {
            spent["models"] = json!([model]);
        }
        let native = active
            .last_message
            .unwrap_or_else(|| active.turn.native.clone());
        let mut fields = json!({
            "turnTokenUsage": spent,
            "nativeTurnRef": { "driver": "claudeAgent", "nativeId": native, "strength": "weak" },
        });
        if let Some(model) = &active.model {
            fields["model"] = json!(model);
        }
        let mut conversation = json!({});
        if !active.usage.is_null() {
            conversation["contextUsage"] = json!({
                "usedTokens": active.usage["usedTokens"], "maxTokens": active.usage["maxTokens"],
            });
        }
        state.waiting.clear();
        state.last = Some(active.turn.clone());
        let end = End {
            status,
            failure,
            turn: fields,
            conversation,
        };
        runs::finish(app, &active.turn, end, events).await?;
        self.ends.send_modify(|count| *count += 1);
        Ok(())
    }

    async fn hear(self: &Arc<Self>, app: &App, message: Value) -> Result<(), Failure> {
        let mut state = self.state.lock().await;
        match text(&message, "type") {
            "control_request" => return self.asked(app, &mut state, &message).await,
            "control_cancel_request" => {
                let control = text(&message, "request_id");
                state
                    .waiting
                    .retain(|_, waiting| waiting.control != control);
                return Ok(());
            }
            "control_response" | "keep_alive" => return Ok(()),
            _ => {}
        }
        // An error about the conversation itself, before any work: it is handled when the program ends.
        if message["type"] == "result"
            && state.reopening.is_some()
            && !state.heard
            && message.to_string().contains("No conversation found")
        {
            return Ok(());
        }
        if !state.heard {
            state.heard = true;
            state.reopening = None;
            if let Some(session) = state.session.as_object_mut() {
                session.remove("startupPhase");
                session.insert("updatedAt".into(), json!(time::now()));
            }
            if let Some(active) = &state.turn {
                let meta =
                    json!({ "driver": "claudeAgent", "providerInstanceId": active.turn.instance });
                let event = Event::new("provider-session.updated", state.session.clone(), meta);
                store(app, &active.turn.thread, vec![event]).await?;
            }
        }
        // What a helper agent does belongs to the call that started it.
        if !message["parent_tool_use_id"].is_null() {
            return Ok(());
        }
        let speaks = message["type"] == "assistant"
            || (message["type"] == "stream_event" && message["event"]["type"] == "message_start");
        if state.turn.is_none() {
            let Some(last) = state.last.clone().filter(|_| speaks && !state.stopping) else {
                return Ok(());
            };
            let turn = runs::wake(app, &last).await?;
            state.turn = Some(Active::new(turn, Mode::of(app)));
        }
        if message["type"] == "result" {
            return match state.turn.take() {
                Some(active) => self.result(app, &mut state, active, &message).await,
                None => Ok(()),
            };
        }
        let Some(active) = state.turn.as_mut() else {
            return Ok(());
        };
        let events = match text(&message, "type") {
            "stream_event" => active.piece(&message["event"]),
            "assistant" => active.whole(&message),
            "user" => active.results(&message),
            "system" if message["subtype"] == "compact_boundary" => active.compacted(),
            "rate_limit_event" => {
                active.limited |= message["rate_limit_info"]["status"] == "rejected";
                Vec::new()
            }
            _ => Vec::new(),
        };
        let thread = active.turn.thread.clone();
        store(app, &thread, events).await
    }

    async fn result(
        &self,
        app: &App,
        state: &mut State,
        active: Active,
        message: &Value,
    ) -> Result<(), Failure> {
        let usage = &message["usage"];
        let count = |name: &str| usage[name].as_i64().unwrap_or(0);
        let (cached, created) = (
            count("cache_read_input_tokens"),
            count("cache_creation_input_tokens"),
        );
        let said = message["result"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_owned();
        let api_error =
            message["terminal_reason"] == "api_error" || message["api_error_status"].is_number();
        let limited = active.limited || message["api_error_status"] == 429;
        let (status, why) = if state.stopping {
            ("interrupted", None)
        } else if limited {
            let why = "Claude usage limit reached. Send the message again once the limit resets.";
            (
                "failed",
                Some(failure("usage_limit", Some("sdk_result_error"), why)),
            )
        } else if text(message, "subtype") != "success" {
            let errors: Vec<_> = message["errors"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let why = if errors.is_empty() {
                "Claude Code stopped with an error.".to_owned()
            } else {
                errors.join("\n")
            };
            (
                "failed",
                Some(failure(
                    "provider_error",
                    Some(text(message, "subtype")),
                    &why,
                )),
            )
        } else if message["is_error"] == true && (api_error || !active.said.contains(&said)) {
            let short: String = said.chars().take(500).collect();
            let code = message["terminal_reason"]
                .as_str()
                .unwrap_or("sdk_result_error");
            (
                "failed",
                Some(failure("provider_error", Some(code), &short)),
            )
        } else {
            ("completed", None)
        };
        let spent = json!({
            "inputTokens": count("input_tokens") + cached + created,
            "cachedInputTokens": cached,
            "cacheCreationTokens": created,
            "outputTokens": count("output_tokens"),
            "usageStatus": if status == "completed" { "complete" } else { "partial" },
        });
        self.finish(app, state, active, status, why, &spent).await
    }

    fn reply(&self, control: &str, answer: &Value) {
        self.program.send(&json!({
            "type": "control_response",
            "response": { "subtype": "success", "request_id": control, "response": answer },
        }));
    }

    async fn asked(&self, app: &App, state: &mut State, message: &Value) -> Result<(), Failure> {
        let (control, request) = (text(message, "request_id"), &message["request"]);
        if request["subtype"] != "can_use_tool" {
            if request["subtype"] == "hook_callback" {
                self.reply(control, &json!({}));
            } else {
                self.program.send(&json!({
                    "type": "control_response",
                    "response": { "subtype": "error", "request_id": control, "error": "This server does not support it." },
                }));
            }
            return Ok(());
        }
        let (tool, input, tool_use) = (
            text(request, "tool_name"),
            &request["input"],
            text(request, "tool_use_id"),
        );
        let deny = |why: &str| json!({ "behavior": "deny", "message": why, "toolUseID": tool_use });
        let Some(active) = state.turn.as_mut() else {
            self.reply(control, &deny("No active turn for this tool request."));
            return Ok(());
        };
        let turn = active.turn.clone();
        let mut events = active.start_tool(tool_use, tool, input);
        let asked = match tool {
            "ExitPlanMode" => {
                if let Some(plan) = input["plan"]
                    .as_str()
                    .filter(|plan| !plan.trim().is_empty())
                {
                    events.extend(turn.proposal(tool_use, plan, &time::now()));
                }
                store(app, &turn.thread, events).await?;
                self.reply(control, &deny("The client captured your proposed plan. Stop here and wait for the user's feedback or implementation request in a later turn."));
                return Ok(());
            }
            "AskUserQuestion" => Asked::new(
                &turn,
                tool_use,
                "user_input",
                json!({ "questions": questions(input) }),
            ),
            _ if self.launch.mode == "bypassPermissions" => {
                store(app, &turn.thread, events).await?;
                self.reply(
                    control,
                    &json!({ "behavior": "allow", "updatedInput": input, "toolUseID": tool_use }),
                );
                return Ok(());
            }
            _ => {
                let first = [
                    &input["command"],
                    &request["title"],
                    &request["description"],
                    &request["decision_reason"],
                ];
                let words = first
                    .into_iter()
                    .filter_map(Value::as_str)
                    .find(|text| !text.trim().is_empty());
                let words = words.map_or_else(|| summary(tool, input), str::to_owned);
                Asked::new(
                    &turn,
                    tool_use,
                    request_kind(tool),
                    json!({ "prompt": words }),
                )
            }
        };
        let can = if asked.kind == "user_input" {
            json!({})
        } else {
            json!({ "supportsFeedback": true })
        };
        events.extend(turn.request(&asked, &can));
        state.waiting.insert(
            asked.id,
            Waiting {
                control: control.to_owned(),
                tool: tool.to_owned(),
                tool_use: tool_use.to_owned(),
                input: input.clone(),
                suggestions: request["permission_suggestions"].clone(),
            },
        );
        store(app, &turn.thread, events).await
    }

    pub async fn answer(&self, request: &str, answer: &Value) -> bool {
        let Some(waiting) = self.state.lock().await.waiting.remove(request) else {
            return false;
        };
        let control = waiting.control.clone();
        self.reply(&control, &waiting.decide(answer));
        true
    }

    /// Claude reads it at the next step of the turn, or right after it.
    pub async fn steer(&self, app: &App, message: &Value) -> Result<bool, Failure> {
        let content = prompt::read(&app.identity.data_dir, message)
            .for_claude()
            .await;
        let state = self.state.lock().await;
        if state.turn.is_none() || state.stopping || self.gone.load(Ordering::Acquire) {
            return Ok(false);
        }
        Ok(self.program.send(&user_message(&content)))
    }

    /// Stops the turn. The program ends as well, with whatever it left running, and the next
    /// message opens the conversation again.
    pub async fn stop(&self, _app: &App) {
        let mut ends = self.ends.subscribe();
        ends.borrow_and_update();
        let open = {
            let mut state = self.state.lock().await;
            state.stopping = true;
            state.waiting.clear();
            state.turn.is_some()
        };
        if open
            && self
                .program
                .send(&control(json!({ "subtype": "interrupt" })))
        {
            let _ = tokio::time::timeout(Duration::from_secs(4), ends.changed()).await;
        }
        self.end().await;
    }

    pub async fn close(&self) {
        self.state.lock().await.stopping = true;
        self.end().await;
    }

    async fn end(&self) {
        self.program.kill().await;
        // The records are closed by `listen`, which sees the end of the output.
        let mut ends = self.ends.subscribe();
        if !self.gone.load(Ordering::Acquire) {
            let _ = tokio::time::timeout(Duration::from_secs(5), ends.changed()).await;
        }
    }
}

impl Waiting {
    fn decide(self, answer: &Value) -> Value {
        if self.tool == "AskUserQuestion" {
            let answers: serde_json::Map<String, Value> = answer["answers"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(question, answer)| {
                    let said = match answer {
                        Value::Array(all) => json!(
                            all.iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                        other => other.clone(),
                    };
                    (question.clone(), said)
                })
                .collect();
            return json!({
                "behavior": "allow",
                "updatedInput": { "questions": self.input["questions"], "answers": answers },
                "toolUseID": self.tool_use,
            });
        }
        let decision = text(answer, "decision");
        if !matches!(decision, "accept" | "acceptForSession" | "acceptAlways") {
            let feedback = answer["feedback"].as_str().unwrap_or_default().trim();
            let why = match (feedback, decision) {
                ("", "cancel") => "User cancelled tool execution.".to_owned(),
                ("", _) => "User declined tool execution.".to_owned(),
                (feedback, _) => format!("The user declined this tool call and said:\n{feedback}"),
            };
            let mut out = json!({
                "behavior": "deny", "message": why, "toolUseID": self.tool_use,
                "decisionClassification": "user_reject",
            });
            if decision == "cancel" {
                out["interrupt"] = json!(true);
            }
            return out;
        }
        let mut out = json!({
            "behavior": "allow", "updatedInput": self.input, "toolUseID": self.tool_use,
            "decisionClassification": "user_temporary",
        });
        if decision != "accept" {
            let mut updates = self.suggestions.as_array().cloned().unwrap_or_default();
            if updates.is_empty() {
                updates.push(json!({ "type": "addRules", "rules": [{ "toolName": self.tool }], "behavior": "allow" }));
            }
            for update in &mut updates {
                update["destination"] = json!("session");
            }
            out["decisionClassification"] = json!("user_permanent");
            out["updatedPermissions"] = json!(updates);
        }
        out
    }
}

fn user_message(content: &Value) -> Value {
    json!({
        "type": "user", "message": { "role": "user", "content": content },
        "parent_tool_use_id": null, "uuid": time::uuid(),
    })
}

fn questions(input: &Value) -> Vec<Value> {
    let trimmed = |value: &Value| value.as_str().unwrap_or_default().trim().to_owned();
    input["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(index, asked)| {
            let question = trimmed(&asked["question"]);
            if question.is_empty() {
                return None;
            }
            let options: Vec<Value> = asked["options"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|option| {
                    let label = trimmed(&option["label"]);
                    let about = trimmed(&option["description"]);
                    let mut out = json!({ "label": label, "description": if about.is_empty() { &label } else { &about } });
                    if option["preview"].is_string() {
                        out["preview"] = option["preview"].clone();
                    }
                    (!label.is_empty()).then_some(out)
                })
                .collect();
            let header = trimmed(&asked["header"]);
            Some(json!({
                "id": question,
                "header": if header.is_empty() { format!("Question {}", index + 1) } else { header },
                "question": question,
                "options": options,
                "multiSelect": asked["multiSelect"] == true,
            }))
        })
        .collect()
}

fn request_kind(tool: &str) -> &'static str {
    match tool {
        "Read" | "Glob" | "Grep" | "LS" => "file-read",
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => "file-change",
        _ => "command",
    }
}

fn first_text<'a>(input: &'a Value, names: &[&str]) -> Option<&'a str> {
    names
        .iter()
        .find_map(|name| input[name].as_str())
        .filter(|text| !text.is_empty())
}

fn summary(tool: &str, input: &Value) -> String {
    let said = first_text(
        input,
        &[
            "command",
            "cmd",
            "script",
            "file_path",
            "path",
            "filename",
            "fileName",
        ],
    )
    .map_or_else(|| input.to_string(), str::to_owned);
    format!("{tool}: {}", said.chars().take(400).collect::<String>())
}

fn thought(turn: &Turn, writing: &Writing, status: &str) -> Event {
    let item = Item {
        native: &writing.native,
        reference: None,
        node: &turn.node,
        kind: "reasoning",
        status,
        started: &writing.started,
        title: json!("Thinking"),
        fields: json!({ "text": writing.text, "streaming": false }),
    };
    turn.item(&ids::item("turn-item", turn.driver, &writing.native), &item)
}

/// Models with a small context window; the others have a million tokens.
fn window(model: &str) -> i64 {
    if model.contains("haiku") {
        200_000
    } else {
        1_000_000
    }
}

impl Active {
    fn new(turn: Turn, mode: Mode) -> Self {
        Active {
            turn,
            mode,
            message: String::new(),
            streamed: HashSet::new(),
            blocks: HashMap::new(),
            counts: HashMap::new(),
            tools: HashMap::new(),
            model: None,
            usage: Value::Null,
            last_message: None,
            said: Vec::new(),
            limited: false,
            todo: None,
        }
    }

    /// One piece of a message that is being written.
    fn piece(&mut self, event: &Value) -> Vec<Event> {
        let index = event["index"].as_i64().unwrap_or(0);
        match text(event, "type") {
            "message_start" => {
                let message = &event["message"];
                self.message = text(message, "id").to_owned();
                self.streamed.insert(self.message.clone());
                self.model = message["model"].as_str().map(str::to_owned);
                self.blocks.clear();
                self.counts.clear();
                self.counted(&message["usage"])
            }
            "content_block_start" => {
                let block = &event["content_block"];
                // Each kind has its own numbers, as in the original.
                let kind = text(block, "type").to_owned();
                let place = self.counts.entry(kind.clone()).or_default();
                let native = format!("{}:{kind}:{place}", self.message);
                *place += 1;
                let (block, events) = match text(block, "type") {
                    "text" => {
                        let place = self.turn.place(&native);
                        (Block::Text(Writing::new(native)), vec![place])
                    }
                    "thinking" => (Block::Thought(Writing::new(native)), Vec::new()),
                    "tool_use" => {
                        let (id, name) =
                            (text(block, "id").to_owned(), text(block, "name").to_owned());
                        let events = if name == "TodoWrite" || name == "ExitPlanMode" {
                            Vec::new()
                        } else {
                            self.start_tool(&id, &name, &json!({}))
                        };
                        (
                            Block::Tool {
                                id,
                                input: String::new(),
                            },
                            events,
                        )
                    }
                    _ => return Vec::new(),
                };
                self.blocks.insert(index, block);
                events
            }
            "content_block_delta" => {
                let delta = &event["delta"];
                let mode = self.mode;
                match self.blocks.get_mut(&index) {
                    Some(Block::Text(writing)) => {
                        let started = writing.started.clone();
                        let native = writing.native.clone();
                        match writing.add(text(delta, "text"), mode) {
                            Some(shown) => {
                                self.turn
                                    .reply(&native, shown, "running", &started, &json!({}))
                            }
                            None => Vec::new(),
                        }
                    }
                    Some(Block::Thought(writing)) => {
                        writing.text.push_str(text(delta, "thinking"));
                        Vec::new()
                    }
                    Some(Block::Tool { input, .. }) => {
                        input.push_str(text(delta, "partial_json"));
                        Vec::new()
                    }
                    None => Vec::new(),
                }
            }
            "content_block_stop" => match self.blocks.remove(&index) {
                Some(Block::Text(writing)) if !writing.text.is_empty() => {
                    self.said.push(writing.text.trim().to_owned());
                    self.turn.reply(
                        &writing.native,
                        &writing.text,
                        "completed",
                        &writing.started,
                        &json!({}),
                    )
                }
                Some(Block::Thought(writing)) if !writing.text.trim().is_empty() => {
                    vec![thought(&self.turn, &writing, "completed")]
                }
                Some(Block::Tool { id, input }) => {
                    let known = self.tools.get(&id).map(|tool| tool.name.clone());
                    match (known, serde_json::from_str(&input)) {
                        (Some(name), Ok(input)) => self.start_tool(&id, &name, &input),
                        _ => Vec::new(),
                    }
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    fn counted(&mut self, usage: &Value) -> Vec<Event> {
        if !usage.is_object() {
            return Vec::new();
        }
        let count = |name: &str| usage[name].as_i64().unwrap_or(0);
        let cached = count("cache_read_input_tokens");
        let input = count("input_tokens") + cached + count("cache_creation_input_tokens");
        let output = count("output_tokens");
        self.usage = json!({
            "usedTokens": input + output,
            "maxTokens": window(self.model.as_deref().unwrap_or_default()),
            "inputTokens": input,
            "cachedInputTokens": cached,
            "outputTokens": output,
            "reasoningOutputTokens": 0,
            "updatedAt": time::now(),
        });
        let mut fields = json!({ "tokenUsage": self.usage });
        if let Some(model) = &self.model {
            fields["model"] = json!(model);
        }
        vec![self.turn.record(&fields)]
    }

    /// A finished message. Its parts were seen before when it came piece by piece.
    fn whole(&mut self, message: &Value) -> Vec<Event> {
        let (body, uuid) = (&message["message"], text(message, "uuid"));
        let model = text(body, "model");
        let own_words = model == "<synthetic>";
        if !own_words && !model.is_empty() {
            self.model = Some(model.to_owned());
        }
        if !uuid.is_empty() {
            self.last_message = Some(uuid.to_owned());
        }
        self.limited |= message["error"] == "rate_limit";
        let id = text(body, "id");
        let streamed = self.streamed.contains(id);
        let blocks = body["content"].as_array().cloned().unwrap_or_default();
        let mut events = Vec::new();
        if !streamed && !own_words {
            events.extend(self.counted(&body["usage"]));
        }
        for (index, block) in blocks.iter().enumerate() {
            match text(block, "type") {
                "tool_use" => events.extend(self.start_tool(
                    text(block, "id"),
                    text(block, "name"),
                    &block["input"],
                )),
                "text" if !streamed && !text(block, "text").trim().is_empty() => {
                    let native = if index == 0 {
                        uuid.to_owned()
                    } else {
                        format!("{uuid}:{index}")
                    };
                    let said = text(block, "text");
                    self.said.push(said.trim().to_owned());
                    events.extend(self.turn.reply(
                        &native,
                        said,
                        "completed",
                        &time::now(),
                        &json!({}),
                    ));
                }
                "thinking" if !streamed && !text(block, "thinking").trim().is_empty() => {
                    let mut writing = Writing::new(format!("{uuid}:thinking:{index}"));
                    writing.text = text(block, "thinking").to_owned();
                    events.push(thought(&self.turn, &writing, "completed"));
                }
                _ => {}
            }
        }
        events
    }

    /// Shows a tool call, or what is new about one that shows already.
    fn start_tool(&mut self, id: &str, name: &str, input: &Value) -> Vec<Event> {
        if id.is_empty() {
            return Vec::new();
        }
        let known = self.tools.get(id);
        if known.is_some_and(|tool| {
            tool.input == *input || input.as_object().is_none_or(serde_json::Map::is_empty)
        }) {
            return Vec::new();
        }
        let started = known.map_or_else(time::now, |tool| tool.started.clone());
        let first = known.is_none();
        let mut events = Vec::new();
        if name == "TodoWrite" {
            events.extend(self.todo(id, input));
        }
        let tool = Tool {
            name: name.to_owned(),
            input: input.clone(),
            started,
        };
        let mut shown = self.tool_events(id, &tool, "running", None);
        if !first {
            // The step itself did not change.
            shown.remove(0);
        }
        events.extend(shown);
        self.tools.insert(id.to_owned(), tool);
        events
    }

    fn todo(&mut self, id: &str, input: &Value) -> Vec<Event> {
        let steps: Vec<_> = input["todos"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(index, todo)| {
                let text = todo["content"].as_str()?.trim();
                let status = match todo["status"].as_str() {
                    Some("completed") => "completed",
                    Some("in_progress") => "running",
                    _ => "pending",
                };
                Some((format!("todo-{index}"), text.to_owned(), status.to_owned()))
            })
            .collect();
        if steps.is_empty() {
            return Vec::new();
        }
        let mut events = Vec::new();
        if let Some(mut old) = self.todo.take() {
            old["status"] = json!("superseded");
            events.push(Event::new(
                "plan.updated",
                old.clone(),
                self.turn.meta(text(&old, "nodeId")),
            ));
        }
        let plan = self.turn.plan_id();
        let native = format!("todo_list:{id}");
        let new = self
            .turn
            .todo((&native, Some(id)), &plan, &time::now(), &steps, None);
        self.todo = new
            .iter()
            .find(|event| event.kind == "plan.updated")
            .map(|event| event.payload.clone());
        events.extend(new);
        events
    }

    fn tool_events(
        &self,
        id: &str,
        tool: &Tool,
        status: &str,
        output: Option<(&Value, &Value)>,
    ) -> Vec<Event> {
        let (kind, fields) = tool_fields(tool, status, output);
        self.turn.tool(&Item {
            native: id,
            reference: None,
            node: &ids::item("node", self.turn.driver, id),
            kind,
            status,
            started: &tool.started,
            title: Value::Null,
            fields,
        })
    }

    /// What tools gave back.
    fn results(&mut self, message: &Value) -> Vec<Event> {
        let blocks = message["message"]["content"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let mut events = Vec::new();
        for block in &blocks {
            if block["type"] != "tool_result" {
                continue;
            }
            let id = text(block, "tool_use_id");
            let Some(tool) = self.tools.get(id) else {
                continue;
            };
            let status = if block["is_error"] == true {
                "failed"
            } else {
                "completed"
            };
            events.extend(self.tool_events(
                id,
                tool,
                status,
                Some((&block["content"], &message["tool_use_result"])),
            ));
        }
        events
    }

    fn compacted(&self) -> Vec<Event> {
        let native = format!("compaction:{}", time::uuid());
        let now = time::now();
        let mut event = self.turn.item(
            &ids::item("turn-item", self.turn.driver, &native),
            &Item {
                native: &native,
                reference: None,
                node: &self.turn.node,
                kind: "compaction",
                status: "completed",
                started: &now,
                title: json!("Context compacted"),
                fields: json!({}),
            },
        );
        event.payload["nativeItemRef"] = Value::Null;
        vec![event]
    }
}

/// The text in a tool's answer, which is a text or a list of blocks.
fn content_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn exit_code(output: &str) -> Option<i64> {
    let rest = output
        .strip_prefix("Error: ")
        .unwrap_or(output)
        .strip_prefix("Exit code ")?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    rest[..digits].parse().ok()
}

/// How the timeline shows a tool: as a command, a change to a file, a search or something else.
fn tool_fields(
    tool: &Tool,
    status: &str,
    output: Option<(&Value, &Value)>,
) -> (&'static str, Value) {
    let input = &tool.input;
    let empty = input.as_object().is_none_or(serde_json::Map::is_empty);
    let (content, extra) = output.unwrap_or((&Value::Null, &Value::Null));
    let plain = content_text(content);
    match tool.name.as_str() {
        "Bash" | "PowerShell" => {
            let command = first_text(input, &["command", "cmd", "script"]).unwrap_or_default();
            let mut fields = json!({ "input": command });
            if let Some(about) = input["description"]
                .as_str()
                .filter(|about| !about.is_empty())
            {
                fields["description"] = json!(about);
            }
            let streams = [text(extra, "stdout"), text(extra, "stderr")];
            let mut said = if extra.is_object() {
                let kept: Vec<_> = streams
                    .into_iter()
                    .filter(|part| !part.trim().is_empty())
                    .collect();
                kept.join(if kept.first().is_some_and(|first| first.ends_with('\n')) {
                    ""
                } else {
                    "\n"
                })
            } else {
                extra.as_str().unwrap_or_default().to_owned()
            };
            if said.is_empty() {
                said = plain;
            }
            if !said.is_empty() {
                if status == "failed"
                    && let Some(code) = exit_code(&said)
                {
                    fields["exitCode"] = json!(code);
                }
                fields["output"] = json!(said);
            }
            ("command_execution", fields)
        }
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
            let name = first_text(
                input,
                &["file_path", "notebook_path", "path", "filename", "fileName"],
            );
            let mut fields = json!({
                "fileName": name.map_or_else(|| if empty { "file".to_owned() } else { format!("{} result", tool.name) }, str::to_owned),
            });
            if output.is_some() {
                let made = tool.name == "Write" && extra["type"] == "create";
                if tool.name != "Write" || extra["type"] == "update" {
                    fields["operation"] = json!("edit");
                } else if made {
                    fields["operation"] = json!("create");
                }
                let change = patch(extra).unwrap_or(plain);
                if !change.is_empty() {
                    fields["diffStr"] = json!(change);
                }
            }
            ("file_change", fields)
        }
        "WebSearch" | "WebFetch" => {
            let asked = first_text(input, &["query", "url"]);
            let mut fields = json!({});
            if let Some(asked) = asked {
                fields["patterns"] = json!([asked]);
            }
            let found: Vec<Value> = extra["results"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|result| result["content"].as_array())
                .flatten()
                .map(|page| json!({ "title": page["title"], "url": page["url"] }))
                .collect();
            if !found.is_empty() {
                fields["results"] = json!(found);
            } else if output.is_some() && (tool.name == "WebFetch" || status == "failed") {
                let said = extra["result"].as_str().unwrap_or(&plain);
                let short: String = said.chars().take(2000).collect();
                if !short.trim().is_empty() {
                    let mut page = json!({ "snippet": short });
                    if let Some(url) = input["url"].as_str() {
                        page["url"] = json!(url);
                    }
                    fields["results"] = json!([page]);
                }
            }
            ("web_search", fields)
        }
        name => {
            let mut fields = json!({ "toolName": name, "input": input });
            if output.is_some() {
                fields["output"] = if extra.is_null() {
                    content.clone()
                } else {
                    extra.clone()
                };
            }
            ("dynamic_tool", fields)
        }
    }
}

/// The change of a file as text that Git would show.
fn patch(extra: &Value) -> Option<String> {
    use std::fmt::Write;
    let file = extra["filePath"].as_str()?;
    let hunks = extra["structuredPatch"].as_array()?;
    let mut out = String::new();
    if hunks.is_empty() {
        if extra["type"] != "create" {
            return Some(String::new());
        }
        let content = extra["content"].as_str()?;
        let lines: Vec<_> = content.split_terminator('\n').collect();
        let _ = write!(
            out,
            "diff --git a/{file} b/{file}\nnew file mode 100644\n--- /dev/null\n+++ {file}\n@@ -0,0 +1,{} @@\n",
            lines.len()
        );
        for line in lines {
            let _ = writeln!(out, "+{line}");
        }
        if !content.is_empty() && !content.ends_with('\n') {
            out.push_str("\\ No newline at end of file\n");
        }
        return Some(out);
    }
    let _ = write!(out, "--- {file}\n+++ {file}\n");
    for hunk in hunks {
        let of = |name: &str| hunk[name].as_i64().unwrap_or(0);
        let _ = writeln!(
            out,
            "@@ -{},{} +{},{} @@",
            of("oldStart"),
            of("oldLines"),
            of("newStart"),
            of("newLines")
        );
        for line in hunk["lines"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            let _ = writeln!(out, "{line}");
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_permission_requests() {
        let waiting = || Waiting {
            control: "c".into(),
            tool: "Bash".into(),
            tool_use: "t".into(),
            input: json!({ "command": "ls" }),
            suggestions: json!([]),
        };
        let always = waiting().decide(&json!({ "decision": "acceptForSession" }));
        assert_eq!(
            always["updatedPermissions"][0]["rules"][0]["toolName"],
            "Bash"
        );
        assert_eq!(always["updatedPermissions"][0]["destination"], "session");
        let no = waiting().decide(&json!({ "decision": "decline", "feedback": "not now" }));
        assert_eq!(
            (&no["behavior"], &no["message"]),
            (
                &json!("deny"),
                &json!("The user declined this tool call and said:\nnot now")
            )
        );
    }

    #[test]
    fn shows_an_edit_as_a_patch() {
        let extra = json!({ "filePath": "a.txt", "structuredPatch": [
            { "oldStart": 1, "oldLines": 1, "newStart": 1, "newLines": 1, "lines": ["-a", "+b"] }
        ]});
        assert_eq!(
            patch(&extra).unwrap(),
            "--- a.txt\n+++ a.txt\n@@ -1,1 +1,1 @@\n-a\n+b\n"
        );
    }
}
