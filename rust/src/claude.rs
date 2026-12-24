//! Runs `claude` with streaming JSON, as `ClaudeAdapter.ts` does through the agent SDK. Each
//! thread has a program of its own. It ends after two quiet minutes, and the next message starts
//! it again where it stopped.

use crate::App;
use crate::accounts::Account;
use crate::db::Failure;
use crate::engine::{self, Control, Start};
use crate::process::{self, Program, Said};
use crate::time;
use crate::turn::{self, Outcome, Turn, clip};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::Instant;

const QUIET: Duration = Duration::from_secs(120);
/// How long an interrupted turn may take to say that it ended.
const INTERRUPT: Duration = Duration::from_secs(15);

struct Block {
    native: String,
    kind: &'static str,
    text: String,
}

struct Tool {
    name: String,
    input: Value,
}

struct Ask {
    native: String,
    tool: String,
    input: Value,
    suggestions: Value,
    question: bool,
}

struct Session {
    app: App,
    account: Account,
    program: Program,
    mode: String,
    native: String,
    turn: Option<Turn>,
    /// The message that is streaming: its id, how many blocks of each kind it had, and its blocks.
    message: String,
    counts: HashMap<&'static str, usize>,
    blocks: HashMap<u64, Block>,
    streamed: HashSet<String>,
    tools: HashMap<String, Tool>,
    asks: HashMap<String, Ask>,
    /// Messages sent into the running turn, by the id the program knows them by.
    steers: Vec<(String, String)>,
    limit: Option<Value>,
    /// How much the model remembers, when the list of models says so.
    window: Option<i64>,
    /// What each model used since the program's conversation began, to tell what a turn added.
    ledger: Option<HashMap<String, (i64, i64)>>,
    /// What the parts of this turn before a message sent into it used.
    earlier: [i64; 4],
    /// The models that answered in this turn.
    models: Vec<String>,
    /// Bytes and PDF pages that the conversation holds, which the original limits.
    spent: (i64, i64),
    /// Tokens the context holds, as of the last answer.
    used: Value,
    interrupted: Option<Instant>,
    /// A result that came while a message was still on its way to the agent.
    held: Option<(Value, Instant)>,
    seen: bool,
}

fn permission_mode(start: &Start) -> &'static str {
    if start.interaction == "plan" {
        return "plan";
    }
    match start.runtime.as_str() {
        "full-access" => "bypassPermissions",
        "auto-accept-edits" => "acceptEdits",
        "auto" => "auto",
        // Anything this server does not know asks for everything.
        _ => "default",
    }
}

fn option<'a>(selection: &'a Value, id: &str) -> Option<&'a Value> {
    selection["options"]
        .as_array()?
        .iter()
        .find(|option| option["id"] == id)
        .map(|option| &option["value"])
}

fn spent(metadata: &Value) -> (i64, i64) {
    let known = &metadata["claudeAttachmentBudget"];
    let count = |name: &str| known[name].as_i64().unwrap_or_default();
    (count("bytesUsed"), count("pagesUsed"))
}

fn arguments(
    start: &Start,
    mode: &str,
    data_dir: &Path,
    native: &str,
    resume: bool,
) -> Vec<String> {
    let choice = crate::providers::choice(&start.model);
    let (model, effort) = (choice.model, choice.effort);
    let mut out: Vec<String> = [
        "--output-format",
        "stream-json",
        "--verbose",
        "--input-format",
        "stream-json",
        "--thinking=adaptive",
        "--thinking-display=summarized",
    ]
    .map(str::to_owned)
    .to_vec();
    if let Some(effort) = effort {
        out.push(format!("--effort={effort}"));
    }
    if !model.is_empty() && !model.eq_ignore_ascii_case("default") {
        out.push(format!("--model={model}"));
    }
    out.push("--permission-prompt-tool=stdio".into());
    if resume {
        out.push(format!("--resume={native}"));
    }
    out.push("--tools=default".into());
    out.push(format!("--permission-mode={mode}"));
    if mode == "bypassPermissions" {
        out.push("--allow-dangerously-skip-permissions".into());
    }
    out.push("--include-partial-messages".into());
    out.push(format!("--add-dir={}", start.cwd));
    out.push(format!(
        "--add-dir={}",
        process::plain(&data_dir.join("attachments"))
    ));
    if !resume {
        out.push(format!("--session-id={native}"));
    }
    let mut settings = json!({ "showThinkingSummaries": true });
    turn::merge(&mut settings, &choice.settings);
    out.push("--settings".into());
    out.push(settings.to_string());
    out.extend(start.account.arguments.iter().cloned());
    out
}

/// Starts the program for a thread and gives the way to talk to it.
pub async fn open(app: &App, start: &Start) -> Result<mpsc::Sender<Control>, Value> {
    let account = &start.account;
    let environment = account.environment();
    let Some(path) = account.program(&environment) else {
        return Err(engine::failure(
            "provider_error",
            "not_installed",
            "Claude Code is not installed, or it is not on the PATH. Install it, or set its path in Settings.",
        ));
    };
    let mode = permission_mode(start);
    let native = start.native.clone().unwrap_or_else(time::uuid);
    let data_dir = app.identity.data_dir.clone();
    let list = arguments(start, mode, &data_dir, &native, start.native.is_some());
    let command = process::command(&path, &list, Some(Path::new(&start.cwd)), &environment);
    let program = Program::start(command).map_err(|error| {
        engine::failure(
            "transport_error",
            "spawn_failed",
            &format!("Claude Code could not start: {error}"),
        )
    })?;
    let session = Session {
        app: app.clone(),
        account: account.clone(),
        program,
        mode: mode.to_owned(),
        native,
        turn: None,
        message: String::new(),
        counts: HashMap::new(),
        blocks: HashMap::new(),
        streamed: HashSet::new(),
        tools: HashMap::new(),
        asks: HashMap::new(),
        steers: Vec::new(),
        limit: None,
        window: crate::providers::choice(&start.model).window,
        ledger: start.native.is_none().then(HashMap::new),
        earlier: [0; 4],
        models: Vec::new(),
        spent: spent(&start.metadata),
        used: Value::Null,
        interrupted: None,
        held: None,
        seen: false,
    };
    let (send, controls) = mpsc::channel(32);
    let thread = start.scope.thread.clone();
    let (title, instructions) = (start.title.clone(), start.instructions());
    begin(session, thread, controls, title, instructions);
    Ok(send)
}

/// Apart from `open`, because a turn that ends can open the next session.
fn begin(
    session: Session,
    thread: String,
    controls: mpsc::Receiver<Control>,
    title: String,
    instructions: String,
) {
    tokio::spawn(async move {
        session
            .send(json!({
                "request_id": time::short_id(), "type": "control_request",
                "request": { "subtype": "initialize", "appendSystemPrompt": instructions, "title": title },
            }))
            .await;
        session.run(thread, controls).await;
    });
}

impl Session {
    async fn send(&self, message: Value) {
        self.program.send(message.to_string()).await;
    }

    async fn run(mut self, thread: String, mut controls: mpsc::Receiver<Control>) {
        let mut quiet_since = Instant::now();
        let mut code = None;
        let mut reason = None;
        loop {
            let busy = self.turn.is_some();
            let mut wake = (!busy).then(|| quiet_since + QUIET);
            for at in [
                self.turn
                    .as_ref()
                    .and_then(Turn::next_flush)
                    .map(Instant::from_std),
                self.interrupted.map(|at| at + INTERRUPT),
                self.held.as_ref().map(|(_, until)| *until),
            ]
            .into_iter()
            .flatten()
            {
                wake = Some(wake.map_or(at, |wake| wake.min(at)));
            }
            let timer = async {
                match wake {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            };
            let result = tokio::select! {
                said = self.program.said.recv() => match said {
                    Some(Said::Line(line)) => match serde_json::from_str(&line) {
                        Ok(message) => self.hear(message).await,
                        // The program can print a plain line, such as a warning. It is no message.
                        Err(_) => Ok(()),
                    },
                    Some(Said::Ended(status)) => { code = status; break; }
                    None => break,
                },
                control = controls.recv() => match control {
                    Some(control) => match self.control(control).await {
                        Ok(true) => Ok(()),
                        Ok(false) => { reason = Some("closed"); break; }
                        Err(error) => Err(error),
                    },
                    None => { reason = Some("closed"); break; }
                },
                () = timer => {
                    let now = Instant::now();
                    if !busy && now >= quiet_since + QUIET {
                        reason = Some("quiet");
                        break;
                    }
                    if self.interrupted.is_some_and(|at| now >= at + INTERRUPT) {
                        reason = Some("interrupted");
                        break;
                    }
                    if let Some(turn) = &mut self.turn {
                        turn.flush();
                    }
                    match self.held.take_if(|(_, until)| now >= *until) {
                        Some((result, _)) => self.finish(result).await,
                        None => Ok(()),
                    }
                }
            };
            let stored = match result {
                Ok(()) => match &mut self.turn {
                    Some(turn) => turn.commit().await,
                    None => Ok(()),
                },
                Err(error) => Err(error),
            };
            if let Err(error) = stored {
                eprintln!("A step of Claude could not be stored: {error}");
                reason = Some("storage");
                break;
            }
            if busy && self.turn.is_none() {
                quiet_since = Instant::now();
                // As in the original: a stopped turn ends its program, and the next resumes it.
                if self.interrupted.take().is_some() {
                    reason = Some("interrupted");
                    break;
                }
            }
        }
        self.end(&thread, code, reason).await;
    }

    async fn end(mut self, thread: &str, code: Option<i32>, reason: Option<&'static str>) {
        engine::forget(&self.app, thread);
        let errors = self
            .program
            .errors
            .lock()
            .map(|text| text.trim().to_owned())
            .unwrap_or_default();
        if let Some(turn) = self.turn.as_mut().filter(|_| engine::closing(&self.app)) {
            turn.leave().await;
            self.turn = None;
        }
        if let Some(mut turn) = self.turn.take() {
            // The saved conversation is gone, for example because it was cleaned up. A new one
            // starts with the thread's history in words.
            if !self.seen && reason.is_none() && errors.contains("No conversation found") {
                let scope = turn.scope.clone();
                self.program.stop().await;
                engine::start_afresh(&self.app, scope).await;
                return;
            }
            let unknown = json!({ "turnTokenUsage": {
                "usageStatus": "unavailable", "usageScope": "main_agent", "hasSubagents": false,
            } });
            let outcome = if self.interrupted.is_some() {
                Outcome {
                    status: "interrupted",
                    failure: None,
                    turn: unknown,
                }
            } else {
                let message = match (reason, code) {
                    (Some("storage"), _) => {
                        "The server could not store the reply. The disk may be full.".to_owned()
                    }
                    (Some(_), _) => "The agent was closed.".to_owned(),
                    (None, Some(code)) => format!("Claude Code process exited with code {code}."),
                    (None, None) => "Claude Code ended unexpectedly.".to_owned(),
                };
                Outcome {
                    status: "failed",
                    failure: Some(engine::failure(
                        "transport_error",
                        "process_exited_nonzero",
                        &if errors.is_empty() || self.seen {
                            message
                        } else {
                            format!("{message} {}", last_line(&errors))
                        },
                    )),
                    turn: unknown,
                }
            };
            if let Err(error) = turn.finish(outcome).await {
                eprintln!("The end of a turn could not be stored: {error}");
            }
        }
        self.program.stop().await;
    }

    /// `false` ends the session.
    async fn control(&mut self, control: Control) -> Result<bool, Failure> {
        match control {
            Control::Begin(start) => {
                let mut turn = Turn::new(self.app.clone(), start.scope.clone());
                let mut metadata = json!({ "title": start.title });
                if self.spent != (0, 0) {
                    metadata["claudeAttachmentBudget"] =
                        json!({ "bytesUsed": self.spent.0, "pagesUsed": self.spent.1 });
                }
                engine::started(&mut turn, &start, &self.native, Some(metadata)).await?;
                let native = format!("turn:{}", start.scope.attempt);
                turn.begin(&native, "weak", start.ordinal, None);
                self.limit = None;
                self.steers.clear();
                let ultra =
                    option(&start.model, "effort").is_some_and(|value| value == "ultrathink");
                let text = if ultra {
                    format!("Ultrathink:\n{}", start.prompt())
                } else {
                    start.prompt()
                };
                let content = message_content(&self.app, text, &start.attachments).await;
                self.spent.0 += content.to_string().len() as i64;
                turn.patch(
                    "provider-thread.updated",
                    &start.scope.provider_thread,
                    json!({
                        "goal": null, "pendingBackgroundTasks": [], "updatedAt": time::now(),
                        "nativeMetadata": {
                            "title": start.title,
                            "claudeAttachmentBudget": { "bytesUsed": self.spent.0, "pagesUsed": self.spent.1 },
                        },
                    }),
                );
                self.models.clear();
                self.turn = Some(turn);
                self.say(content, false).await;
            }
            Control::Steer {
                message,
                text,
                attachments,
            } => {
                let content = message_content(&self.app, text, &attachments).await;
                self.spent.0 += content.to_string().len() as i64;
                let id = self.say(content, true).await;
                self.steers.push((id, message));
            }
            Control::Interrupt => {
                if self.turn.is_none() {
                    return Ok(true);
                }
                self.interrupted.get_or_insert_with(Instant::now);
                self.send(json!({
                    "request_id": time::short_id(), "type": "control_request",
                    "request": { "subtype": "interrupt" },
                }))
                .await;
            }
            Control::Answer { request, answer } => self.answer(&request, &answer).await,
            Control::Title(title) => {
                self.send(json!({
                    "request_id": time::short_id(), "type": "control_request",
                    "request": { "subtype": "rename_session", "title": title, "source": "host" },
                }))
                .await;
            }
            Control::Close => return Ok(false),
        }
        Ok(true)
    }

    async fn say(&self, content: Value, into_turn: bool) -> String {
        let id = time::uuid();
        let mut message = json!({
            "type": "user", "message": { "role": "user", "content": content },
            "parent_tool_use_id": null, "uuid": id,
        });
        if into_turn {
            message["priority"] = "next".into();
        }
        self.send(message).await;
        id
    }

    async fn answer(&mut self, request: &str, answer: &Value) {
        let Some((id, ask)) = self
            .turn
            .as_mut()
            .and_then(|turn| {
                let native = turn
                    .waiting
                    .iter()
                    .find(|(_, ours)| *ours == request)
                    .map(|(native, _)| native.clone())?;
                turn.waiting.remove(&native);
                let id = self
                    .asks
                    .iter()
                    .find(|(_, ask)| ask.native == native)
                    .map(|(id, _)| id.clone())?;
                Some(id)
            })
            .and_then(|id| self.asks.remove_entry(&id))
        else {
            return;
        };
        let decision = answer["decision"].as_str().unwrap_or("decline");
        let response = if ask.question && answer["answers"].is_object() {
            let mut input = ask.input.clone();
            let answers: serde_json::Map<String, Value> = answer["answers"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(question, value)| {
                    let text = match value {
                        Value::Array(parts) => parts
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", "),
                        Value::String(text) => text.clone(),
                        other => other.to_string(),
                    };
                    (question.clone(), text.into())
                })
                .collect();
            input["answers"] = Value::Object(answers);
            json!({ "behavior": "allow", "updatedInput": input, "toolUseID": ask.native })
        } else if !ask.question && matches!(decision, "accept" | "acceptForSession") {
            let mut response = json!({
                "behavior": "allow", "updatedInput": ask.input, "toolUseID": ask.native,
                "decisionClassification": if decision == "accept" { "user_temporary" } else { "user_permanent" },
            });
            if decision == "acceptForSession" {
                let mut updates: Vec<Value> =
                    ask.suggestions.as_array().cloned().unwrap_or_default();
                for update in &mut updates {
                    update["destination"] = "session".into();
                }
                if updates.is_empty() {
                    updates.push(json!({ "type": "addRules", "rules": [{ "toolName": ask.tool }], "behavior": "allow", "destination": "session" }));
                }
                response["updatedPermissions"] = updates.into();
            }
            response
        } else {
            let feedback = answer["feedback"]
                .as_str()
                .map(str::trim)
                .unwrap_or_default();
            let mut response = json!({
                "behavior": "deny",
                "message": if !feedback.is_empty() {
                    format!("The user declined this tool call and said:\n{feedback}")
                } else if decision == "cancel" {
                    "User cancelled tool execution.".to_owned()
                } else {
                    "User declined tool execution.".to_owned()
                },
                "toolUseID": ask.native, "decisionClassification": "user_reject",
            });
            if decision == "cancel" {
                response["interrupt"] = true.into();
            }
            response
        };
        self.send(json!({
            "type": "control_response",
            "response": { "subtype": "success", "request_id": id, "response": response },
        }))
        .await;
    }

    async fn hear(&mut self, message: Value) -> Result<(), Failure> {
        // What a subagent does is shown with the tool that started it, not as the turn's own.
        let own = message["parent_tool_use_id"].is_null();
        match message["type"].as_str().unwrap_or_default() {
            "system" => {
                if message["subtype"] == "init" {
                    self.seen = true;
                    if self.held.take().is_some() {
                        // The agent goes on with the message it had not read.
                        self.interrupted = None;
                    }
                }
            }
            "stream_event" if own => {
                self.seen = true;
                self.stream(&message["event"]);
            }
            "assistant" if own => {
                self.seen = true;
                self.assistant(&message);
            }
            "user" if own => self.results(&message),
            "result" => {
                self.seen = true;
                let ids = &message["user_message_uuids"];
                let echoed: Vec<&str> = match ids.as_array() {
                    Some(ids) => ids.iter().filter_map(Value::as_str).collect(),
                    None => message["user_message_uuid"].as_str().into_iter().collect(),
                };
                let tells = !echoed.is_empty();
                let (read, unread): (Vec<_>, Vec<_>) = std::mem::take(&mut self.steers)
                    .into_iter()
                    .partition(|(id, _)| !tells || echoed.contains(&id.as_str()));
                if let Some(turn) = &mut self.turn {
                    for (_, message) in &read {
                        turn.steered(message);
                    }
                }
                self.steers = unread;
                let good = message["is_error"] != true && self.interrupted.is_none();
                if good && !self.steers.is_empty() {
                    // It answers what it has not read as its next turn, so this one goes on.
                    let usage = &message["usage"];
                    let count = |name: &str| usage[name].as_i64().unwrap_or_default();
                    let added = [
                        count("input_tokens"),
                        count("cache_read_input_tokens"),
                        count("cache_creation_input_tokens"),
                        count("output_tokens"),
                    ];
                    for (sum, more) in self.earlier.iter_mut().zip(added) {
                        *sum += more;
                    }
                    self.held = Some((message, Instant::now() + Duration::from_secs(20)));
                    return Ok(());
                }
                return self.finish(message).await;
            }
            "rate_limit_event" => {
                let info = &message["rate_limit_info"];
                if info["status"] == "rejected" {
                    self.limit = Some(info.clone());
                }
            }
            "control_request" => self.asked(&message),
            "control_cancel_request" => {
                if let Some(id) = message["request_id"].as_str() {
                    self.asks.remove(id);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn stream(&mut self, event: &Value) {
        let Some(turn) = &mut self.turn else {
            return;
        };
        let index = event["index"].as_u64().unwrap_or_default();
        match event["type"].as_str().unwrap_or_default() {
            "message_start" => {
                self.message = event["message"]["id"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                self.counts.clear();
                self.blocks.clear();
                self.streamed.insert(self.message.clone());
                let usage = &event["message"]["usage"];
                self.used = context_tokens(usage);
                let fields = json!({ "tokenUsage": self.token_usage(usage) });
                let id = self
                    .turn
                    .as_ref()
                    .map(|turn| turn.id.clone())
                    .unwrap_or_default();
                if let Some(turn) = &mut self.turn {
                    turn.patch("provider-turn.updated", &id, fields);
                }
            }
            "content_block_start" => {
                let block = &event["content_block"];
                match block["type"].as_str().unwrap_or_default() {
                    kind @ ("text" | "thinking") => {
                        let kind = if kind == "text" { "text" } else { "thinking" };
                        let count = self.counts.entry(kind).or_default();
                        let native = format!("{}:{kind}:{count}", self.message);
                        *count += 1;
                        self.blocks.insert(
                            index,
                            Block {
                                native,
                                kind,
                                text: String::new(),
                            },
                        );
                    }
                    "tool_use" => {
                        let id = block["id"].as_str().unwrap_or_default().to_owned();
                        let name = block["name"].as_str().unwrap_or_default().to_owned();
                        if name != "TodoWrite" {
                            show_tool(turn, &id, &name, &json!({}));
                        }
                        self.tools.insert(
                            id,
                            Tool {
                                name,
                                input: json!({}),
                            },
                        );
                    }
                    _ => {}
                }
            }
            "content_block_delta" => {
                if let Some(block) = self.blocks.get_mut(&index) {
                    let delta = &event["delta"];
                    let piece = delta["text"].as_str().or(delta["thinking"].as_str());
                    block.text.push_str(piece.unwrap_or_default());
                    let (kind, extra) = shape(block.kind);
                    turn.text(&block.native, &block.native, kind, extra, &block.text);
                }
            }
            "content_block_stop" => {
                if let Some(block) = self.blocks.remove(&index) {
                    turn.text_done(&block.native, "completed", Some(&block.text));
                }
            }
            _ => {}
        }
    }

    fn assistant(&mut self, message: &Value) {
        if let Some(limit) = message["error"]
            .as_str()
            .filter(|error| *error == "rate_limit")
        {
            self.limit
                .get_or_insert_with(|| json!({ "rateLimitType": limit }));
        }
        let Some(turn) = &mut self.turn else {
            return;
        };
        let body = &message["message"];
        let streamed = self
            .streamed
            .contains(body["id"].as_str().unwrap_or_default());
        let shown = message["uuid"].as_str().unwrap_or_default();
        let mut texts = 0;
        for block in body["content"].as_array().into_iter().flatten() {
            match block["type"].as_str().unwrap_or_default() {
                // Only a message that did not stream, such as an error the program wrote itself.
                kind @ ("text" | "thinking") if !streamed => {
                    let text = block[kind].as_str().unwrap_or_default();
                    let native = if texts == 0 {
                        shown.to_owned()
                    } else {
                        format!("{shown}:{texts}")
                    };
                    texts += 1;
                    let (kind, extra) = shape(kind);
                    turn.text(&native, &native, kind, extra, text);
                    turn.text_done(&native, "completed", Some(text));
                }
                "tool_use" => {
                    let id = block["id"].as_str().unwrap_or_default().to_owned();
                    let name = block["name"].as_str().unwrap_or_default().to_owned();
                    let input = block["input"].clone();
                    if name == "TodoWrite" {
                        turn.plan(&id, todo_steps(&input), true);
                    } else if name == "ExitPlanMode"
                        && let Some(plan) = input["plan"].as_str()
                    {
                        turn.proposed_plan(&id, plan);
                    }
                    show_tool(turn, &id, &name, &input);
                    self.tools.insert(id, Tool { name, input });
                }
                _ => {}
            }
        }
        // The program writes its own errors as a message of no real model.
        if let Some(model) = body["model"]
            .as_str()
            .filter(|model| *model != "<synthetic>")
        {
            let id = turn.id.clone();
            turn.patch("provider-turn.updated", &id, json!({ "model": model }));
            if !self.models.iter().any(|known| known == model) {
                self.models.push(model.to_owned());
            }
        }
    }

    fn results(&mut self, message: &Value) {
        let Some(turn) = &mut self.turn else {
            return;
        };
        let content = &message["message"]["content"];
        for block in content.as_array().into_iter().flatten() {
            if block["type"] != "tool_result" {
                continue;
            }
            let id = block["tool_use_id"].as_str().unwrap_or_default();
            let Some(tool) = self.tools.remove(id) else {
                continue;
            };
            let failed = block["is_error"] == true;
            let detail = &message["tool_use_result"];
            let fields = tool_result(&tool, block, detail, failed);
            turn.tool_done(id, if failed { "failed" } else { "completed" }, fields);
        }
    }

    /// The program asks whether it may use a tool, or it has a question for the person.
    fn asked(&mut self, message: &Value) {
        let request = &message["request"];
        let id = message["request_id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        if request["subtype"] != "can_use_tool" {
            // Something newer than this server. The program must not wait for ever.
            let answer = json!({
                "type": "control_response",
                "response": { "subtype": "error", "request_id": id, "error": "This server does not support this request." },
            });
            if let Some(input) = self.program.sender() {
                tokio::spawn(async move { input.send(answer.to_string()).await });
            }
            return;
        }
        let Some(turn) = &mut self.turn else {
            return;
        };
        let tool = request["tool_name"].as_str().unwrap_or_default().to_owned();
        let input = request["input"].clone();
        let native = request["tool_use_id"].as_str().unwrap_or(&id).to_owned();
        let question = tool == "AskUserQuestion";
        if question {
            let questions: Vec<Value> = input["questions"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|question| {
                    let mut question = question.clone();
                    question["id"] = question["question"].clone();
                    question
                })
                .collect();
            turn.ask(
                &native,
                "user_input",
                json!({ "questions": questions }),
                json!({}),
            );
        } else {
            let prompt = summary(&tool, &input);
            let mut fields = json!({ "prompt": prompt });
            let reason = request["decision_reason"]
                .as_str()
                .map(str::trim)
                .unwrap_or_default();
            if !reason.is_empty() && reason != prompt {
                fields["reason"] = reason.into();
            }
            if self.mode == "bypassPermissions" {
                fields["fullAccessOverride"] = "provider_check".into();
            }
            turn.ask(
                &native,
                kind_of(&tool).1,
                fields,
                json!({ "supportsFeedback": true }),
            );
        }
        self.asks.insert(
            id,
            Ask {
                native,
                tool,
                input,
                suggestions: request["permission_suggestions"].clone(),
                question,
            },
        );
    }

    fn token_usage(&self, usage: &Value) -> Value {
        let count = |name: &str| usage[name].as_i64().unwrap_or_default();
        let cached = count("cache_read_input_tokens");
        let input = count("input_tokens") + cached + count("cache_creation_input_tokens");
        json!({
            "usedTokens": input + count("output_tokens"), "maxTokens": self.window.unwrap_or(200_000),
            "inputTokens": input, "cachedInputTokens": cached, "outputTokens": count("output_tokens"),
            "reasoningOutputTokens": 0, "updatedAt": time::now(),
        })
    }

    /// The tokens of this turn. What other models used for it, such as helpers, comes apart.
    fn used_in_turn(&mut self, result: &Value, status: &str) -> Value {
        let mut out = json!({ "usageScope": "main_agent", "hasSubagents": false });
        let models = std::mem::take(&mut self.models);
        if !models.is_empty() {
            out["models"] = models.into();
        }
        let usage = &result["usage"];
        let count = |name: &str| usage[name].as_i64().unwrap_or_default();
        let (cached, created) = (
            count("cache_read_input_tokens"),
            count("cache_creation_input_tokens"),
        );
        let mut parts = [
            count("input_tokens"),
            cached,
            created,
            count("output_tokens"),
        ];
        for (part, more) in parts.iter_mut().zip(std::mem::take(&mut self.earlier)) {
            *part += more;
        }
        let [plain, cached, created, output] = parts;
        let input = plain + cached + created;
        let now: Option<HashMap<String, (i64, i64)>> = result["modelUsage"]
            .as_object()
            .filter(|all| !all.is_empty())
            .map(|all| {
                let one = |(name, usage): (&String, &Value)| {
                    let count = |name: &str| usage[name].as_i64().unwrap_or_default();
                    let read = count("cacheReadInputTokens") + count("cacheCreationInputTokens");
                    (
                        name.clone(),
                        (count("inputTokens") + read, count("outputTokens")),
                    )
                };
                all.iter().map(one).collect()
            });
        let sum = |all: &HashMap<String, (i64, i64)>| {
            all.values()
                .fold((0, 0), |sum, one| (sum.0 + one.0, sum.1 + one.1))
        };
        let added = self.ledger.as_ref().zip(now.as_ref()).map(|(before, now)| {
            let (before, now) = (sum(before), sum(now));
            (now.0 - before.0 - input, now.1 - before.1 - output)
        });
        if now.is_some() {
            self.ledger = now;
        }
        if status == "interrupted" || usage.is_null() || (status == "failed" && input + output == 0)
        {
            out["usageStatus"] = "unavailable".into();
            return out;
        }
        out["usageStatus"] = if status == "completed" {
            "complete"
        } else {
            "partial"
        }
        .into();
        out["inputTokens"] = input.into();
        out["cachedInputTokens"] = cached.into();
        out["cacheCreationTokens"] = created.into();
        out["outputTokens"] = output.into();
        if let Some((input, output)) = added.filter(|(input, output)| *input >= 0 && *output >= 0) {
            out["otherUsage"] = json!({ "inputTokens": input, "outputTokens": output });
        }
        out
    }

    async fn finish(&mut self, result: Value) -> Result<(), Failure> {
        let Some(mut turn) = self.turn.take() else {
            return Ok(());
        };
        self.asks.clear();
        self.tools.clear();
        self.blocks.clear();
        let interrupted = self.interrupted.is_some();
        let failure = if interrupted {
            None
        } else {
            self.failure(&result)
        };
        let status = if interrupted {
            "interrupted"
        } else if failure.is_some() {
            "failed"
        } else {
            "completed"
        };
        if self.window.is_none() {
            let all = result["modelUsage"].as_object();
            self.window = all.and_then(|all| {
                all.values()
                    .find_map(|usage| usage["contextWindow"].as_i64())
            });
        }
        let mut fields = json!({ "turnTokenUsage": self.used_in_turn(&result, status) });
        if let Some(id) = result["uuid"].as_str().filter(|_| !interrupted) {
            fields["nativeTurnRef"] =
                json!({ "driver": self.account.driver, "nativeId": id, "strength": "weak" });
        }
        turn.finish(Outcome {
            status,
            failure,
            turn: fields,
        })
        .await
    }

    fn failure(&self, result: &Value) -> Option<Value> {
        let status = result["api_error_status"].as_i64();
        let reason = result["terminal_reason"].as_str();
        let limited = status == Some(429) || self.limit.is_some();
        let hint = self
            .limit
            .is_some()
            .then_some("Claude usage limit reached. Send the message again once the limit resets.");
        let success = result["subtype"] == "success";
        let text = result["result"].as_str().unwrap_or_default().trim();
        let known = match status {
            Some(529) if success => Some("Claude API is overloaded (529). Try again shortly."),
            Some(429) if success => Some("Claude API rate limit reached. Try again later."),
            _ => {
                let said =
                    (reason == Some("api_error") && text.starts_with("API Error:")).then_some(text);
                ended_badly(reason, hint.or(said))
            }
        };
        // An answer that only mentions an error is still an answer.
        let failed = !success || known.is_some() || (result["is_error"] == true && hint.is_some());
        if !failed {
            return None;
        }
        let errors: Vec<_> = result["errors"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let shown = errors
            .iter()
            .find(|error| !error.starts_with("[ede_diagnostic]"))
            .copied();
        let words = shown.or(known).or(hint).unwrap_or(text);
        let words: String = if words.is_empty() {
            "Provider turn failed."
        } else {
            words
        }
        .chars()
        .take(500)
        .collect();
        let code = match (success, status) {
            (false, _) => result["subtype"].as_str().unwrap_or("error").to_owned(),
            (true, Some(status)) => format!("api_error_{status}"),
            (true, None) => reason.unwrap_or("sdk_result_error").to_owned(),
        };
        let class = if limited {
            "usage_limit"
        } else {
            "provider_error"
        };
        let mut failure = engine::failure(class, &code, &words);
        if matches!(status, Some(429 | 529)) {
            failure["retryable"] = true.into();
        }
        if limited {
            let reset = self
                .limit
                .as_ref()
                .and_then(|limit| limit["resetsAt"].as_i64());
            failure["resetAt"] =
                reset.map_or(Value::Null, |seconds| time::iso(seconds * 1000).into());
        }
        Some(failure)
    }
}

/// The ways a turn ends without an answer, in the words of the original.
fn ended_badly<'a>(reason: Option<&str>, hint: Option<&'a str>) -> Option<&'a str> {
    const FULL: &str = "Claude stopped: the prompt exceeds the model's context window. Run /compact or start a new thread.";
    Some(match reason? {
        "api_error" => hint.unwrap_or("Claude gave up after repeated API errors."),
        "malformed_tool_use_exhausted" => "Claude gave up after repeated malformed tool calls.",
        "budget_exhausted" => "Claude stopped: the turn's token budget was exhausted.",
        "structured_output_retry_exhausted" => {
            "Claude could not produce the requested structured output."
        }
        "tool_deferred_unavailable" => {
            "Claude could not resume a deferred tool call: the tool is no longer available."
        }
        "turn_setup_failed" => "Claude could not start the turn.",
        // It also means a full context, and only a known limit says which.
        "blocking_limit" => hint.unwrap_or(FULL),
        "rapid_refill_breaker" => {
            "Claude stopped: the context refilled too quickly after compaction."
        }
        "prompt_too_long" => FULL,
        "image_error" => "Claude stopped: an image in the conversation could not be processed.",
        "model_error" => "Claude stopped: the model returned an error.",
        _ => return None,
    })
}

fn last_line(text: &str) -> String {
    let line = text.lines().rev().find(|line| !line.trim().is_empty());
    line.unwrap_or_default().trim().chars().take(300).collect()
}

fn context_tokens(usage: &Value) -> Value {
    let names = [
        "input_tokens",
        "cache_read_input_tokens",
        "cache_creation_input_tokens",
        "output_tokens",
    ];
    names
        .iter()
        .filter_map(|name| usage[*name].as_i64())
        .sum::<i64>()
        .into()
}

fn shape(kind: &str) -> (&'static str, Value) {
    if kind == "thinking" {
        ("reasoning", json!({ "title": "Thinking" }))
    } else {
        ("assistant_message", json!({}))
    }
}

/// How a tool is shown, and what kind of permission it needs, as `ClaudeAdapter.ts` sorts them.
fn kind_of(tool: &str) -> (&'static str, &'static str) {
    let plain: String = tool
        .chars()
        .filter(|letter| !matches!(letter, ' ' | '_' | '-'))
        .collect::<String>()
        .to_lowercase();
    match plain.as_str() {
        "bash" | "powershell" => ("command_execution", "command"),
        "edit" | "multiedit" | "notebookedit" | "write" => ("file_change", "file-change"),
        "glob" | "grep" | "ls" | "read" => ("dynamic_tool", "file-read"),
        "webfetch" | "websearch" => ("web_search", "command"),
        _ => ("dynamic_tool", "command"),
    }
}

fn first<'a>(input: &'a Value, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|name| input[*name].as_str())
}

fn summary(tool: &str, input: &Value) -> String {
    if let Some(command) = first(input, &["command", "cmd", "script"]) {
        return command.to_owned();
    }
    if let Some(path) = first(input, &["file_path", "path", "filename", "fileName"]) {
        return format!("{tool}: {}", path.chars().take(400).collect::<String>());
    }
    let text = input.to_string();
    if text.chars().count() <= 400 {
        format!("{tool}: {text}")
    } else {
        format!("{tool}: {}...", text.chars().take(397).collect::<String>())
    }
}

fn show_tool(turn: &mut Turn, id: &str, name: &str, input: &Value) {
    let (kind, _) = kind_of(name);
    let known = turn.is_open(id);
    let fields = match kind {
        "command_execution" => {
            let mut fields =
                json!({ "input": first(input, &["command", "cmd", "script"]).unwrap_or_default() });
            if let Some(description) = input["description"].as_str() {
                fields["description"] = description.into();
            }
            fields
        }
        "file_change" => json!({
            "fileName": first(input, &["file_path", "notebook_path", "path", "filename"]).unwrap_or("file"),
        }),
        "web_search" => {
            let patterns: Vec<&str> = first(input, &["query", "url"]).into_iter().collect();
            if patterns.is_empty() {
                json!({})
            } else {
                json!({ "patterns": patterns })
            }
        }
        _ => json!({ "toolName": name, "input": input }),
    };
    if known || kind != "dynamic_tool" || input.as_object().is_some_and(|input| !input.is_empty()) {
        turn.tool(id, kind, fields);
    }
}

/// The text of a tool's answer, which is a text or a list of parts.
fn plain_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn tool_result(tool: &Tool, block: &Value, detail: &Value, failed: bool) -> Value {
    let content = plain_text(&block["content"]);
    match kind_of(&tool.name).0 {
        "command_execution" => {
            let streams =
                ["stdout", "stderr"].map(|name| detail[name].as_str().unwrap_or_default());
            let [out, err] = streams.map(|text| if text.trim().is_empty() { "" } else { text });
            let text = if detail.is_object() && !(out.is_empty() && err.is_empty()) {
                let between = if !out.is_empty() && !err.is_empty() && !out.ends_with('\n') {
                    "\n"
                } else {
                    ""
                };
                format!("{out}{between}{err}")
            } else if failed {
                detail.as_str().map_or(content, str::to_owned)
            } else {
                String::new()
            };
            let mut fields = json!({});
            if !text.is_empty() {
                fields["output"] = clip(&text).into();
            }
            let code = text
                .strip_prefix("Error: ")
                .unwrap_or(&text)
                .strip_prefix("Exit code ");
            if failed
                && let Some(code) =
                    code.and_then(|rest| rest.lines().next()?.trim().parse::<i64>().ok())
            {
                fields["exitCode"] = code.into();
            }
            fields
        }
        "file_change" => {
            let edits = tool.name != "Write" || detail["type"] == "update";
            let diff = patch_of(detail).unwrap_or(content);
            let mut fields = json!({ "diffStr": clip(&diff) });
            if !failed {
                fields["operation"] = if edits { "edit" } else { "create" }.into();
            }
            fields
        }
        "web_search" => {
            let mut results = Vec::new();
            for group in detail["results"].as_array().into_iter().flatten() {
                for found in group["content"].as_array().into_iter().flatten() {
                    results.push(json!({ "title": found["title"], "url": found["url"] }));
                }
            }
            if results.is_empty()
                && !content.trim().is_empty()
                && (failed || tool.name == "WebFetch")
            {
                let text = detail["result"].as_str().unwrap_or(&content);
                let mut found = json!({ "snippet": text.chars().take(2000).collect::<String>() });
                if let Some(url) = tool.input["url"].as_str() {
                    found["url"] = url.trim().into();
                }
                results.push(found);
            }
            if results.is_empty() {
                json!({})
            } else {
                json!({ "results": results })
            }
        }
        _ => {
            // Images and long texts stay out of the record; the conversation file has them.
            let whole = if detail.is_null() {
                &block["content"]
            } else {
                detail
            };
            let small = whole.to_string().len() <= 256 * 1024;
            json!({ "output": if small { whole.clone() } else { clip(&content).into() } })
        }
    }
}

/// The changes in a file as Git writes them, from the program's list of changed parts.
fn patch_of(detail: &Value) -> Option<String> {
    let path = detail["filePath"].as_str()?;
    let hunks = detail["structuredPatch"].as_array()?;
    if hunks.is_empty() {
        let content = detail["content"]
            .as_str()
            .filter(|_| detail["type"] == "create")?;
        if content.is_empty() {
            return Some(String::new());
        }
        return Some(format!(
            "diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ {path}\n{}",
            crate::codex::added(content)
        ));
    }
    let mut out = format!("--- {path}\n+++ {path}\n");
    for hunk in hunks {
        let part = |start: &str, lines: &str| {
            let (start, lines) = (
                hunk[start].as_i64().unwrap_or(0),
                hunk[lines].as_i64().unwrap_or(0),
            );
            if lines == 1 {
                start.to_string()
            } else {
                format!("{start},{lines}")
            }
        };
        out += &format!(
            "@@ -{} +{} @@\n",
            part("oldStart", "oldLines"),
            part("newStart", "newLines")
        );
        for line in hunk["lines"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            out.push_str(line);
            out.push('\n');
        }
    }
    Some(out)
}

fn todo_steps(input: &Value) -> Vec<Value> {
    input["todos"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, todo)| {
            let status = match todo["status"].as_str() {
                Some("in_progress") => "running",
                Some("completed") => "completed",
                _ => "pending",
            };
            json!({ "id": format!("todo-{index}"), "text": todo["content"], "status": status })
        })
        .collect()
}

/// A message with its images. Files that are not images are named, so the agent can read them.
async fn message_content(app: &App, text: String, attachments: &[Value]) -> Value {
    let mut parts = Vec::new();
    let mut files = Vec::new();
    for attachment in attachments {
        let Some(path) = engine::attachment_path(app, attachment) else {
            continue;
        };
        let kind = attachment["mimeType"].as_str().unwrap_or_default();
        let shown = matches!(
            kind,
            "image/png" | "image/jpeg" | "image/gif" | "image/webp"
        );
        match tokio::fs::read(&path).await {
            Ok(bytes) if shown && bytes.len() <= 5 * 1024 * 1024 => {
                use base64::Engine;
                let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                parts.push(json!({ "type": "image", "source": { "type": "base64", "media_type": kind, "data": data } }));
            }
            _ => files.push(process::plain(&path)),
        }
    }
    if parts.is_empty() && files.is_empty() {
        return text.into();
    }
    let text = if files.is_empty() {
        text
    } else {
        format!("{text}\n\nAttached files:\n{}", files.join("\n"))
    };
    parts.insert(0, json!({ "type": "text", "text": text }));
    parts.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_tools_as_the_original() {
        assert_eq!(kind_of("Bash"), ("command_execution", "command"));
        assert_eq!(kind_of("Notebook_Edit"), ("file_change", "file-change"));
        assert_eq!(kind_of("Read"), ("dynamic_tool", "file-read"));
        assert_eq!(kind_of("mcp__x__y"), ("dynamic_tool", "command"));
    }

    #[test]
    fn writes_a_patch() {
        let detail = json!({ "type": "update", "filePath": "/a", "structuredPatch": [
            { "oldStart": 1, "oldLines": 1, "newStart": 1, "newLines": 2, "lines": ["-x", "+y", "+z"] },
        ]});
        assert_eq!(
            patch_of(&detail).unwrap(),
            "--- /a\n+++ /a\n@@ -1 +1,2 @@\n-x\n+y\n+z\n"
        );
        let made = json!({ "type": "create", "filePath": "/a", "content": "one\ntwo\n", "structuredPatch": [] });
        assert_eq!(
            patch_of(&made).unwrap(),
            "diff --git a//a b//a\nnew file mode 100644\n--- /dev/null\n+++ /a\n@@ -0,0 +1,2 @@\n+one\n+two\n"
        );
    }

    #[test]
    fn a_failed_command_has_its_code() {
        let tool = Tool {
            name: "Bash".into(),
            input: json!({}),
        };
        let block = json!({ "content": "Exit code 2\nno such file", "is_error": true });
        let fields = tool_result(
            &tool,
            &block,
            &json!("Error: Exit code 2\nno such file"),
            true,
        );
        assert_eq!(fields["exitCode"], 2);
        assert_eq!(fields["output"], "Error: Exit code 2\nno such file");
    }
}
