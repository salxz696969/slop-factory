//! Claude, as the program `claude` with streaming JSON on its input and output. The original is
//! `ClaudeAdapter.ts`, which uses the Agent SDK for the same messages.

use super::accounts::{self, Account};
use super::background;
use super::claude_end::why_failed;
use super::events::{Event, Table, get};
use super::models;
use super::program::{self, Output, Program};
use super::runs::{self, End, Plan, text};
use super::streaming::{self, Mode, Writing};
use super::turn::{Asked, Item, Turn, failure, merge, merge_deep};
use super::{context_size, ids, prompt, store};
use crate::App;
use crate::db::Failure;
use crate::extra::agent_tools::credentials::Credentials;
use crate::mcp_servers::Servers;
use crate::time;
use futures_util::future::BoxFuture;
use regex::Regex;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use std::time::Instant;
use tokio::sync::{Mutex, watch};

const TOOLS_SERVER: &str = "slop-factory";

/// What a program was started with. Another choice needs another program.
#[derive(Clone, PartialEq)]
struct Launch {
    program: PathBuf,
    model: String,
    effort: Option<String>,
    mode: &'static str,
    cwd: String,
    /// Where it summarizes instead, when the person chose that.
    limit: Option<i64>,
    /// More for `--settings`, such as the fast mode.
    settings: Value,
    account: Account,
    /// How much the model remembers, when the list of models says so.
    window: Option<i64>,
    /// The tools of the person.
    servers: Servers,
    /// It browses in the person's own Chrome, with Claude in Chrome, instead of the browser of the app.
    outside: bool,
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
    /// The conversation went back to an earlier message, and nothing was written after that yet.
    went_back: bool,
    stopping: bool,
    /// Messages sent into the running turn that Claude did not take in yet.
    steers: Vec<Steer>,
    /// An end that came while such a message was not read yet, and how long to wait for its answer.
    held: Option<(Value, Instant)>,
    session: Value,
    /// What it left running, as the conversation holds it.
    tasks: Vec<Value>,
}

impl State {
    /// The turn that is open, or else the one before.
    fn last_turn(&self) -> Option<&Turn> {
        let active = self.turn.as_ref().map(|active| &active.turn);
        active.or(self.last.as_ref())
    }
}

struct Steer {
    /// As it went to Claude, which knows it by the `uuid` in there.
    sent: Value,
    /// Our id of the message.
    message: String,
    /// The request that takes it back, so that it can go again and be read at once.
    recall: Option<String>,
    /// It was taken back and has to go again.
    again: bool,
    /// The person is taking it back, so a cancel must not send it again.
    forget: bool,
    /// Who waits for that cancel. Cleared when the wait ends first, so a late answer sends it again.
    answer: Option<tokio::sync::oneshot::Sender<bool>>,
}

struct Active {
    /// How much the model remembers.
    window: i64,
    /// Where it summarizes before that is full.
    limit: Option<i64>,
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
    /// When the limit ends, in seconds since 1970.
    resets: Option<i64>,
    todo: Option<Value>,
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

fn launch(app: &App, plan: &Plan) -> Result<Launch, Failure> {
    let account = accounts::find(app, &plan.turn.instance).ok_or(accounts::GONE)?;
    let program = account.program()?;
    let mode = match (
        text(&plan.thread, "interactionMode"),
        text(&plan.thread, "runtimeMode"),
    ) {
        ("plan", mode) if super::is_access_mode(mode) => "plan",
        ("default", "approval-required") => "default",
        ("default", "auto-accept-edits") => "acceptEdits",
        ("default", "auto") => "auto",
        ("default", "full-access") => "bypassPermissions",
        _ => return Err(super::UNKNOWN_MODE.into()),
    };
    let mut settings = account.claude_settings(Path::new(&plan.turn.cwd))?;
    settings["showThinkingSummaries"] = json!(true);
    let choice = models::choice(&plan.run["modelSelection"]);
    merge(&mut settings, &choice.settings);
    let limit = choice.limit.or(account.context);
    if let Some(limit) = limit {
        settings["autoCompactWindow"] = json!(limit);
        // Claude Code ranks this variable above the setting.
        let environment = json!({ "CLAUDE_CODE_AUTO_COMPACT_WINDOW": limit.to_string() });
        merge_deep(&mut settings, &json!({ "env": environment }));
    }
    if super::narration::mode(app) != "off" {
        // Plugins of the person that speak too, so that nothing is said twice.
        let quiet = json!({ "voice@cctools-plugins": false, "murmur@murmur-local": false });
        merge_deep(&mut settings, &json!({ "enabledPlugins": quiet }));
    }
    Ok(Launch {
        program,
        model: choice.model,
        window: choice.window,
        limit,
        effort: choice.effort,
        mode,
        cwd: plan.turn.cwd.clone(),
        settings,
        account,
        servers: crate::mcp_servers::on(app),
        outside: crate::previews::outside(app, &plan.turn.thread),
    })
}

fn start(
    app: &App,
    launch: &Launch,
    thread: &str,
    identity: &[String],
) -> Result<(Program, Output), Failure> {
    let mut command = program::command(&launch.program);
    launch.account.prepare(&mut command);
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
        .args(identity)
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
    if let Some(effort) = &launch.effort {
        command.arg(format!("--effort={effort}"));
    }
    if launch.mode == "bypassPermissions" {
        command.arg("--allow-dangerously-skip-permissions");
    }
    let own = launch.account.claude_arguments();
    // The person's own words about Chrome in the account win. Otherwise only a thread that browses outside the
    // app uses Chrome, so that an account whose Claude in Chrome belongs to another login never tries.
    if !own
        .iter()
        .any(|word| word == "--chrome" || word == "--no-chrome")
    {
        command.arg(if launch.outside {
            "--chrome"
        } else {
            "--no-chrome"
        });
    }
    command.args(own);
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
            if let Err(error) = known.turn(app, plan, None).await {
                known.close().await;
                return Err(error);
            }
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
    let mut identity = Vec::new();
    if resume.is_some() {
        identity.push(format!("--resume={native}"));
        let until = plan.goes_back_to();
        identity.extend(until.map(|until| format!("--resume-session-at={until}")));
    } else {
        identity.push(format!("--session-id={native}"));
        if let Some(copy) = &plan.copy {
            identity.extend([
                format!("--resume={}", copy.native),
                "--fork-session".to_owned(),
            ]);
            let until = copy.until.as_ref();
            identity.extend(until.map(|until| format!("--resume-session-at={until}")));
        }
    }
    let (program, output) = start(app, &launch, &thread, &identity)?;
    let browser =
        !launch.outside && crate::previews::is_allowed(app, text(&plan.thread, "projectId"));
    let issued = app
        .shared::<Credentials>()
        .issue(&thread, &plan.turn.instance, false, browser);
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
    let mut servers = crate::mcp_servers::for_claude(&launch.servers);
    let own = json!({
        "type": "http",
        "url": format!("http://127.0.0.1:{}/mcp", app.identity.port),
        "headers": { "Authorization": issued.authorization },
    });
    servers.insert(TOOLS_SERVER.to_owned(), own);
    program.send(&control(
        json!({ "subtype": "mcp_set_servers", "servers": servers }),
    ));
    let record = session_record(plan, &launch, resume.is_some());
    let session = Arc::new(Session {
        program,
        native,
        launch,
        credential: issued.session_id,
        state: Mutex::new(State {
            reopening: (resume.is_some() || plan.copy.is_some()).then(|| Box::new(plan.clone())),
            went_back: resume.is_some() && plan.goes_back_to().is_some(),
            session: record.clone(),
            ..State::default()
        }),
        gone: AtomicBool::new(false),
        ends: watch::Sender::new(0),
    });
    tokio::spawn(session.clone().listen(app.clone(), output));
    if let Err(error) = session.turn(app, plan, Some(record)).await {
        session.close().await;
        return Err(error);
    }
    Ok(session)
}

impl Session {
    async fn turn(&self, app: &App, plan: &Plan, record: Option<Value>) -> Result<(), Failure> {
        app.shared::<Credentials>().touch(&plan.turn.thread);
        let mut message = prompt::read(&app.identity.data_dir, &plan.message);
        if option(plan, "effort").is_some_and(|effort| effort == "ultrathink") {
            message.text = format!("Ultrathink:\n{}", message.text);
        }
        let (whole, native) = (plan.clone(), self.native.clone());
        let before = app
            .db
            .read(move |tx| prompt::earlier(tx, &whole, &native))
            .await?;
        message.text = before.note + &before.earlier.before(&message.text);
        let content = message.for_claude().await;
        let mut state = self.state.lock().await;
        let title = json!({ "nativeMetadata": { "title": plan.thread["title"] } });
        let mut events = runs::running(plan, &self.native, record, &title);
        events.push(plan.turn.record(&json!({})));
        let meta = plan.turn.run_meta();
        events.extend(before.earlier.delivered(&self.native, "inline", &meta));
        runs::store_running(app, plan, &self.native, events).await?;
        state.turn = Some(Active::new(plan.turn.clone(), Mode::of(app), &self.launch));
        state.stopping = false;
        // The plan was made a moment ago, and another program may have left its own.
        background::keep(app, &plan.turn, &state.tasks).await?;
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
            let due = self.state.lock().await.due();
            let line = tokio::select! {
                line = output.next_line() => line,
                () = streaming::until(due) => {
                    self.pause(&app).await;
                    continue;
                }
            };
            let Ok(Some(line)) = line else { break };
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
        if let Err(error) = self.left_nothing(&app).await {
            eprintln!("the end of background work could not be stored: {error}");
        }
        app.shared::<Credentials>().revoke_session(&self.credential);
        self.ends.send_modify(|count| *count += 1);
    }

    /// What it had running ended with the program.
    async fn left_nothing(&self, app: &App) -> Result<(), Failure> {
        let mut state = self.state.lock().await;
        if std::mem::take(&mut state.tasks).is_empty() {
            return Ok(());
        }
        match state.last_turn() {
            Some(turn) => background::keep(app, turn, &[]).await,
            None => Ok(()),
        }
    }

    /// The agent said nothing for a moment, so what was held back is shown.
    async fn pause(&self, app: &App) {
        let mut state = self.state.lock().await;
        if let Some((message, _)) = state.held.take_if(|(_, until)| Instant::now() >= *until) {
            // Never read, so they get a run of their own once this one is over.
            state.steers.clear();
            if let Err(error) = self.over(app, &mut state, message).await {
                eprintln!("the end of a turn could not be stored: {error}");
            }
            return;
        }
        let Some(active) = state.turn.as_mut() else {
            return;
        };
        let (thread, events) = (active.turn.thread.clone(), active.flush());
        if let Err(error) = store(app, &thread, events).await {
            eprintln!("a piece of a reply could not be stored: {error}");
        }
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
        if let Some((message, _)) = state.held.take().filter(|_| !state.stopping) {
            state.steers.clear();
            return self.over(app, &mut state, message).await;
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
        let mut plan = Plan {
            run,
            turn,
            lost: plan.copy.is_none(),
            ..plan
        };
        if plan.copy.is_some() {
            let complaint = self.program.complaint();
            let last = complaint.lines().rev().find(|line| !line.trim().is_empty());
            eprintln!(
                "Claude could not copy a conversation: {}",
                last.unwrap_or("no reason given").trim()
            );
            plan.without_copy();
        }
        plan.provider_thread["nativeThreadRef"] = Value::Null;
        plan.provider_thread["nativeConversationHeadRef"] = Value::Null;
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
                Block::Text(writing) if !writing.text().is_empty() => {
                    events.extend(active.turn.reply(
                        &writing.native,
                        writing.text(),
                        part,
                        &writing.started,
                        &json!({}),
                    ));
                }
                Block::Thought(writing) if !writing.text().trim().is_empty() => {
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
        // What was not read gets a run of its own, and must not hold the end of a later turn.
        state.steers.clear();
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
            "control_response" => {
                let response = &message["response"];
                if response["request_id"] == "usage" {
                    super::providers::claude_usage(app, &self.launch.account.id, response);
                }
                self.recalled(&mut state, response);
                return Ok(());
            }
            "command_lifecycle" => return self.taken(app, &mut state, &message).await,
            "keep_alive" => return Ok(()),
            _ => {}
        }
        // An error about the conversation itself, before any work: it is handled when the program ends.
        if message["type"] == "result"
            && state.reopening.is_some()
            && !state.heard
            && (state
                .reopening
                .as_ref()
                .is_some_and(|plan| plan.copy.is_some())
                || message.to_string().contains("No conversation found")
                || message.to_string().contains("No message found"))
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
        // The model answered, also a helper agent, so more of the plan is used.
        let is_end = message["type"] == "result";
        if (is_end || message["type"] == "assistant")
            && super::providers::asks_usage(app, &self.launch.account.id, is_end)
        {
            self.program.send(&super::providers::usage_question());
        }
        if message["type"] == "system" {
            let state = &mut *state;
            let active = state.turn.as_ref();
            let run = active.map(|active| active.turn.run.as_str());
            let tool = |call: &str| {
                let tool = active?.tools.get(call)?;
                Some((tool.name.as_str(), &tool.input))
            };
            if background::heard(&mut state.tasks, &message, run, tool)
                && let Some(turn) = state.last_turn()
            {
                return background::keep(app, turn, &state.tasks).await;
            }
        }
        // What a helper agent does belongs to the call that started it.
        if !message["parent_tool_use_id"].is_null() {
            return Ok(());
        }
        if message["type"] == "rate_limit_event" {
            let account = &self.launch.account.id;
            super::providers::claude_limits(app, account, &message["rate_limit_info"]);
        }
        if message["type"] == "assistant"
            && state.went_back
            && let Some(active) = &state.turn
        {
            // Opened again after a crash, it would else forget this turn.
            let (thread, conversation) = (&active.turn.thread, &active.turn.provider_thread);
            super::rewind::went_on(app, thread, conversation).await?;
            state.went_back = false;
        }
        let speaks = message["type"] == "assistant"
            || (message["type"] == "stream_event" && message["event"]["type"] == "message_start");
        if state.turn.is_none() {
            let Some(last) = state.last.clone().filter(|_| speaks && !state.stopping) else {
                return Ok(());
            };
            let turn = runs::wake(app, &last).await?;
            state.turn = Some(Active::new(turn, Mode::of(app), &self.launch));
        }
        if message["type"] == "result" {
            return self.over(app, &mut state, message).await;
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
                let info = &message["rate_limit_info"];
                if info["status"] == "rejected" {
                    active.limited = true;
                    active.resets = info["resetsAt"].as_i64();
                }
                Vec::new()
            }
            _ => Vec::new(),
        };
        let thread = active.turn.thread.clone();
        store(app, &thread, events).await
    }

    /// Claude ended a turn. A message it did not read yet is answered in its next one, which still
    /// belongs to the same run here.
    async fn over(&self, app: &App, state: &mut State, message: Value) -> Result<(), Failure> {
        let ids = message["user_message_uuids"].as_array();
        let one = message["user_message_uuid"].as_str();
        let read: Vec<&str> = match ids {
            Some(ids) => ids.iter().filter_map(Value::as_str).collect(),
            None => one.into_iter().collect(),
        };
        // An older Claude does not say what it read.
        let silent = ids.is_none() && one.is_none();
        let (done, waits): (Vec<_>, Vec<_>) = std::mem::take(&mut state.steers)
            .into_iter()
            .partition(|steer| silent || read.contains(&text(&steer.sent, "uuid")));
        state.steers = waits;
        let Some(active) = state.turn.take() else {
            return Ok(());
        };
        let done = done.into_iter().map(|steer| steer.message);
        let events = runs::steered(app, &active.turn, done).await?;
        store(app, &active.turn.thread, events).await?;
        if message["is_error"] != true && !state.stopping && !state.steers.is_empty() {
            state.turn = Some(active);
            state.held = Some((message, Instant::now() + Duration::from_secs(20)));
            return Ok(());
        }
        state.held = None;
        self.result(app, state, active, &message).await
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
        let why = why_failed(message, active.limited, active.resets);
        let (status, why) = match why {
            _ if state.stopping => ("interrupted", None),
            Some(why) => ("failed", Some(why)),
            None => ("completed", None),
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
                    let now = time::now();
                    events.extend(turn.proposal(tool_use, plan, &now, None, "completed"));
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
            _ => {
                // With full access Claude allows all it can by itself, so what still asks here was
                // held back by a rule or a safety check.
                let bypass = self.launch.mode == "bypassPermissions";
                let reason = plain(text(request, "decision_reason"));
                let ruled = request["matched_ask_rule"].is_object();
                if tool == "Bash" && bypass && !ruled && is_removal_warning(&reason) {
                    store(app, &turn.thread, events).await?;
                    self.reply(control, &deny(&format!("{REMOVAL_DENIED}{reason}")));
                    return Ok(());
                }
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
                let mut fields = json!({ "prompt": words });
                if !reason.is_empty() && reason != words {
                    fields["reason"] = json!(reason);
                }
                if bypass {
                    fields["fullAccessOverride"] =
                        json!(if ruled { "ask_rule" } else { "provider_check" });
                }
                if request["suppress_always_allow_rule"] == true {
                    fields["options"] = json!([
                        { "decision": "decline", "label": "Decline" },
                        { "decision": "accept", "label": "Approve" },
                    ]);
                }
                Asked::new(&turn, tool_use, request_kind(tool), fields)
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
        let mut state = self.state.lock().await;
        if state.turn.is_none() || state.stopping || self.gone.load(Ordering::Acquire) {
            return Ok(false);
        }
        let sent = user_message(&content);
        let told = self.program.send(&sent);
        if told {
            state.steers.push(Steer {
                sent,
                message: text(message, "id").to_owned(),
                recall: None,
                again: false,
                forget: false,
                answer: None,
            });
        }
        Ok(told)
    }

    /// Claude says that it takes in a message, which can be long before its turn ends.
    async fn taken(&self, app: &App, state: &mut State, message: &Value) -> Result<(), Failure> {
        let uuid = text(message, "command_uuid");
        let place = state
            .steers
            .iter()
            .position(|steer| steer.sent["uuid"] == uuid);
        let Some(place) = place.filter(|_| message["state"] == "started") else {
            return Ok(());
        };
        let steer = state.steers.remove(place);
        // The work goes on with it, so an end that was held back is none.
        state.held = None;
        let Some(active) = &state.turn else {
            return Ok(());
        };
        let done = std::iter::once(steer.message);
        let events = runs::steered(app, &active.turn, done).await?;
        store(app, &active.turn.thread, events).await
    }

    /// Lets Claude read at once what waits for its next step. A command that runs goes on in the
    /// background. Claude does this only for messages that say so when they come, so each one is
    /// taken back first. One that Claude has already is left alone.
    pub async fn read_now(&self) -> bool {
        let mut state = self.state.lock().await;
        if state.turn.is_none() || state.stopping || self.gone.load(Ordering::Acquire) {
            return false;
        }
        for steer in &mut state.steers {
            if steer.forget
                || steer.recall.is_some()
                || steer.again
                || steer.sent["priority"] == "now"
            {
                continue;
            }
            let request = control(json!({
                "subtype": "cancel_async_message", "message_uuid": steer.sent["uuid"],
            }));
            if self.program.send(&request) {
                steer.recall = Some(text(&request, "request_id").to_owned());
            }
        }
        true
    }

    /// Claude answered whether it gave a message back. They go again together and in their order,
    /// because each one alone would stop the turn that the one before it began. One the person
    /// is taking back is dropped instead, and the others still go again.
    fn recalled(&self, state: &mut State, response: &Value) {
        let request = text(response, "request_id");
        let Some(place) = state
            .steers
            .iter()
            .position(|steer| steer.recall.as_deref() == Some(request))
        else {
            return;
        };
        let cancelled = response["response"]["cancelled"] == true;
        let forget = state.steers[place].forget;
        state.steers[place].recall = None;
        if forget {
            let answer = state.steers[place].answer.take();
            if cancelled {
                state.steers.remove(place);
                if let Some(answer) = answer {
                    let _ = answer.send(true);
                }
            } else {
                state.steers[place].forget = false;
                if let Some(answer) = answer {
                    let _ = answer.send(false);
                }
            }
        } else {
            state.steers[place].again = cancelled;
        }
        if state.stopping || state.steers.iter().any(|steer| steer.recall.is_some()) {
            return;
        }
        for steer in state
            .steers
            .iter_mut()
            .filter(|steer| steer.again && !steer.forget)
        {
            steer.again = false;
            steer.sent["uuid"] = json!(time::uuid());
            steer.sent["priority"] = json!("now");
            self.program.send(&steer.sent);
        }
    }

    /// Asks Claude to give the message back. `Ok(true)` when Claude no longer has it.
    pub async fn withdraw(&self, app: &App, message: &str) -> Result<bool, Failure> {
        let dropped = self.cancel_steer(message).await?;
        if dropped {
            self.release_if_idle(app).await?;
        }
        Ok(dropped)
    }

    async fn cancel_steer(&self, message: &str) -> Result<bool, Failure> {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        {
            let mut state = self.state.lock().await;
            let Some(place) = state
                .steers
                .iter()
                .position(|steer| steer.message == message)
            else {
                // Gone while the turn runs means Claude already took it. Otherwise it never had it.
                let running = state.turn.is_some() && !state.stopping;
                return Ok(!running);
            };
            if state.steers[place].forget {
                return Ok(false);
            }
            // The cancel already worked and a resend is waiting. Do not send it.
            if state.steers[place].again {
                state.steers.remove(place);
                return Ok(true);
            }
            if state.steers[place].recall.is_none() {
                let uuid = state.steers[place].sent["uuid"].clone();
                let request = control(json!({
                    "subtype": "cancel_async_message", "message_uuid": uuid,
                }));
                if self.gone.load(Ordering::Acquire) || !self.program.send(&request) {
                    return Ok(false);
                }
                state.steers[place].recall = Some(text(&request, "request_id").to_owned());
            }
            state.steers[place].forget = true;
            state.steers[place].answer = Some(sender);
        }
        match tokio::time::timeout(Duration::from_secs(4), receiver).await {
            Ok(Ok(dropped)) => Ok(dropped),
            // Too late to trust, or the sender went away with the steer.
            _ => self.settle_wait(message).await,
        }
    }

    /// The wait ended without an answer. A steer that is already gone counts as dropped. One that
    /// is still here is left for the usual recall, which sends it again if Claude did give it back.
    async fn settle_wait(&self, message: &str) -> Result<bool, Failure> {
        let mut state = self.state.lock().await;
        let Some(place) = state
            .steers
            .iter()
            .position(|steer| steer.message == message)
        else {
            return Ok(true);
        };
        if state.steers[place].answer.is_some() {
            state.steers[place].answer = None;
            state.steers[place].forget = false;
        }
        Ok(false)
    }

    /// An end held back for unread steers can finish once the last of them is gone.
    async fn release_if_idle(&self, app: &App) -> Result<(), Failure> {
        let mut state = self.state.lock().await;
        if !state.steers.is_empty() {
            return Ok(());
        }
        let Some((message, _)) = state.held.take() else {
            return Ok(());
        };
        self.over(app, &mut state, message).await
    }

    pub fn account(&self) -> &str {
        &self.launch.account.id
    }

    /// `claude --resume` lists the conversation by this name.
    pub fn rename(&self, title: &str) {
        let request = json!({ "subtype": "rename_session", "title": title, "source": "host" });
        self.program.send(&control(request));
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

const REMOVAL_DENIED: &str = "Claude Code's removal safety check denied this command; the user did not reject it. The command did not run. Do not bypass the check by splitting the removal, putting it in a script, or using another tool or shell. If the warning below supplies a safe rewrite, use it and let the same check evaluate it. Otherwise continue the rest of the task without the removal and tell the user what you needed to delete and why. Warning: ";

/// Without the escape codes that Claude writes for its own window.
fn plain(text: &str) -> String {
    static CODES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)?|\x1b.")
            .expect("a fixed pattern")
    });
    CODES.replace_all(text, "").trim().to_owned()
}

/// Claude does not name the check, so its warnings are known by their words, as in the original.
fn is_removal_warning(reason: &str) -> bool {
    static WARNING: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^Dangerous rm(?:dir)?\b|\bdangerous removal\b").expect("a fixed pattern")
    });
    WARNING.is_match(reason)
        || reason == "This shell -c script runs rm and could not be checked"
        || reason == "A permission rule denies a command in this shell -c script"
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
        fields: json!({ "text": writing.text(), "streaming": false }),
    };
    turn.item(&ids::item("turn-item", turn.driver, &writing.native), &item)
}

impl State {
    /// When to look again although Claude says nothing.
    fn due(&self) -> Option<Instant> {
        let text = self.turn.as_ref().and_then(Active::due);
        let held = self.held.as_ref().map(|(_, until)| *until);
        text.into_iter().chain(held).min()
    }
}

impl Active {
    fn due(&self) -> Option<Instant> {
        let due = |block: &Block| match block {
            Block::Text(writing) => writing.due(),
            _ => None,
        };
        self.blocks.values().filter_map(due).min()
    }

    fn flush(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        for block in self.blocks.values_mut() {
            if let Block::Text(writing) = block {
                let (native, started) = (writing.native.clone(), writing.started.clone());
                if let Some(shown) = writing.flush() {
                    events.extend(
                        self.turn
                            .reply(&native, shown, "running", &started, &json!({})),
                    );
                }
            }
        }
        events
    }

    fn new(turn: Turn, mode: Mode, launch: &Launch) -> Self {
        Active {
            // Every model that the list does not know has at least this much.
            window: launch.window.unwrap_or(200_000),
            limit: launch.limit,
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
            resets: None,
            todo: None,
        }
    }

    /// One piece of a message that is being written.
    fn piece(&mut self, event: &Value) -> Vec<Event> {
        let index = event["index"].as_i64().unwrap_or(0);
        match text(event, "type") {
            "message_start" => {
                let mut events = self.cut_off();
                let message = &event["message"];
                self.message = text(message, "id").to_owned();
                self.streamed.insert(self.message.clone());
                self.model = message["model"].as_str().map(str::to_owned);
                self.counts.clear();
                events.extend(self.counted(&message["usage"]));
                events
            }
            "message_delta" => {
                let output = event["usage"]["output_tokens"].as_i64().unwrap_or(0);
                if output <= 0 || !self.usage.is_object() {
                    return Vec::new();
                }
                let input = self.usage["inputTokens"].as_i64().unwrap_or(0);
                self.usage["outputTokens"] = json!(output);
                self.usage["usedTokens"] = json!(input + output);
                self.usage["updatedAt"] = json!(time::now());
                let mut fields = json!({ "tokenUsage": self.usage });
                if let Some(model) = &self.model {
                    fields["model"] = json!(model);
                }
                vec![self.turn.record(&fields)]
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
                        (Block::Text(Writing::new(native, self.mode)), vec![place])
                    }
                    "thinking" => (
                        Block::Thought(Writing::new(native, Mode::Whole)),
                        Vec::new(),
                    ),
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
                match self.blocks.get_mut(&index) {
                    Some(Block::Text(writing)) => {
                        let started = writing.started.clone();
                        let native = writing.native.clone();
                        match writing.add(text(delta, "text")) {
                            Some(shown) => {
                                self.turn
                                    .reply(&native, shown, "running", &started, &json!({}))
                            }
                            None => Vec::new(),
                        }
                    }
                    Some(Block::Thought(writing)) => {
                        writing.add(text(delta, "thinking"));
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
                Some(Block::Text(writing)) if !writing.text().is_empty() => {
                    self.said.push(writing.text().trim().to_owned());
                    self.turn.reply(
                        &writing.native,
                        writing.text(),
                        "completed",
                        &writing.started,
                        &json!({}),
                    )
                }
                Some(Block::Thought(writing)) if !writing.text().trim().is_empty() => {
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

    /// Ends what was still being written when Claude left it to read a message of the person.
    fn cut_off(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        for (_, block) in std::mem::take(&mut self.blocks) {
            match block {
                Block::Text(writing) if !writing.text().is_empty() => {
                    self.said.push(writing.text().trim().to_owned());
                    events.extend(self.turn.reply(
                        &writing.native,
                        writing.text(),
                        "completed",
                        &writing.started,
                        &json!({}),
                    ));
                }
                Block::Thought(writing) if !writing.text().trim().is_empty() => {
                    events.push(thought(&self.turn, &writing, "completed"));
                }
                Block::Tool { id, .. } => {
                    if let Some(tool) = self.tools.get(&id) {
                        events.extend(self.tool_events(&id, tool, "interrupted", None));
                    }
                }
                _ => {}
            }
        }
        events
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
            "maxTokens": self.window,
            "inputTokens": input,
            "cachedInputTokens": cached,
            "cacheWrite5m": usage["cache_creation"]["ephemeral_5m_input_tokens"],
            "cacheWrite1h": usage["cache_creation"]["ephemeral_1h_input_tokens"],
            "outputTokens": output,
            "reasoningOutputTokens": 0,
            "updatedAt": time::now(),
        });
        if let Some(limit) = self.limit.filter(|limit| *limit < self.window) {
            self.usage["autoCompactThreshold"] = json!(limit - context_size::RESERVE);
        }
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
                    let mut writing = Writing::new(format!("{uuid}:thinking:{index}"), Mode::Whole);
                    writing.add(text(block, "thinking"));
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
pub fn content_text(content: &Value) -> String {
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

/// The same for a call that was read from a file.
pub fn tool_fields_of(
    name: &str,
    input: &Value,
    status: &str,
    output: Option<(&Value, &Value)>,
) -> (&'static str, Value) {
    let tool = Tool {
        name: name.to_owned(),
        input: input.clone(),
        started: String::new(),
    };
    tool_fields(&tool, status, output)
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

    #[test]
    fn message_delta_updates_live_output_tokens() {
        let turn = Turn {
            thread: "t".into(),
            run: "r".into(),
            run_ordinal: 1,
            attempt: "a".into(),
            node: "n".into(),
            driver: "claudeAgent",
            instance: "i".into(),
            provider_thread: "pt".into(),
            session: "s".into(),
            cwd: "/w".into(),
            started_at: "2026-01-01T00:00:00.000Z".into(),
            ordinal: 1,
            native: "nt".into(),
        };
        let mut active = Active {
            turn,
            mode: Mode::Whole,
            window: 200_000,
            limit: None,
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
            resets: None,
            todo: None,
        };
        let start = active.piece(&json!({
            "type": "message_start",
            "message": { "id": "m1", "model": "claude-sonnet-4-6", "usage": { "input_tokens": 1000, "output_tokens": 2 } }
        }));
        assert_eq!(start[0].payload["tokenUsage"]["outputTokens"], 2);
        let delta = active.piece(&json!({
            "type": "message_delta",
            "usage": { "output_tokens": 450 }
        }));
        assert_eq!(delta.len(), 1);
        assert_eq!(delta[0].payload["tokenUsage"]["outputTokens"], 450);
        assert_eq!(delta[0].payload["tokenUsage"]["usedTokens"], 1450);
    }
}
