//! Runs `codex app-server`, as `CodexAdapter.ts` does. One program serves all threads of an
//! account and speaks JSON-RPC. It ends after two minutes without a turn.

use crate::accounts::{Account, CODEX};
use crate::db::Failure;
use crate::engine::{self, Control, Start};
use crate::process::{self, Program, Said};
use crate::time;
use crate::turn::{Outcome, Turn, clip};
use crate::{App, attachments, queries};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

const QUIET: Duration = Duration::from_secs(120);
const ANSWER: Duration = Duration::from_secs(60);
const INTERRUPT: Duration = Duration::from_secs(15);

type Answers = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

/// The program of one account. Cloning gives another way to talk to the same one.
#[derive(Clone)]
pub struct Codex {
    input: mpsc::Sender<String>,
    answers: Answers,
    next: Arc<std::sync::atomic::AtomicU64>,
    /// Where the messages about each of its threads go.
    threads: Arc<Mutex<HashMap<String, mpsc::Sender<Value>>>>,
    pub home: Arc<str>,
    /// The program has ended.
    gone: Arc<AtomicBool>,
}

impl Codex {
    pub async fn start(account: &Account) -> Result<Self, Value> {
        let environment = account.environment();
        let Some(path) = account.program(&environment) else {
            return Err(engine::failure(
                "provider_error",
                "not_installed",
                "Codex is not installed, or it is not on the PATH. Install it, or set its path in Settings.",
            ));
        };
        let mut arguments = vec!["app-server".to_owned()];
        arguments.extend(["-c".to_owned(), "thread_unload_delay_secs=0".to_owned()]);
        arguments.extend(account.arguments.iter().cloned());
        let program = Program::start(process::command(&path, &arguments, None, &environment))
            .map_err(|error| {
                engine::failure(
                    "transport_error",
                    "spawn_failed",
                    &format!("Codex could not start: {error}"),
                )
            })?;
        let Some(input) = program.sender() else {
            return Err(engine::failure(
                "transport_error",
                "spawn_failed",
                "Codex could not start.",
            ));
        };
        let mut codex = Codex {
            input,
            answers: Arc::default(),
            next: Arc::new(1.into()),
            threads: Arc::default(),
            gone: Arc::default(),
            home: "".into(),
        };
        let reader = codex.clone();
        tokio::spawn(reader.read(program));
        let about = codex
            .ask(
                "initialize",
                json!({
                    "capabilities": { "experimentalApi": true, "optOutNotificationMethods": ["turn/diff/updated"] },
                    "clientInfo": { "name": "Slop Factory", "title": "Slop Factory", "version": env!("CARGO_PKG_VERSION") },
                }),
            )
            .await?;
        codex.home = about["codexHome"].as_str().unwrap_or_default().into();
        codex.tell(json!({ "method": "initialized" })).await;
        Ok(codex)
    }

    pub fn runs(&self) -> bool {
        !self.gone.load(Ordering::Acquire) && !self.input.is_closed()
    }

    async fn tell(&self, message: Value) {
        let _ = self.input.send(message.to_string()).await;
    }

    pub async fn ask(&self, method: &str, params: Value) -> Result<Value, Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (send, answer) = oneshot::channel();
        if let Ok(mut answers) = self.answers.lock() {
            answers.insert(id, send);
        }
        if !self.runs()
            && let Ok(mut answers) = self.answers.lock()
        {
            answers.remove(&id);
        }
        self.tell(json!({ "id": id, "method": method, "params": params }))
            .await;
        let problem = match tokio::time::timeout(ANSWER, answer).await {
            Ok(Ok(Ok(value))) => return Ok(value),
            Ok(Ok(Err(message))) => message,
            Ok(Err(_)) => {
                return Err(engine::failure(
                    "transport_error",
                    "process_exited",
                    "Codex ended before it answered.",
                ));
            }
            Err(_) => {
                if let Ok(mut answers) = self.answers.lock() {
                    answers.remove(&id);
                }
                format!("Codex did not answer {method} in time.")
            }
        };
        Err(engine::failure(
            "provider_error",
            "request_failed",
            &problem,
        ))
    }

    async fn read(self, mut program: Program) {
        let mut code = None;
        let mut quiet_since = Instant::now();
        loop {
            let used = self.threads.lock().is_ok_and(|threads| !threads.is_empty())
                || self.answers.lock().is_ok_and(|answers| !answers.is_empty());
            if used {
                quiet_since = Instant::now();
            }
            let said = tokio::select! {
                said = program.said.recv() => said,
                () = tokio::time::sleep(Duration::from_secs(5)) => {
                    if quiet_since.elapsed() >= QUIET {
                        break;
                    }
                    continue;
                }
            };
            let line = match said {
                Some(Said::Line(line)) => line,
                Some(Said::Ended(status)) => {
                    code = status;
                    break;
                }
                None => break,
            };
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if message["method"].is_null() {
                let waiting = message["id"]
                    .as_u64()
                    .and_then(|id| self.answers.lock().ok()?.remove(&id));
                if let Some(waiting) = waiting {
                    let _ = waiting.send(match message.get("error") {
                        Some(error) => Err(error["message"]
                            .as_str()
                            .unwrap_or("Codex refused the request.")
                            .to_owned()),
                        None => Ok(message["result"].clone()),
                    });
                }
                continue;
            }
            let thread = message["params"]["threadId"].as_str().unwrap_or_default();
            let listener = self
                .threads
                .lock()
                .ok()
                .and_then(|threads| threads.get(thread).cloned());
            match listener {
                Some(listener) => {
                    let _ = listener.send(message).await;
                }
                // A question about a thread nobody follows would keep Codex waiting for ever.
                None if !message["id"].is_null() => {
                    self.tell(json!({ "id": message["id"], "error": { "code": -32601, "message": "Not supported" } })).await;
                }
                None => {}
            }
        }
        // First, so that nobody waits for an answer from here on.
        self.gone.store(true, Ordering::Release);
        let ended = json!({ "method": "ended", "params": { "code": code } });
        let threads = self
            .threads
            .lock()
            .map(|mut threads| std::mem::take(&mut *threads))
            .unwrap_or_default();
        if let Ok(mut answers) = self.answers.lock() {
            answers.clear();
        }
        for listener in threads.into_values() {
            let _ = listener.send(ended.clone()).await;
        }
        program.stop().await;
    }
}

fn permissions(runtime: &str) -> (Value, &'static str, Value) {
    match runtime {
        "full-access" => (
            // `never` would also refuse what a browser or an app asks before anyone sees it.
            json!({ "granular": {
                "mcp_elicitations": true, "request_permissions": false, "rules": false,
                "sandbox_approval": false, "skill_approval": false,
            } }),
            "user",
            json!({ "type": "dangerFullAccess" }),
        ),
        "auto-accept-edits" => (
            "on-request".into(),
            "user",
            json!({ "type": "workspaceWrite" }),
        ),
        "auto" => (
            "on-request".into(),
            "auto_review",
            json!({ "type": "workspaceWrite" }),
        ),
        // Anything this server does not know may only read, and asks for the rest.
        _ => ("untrusted".into(), "user", json!({ "type": "readOnly" })),
    }
}

fn effort(start: &Start) -> Value {
    start.model["options"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|option| option["id"] == "reasoningEffort")
        .map_or("medium".into(), |option| option["value"].clone())
}

fn config(start: &Start) -> Value {
    json!({
        "tools.update_plan.enabled": true,
        "mcp_optional_startup_grace_ms": 10000,
        "features.concurrent_reasoning_summaries": true,
        "model_reasoning_effort": effort(start),
        "shell_environment_policy.set.T3CODE_THREAD_ID": start.scope.thread,
    })
}

struct Session {
    app: App,
    codex: Codex,
    native: String,
    turn: Option<Turn>,
    /// Codex's id for the turn that runs.
    running: Option<String>,
    /// What arrived whole so far, by item.
    texts: HashMap<String, String>,
    asks: HashMap<String, Value>,
    steers: Vec<String>,
    error: Option<Value>,
    usage: Value,
    totals: Value,
    interrupted: Option<Instant>,
}

/// Opens or takes up a thread and gives the way to talk to it.
pub async fn open(
    app: &App,
    codex: Codex,
    start: &mut Start,
) -> Result<mpsc::Sender<Control>, Value> {
    let (approvals, reviewer, sandbox) = permissions(&start.runtime);
    let model = start.model["model"].clone();
    let started = match &start.native {
        Some(native) => {
            let sandbox = if sandbox["type"] == "dangerFullAccess" {
                "danger-full-access"
            } else {
                "read-only"
            };
            codex
                .ask(
                    "thread/resume",
                    json!({
                        "threadId": native, "excludeTurns": true, "cwd": start.cwd, "model": model, "config": config(start),
                        "approvalPolicy": approvals, "approvalsReviewer": reviewer, "sandbox": sandbox,
                    }),
                )
                .await
        }
        None => Err(Value::Null),
    };
    let answer = match started {
        Ok(answer) => answer,
        Err(problem) if problem["class"] == "transport_error" => return Err(problem),
        // No thread yet, or its saved conversation is gone. A new one gets the history in words.
        Err(_) => {
            start.renew(app).await;
            codex
                .ask(
                    "thread/start",
                    json!({ "cwd": start.cwd, "model": model, "config": config(start), "threadSource": "user" }),
                )
                .await?
        }
    };
    let Some(native) = answer["thread"]["id"].as_str().map(str::to_owned) else {
        return Err(engine::failure(
            "provider_error",
            "no_thread",
            "Codex did not open a thread.",
        ));
    };
    let (send_said, said) = mpsc::channel(64);
    if let Ok(mut threads) = codex.threads.lock() {
        threads.insert(native.clone(), send_said);
    }
    let session = Session {
        app: app.clone(),
        codex,
        native,
        turn: None,
        running: None,
        texts: HashMap::new(),
        asks: HashMap::new(),
        steers: Vec::new(),
        error: None,
        usage: Value::Null,
        totals: Value::Null,
        interrupted: None,
    };
    let (send, controls) = mpsc::channel(32);
    let thread = start.scope.thread.clone();
    tokio::spawn(session.run(thread, said, controls));
    Ok(send)
}

impl Session {
    async fn run(
        mut self,
        thread: String,
        mut said: mpsc::Receiver<Value>,
        mut controls: mpsc::Receiver<Control>,
    ) {
        let mut quiet_since = Instant::now();
        let mut ended = None;
        loop {
            let busy = self.turn.is_some();
            let mut wake = (!busy).then(|| quiet_since + QUIET);
            for at in [
                self.turn
                    .as_ref()
                    .and_then(Turn::next_flush)
                    .map(Instant::from_std),
                self.interrupted.map(|at| at + INTERRUPT),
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
                message = said.recv() => match message {
                    Some(message) if message["method"] == "ended" => {
                        ended = Some(message["params"]["code"].as_i64());
                        break;
                    }
                    Some(message) => self.hear(message).await,
                    None => { ended = Some(None); break; }
                },
                control = controls.recv() => match control {
                    Some(control) => match self.control(control).await {
                        Ok(true) => Ok(()),
                        Ok(false) => break,
                        Err(error) => Err(error),
                    },
                    None => break,
                },
                () = timer => {
                    let now = Instant::now();
                    if !busy && now >= quiet_since + QUIET {
                        break;
                    }
                    if self.interrupted.is_some_and(|at| now >= at + INTERRUPT) {
                        // It did not say that it stopped. The turn must not stay "working".
                        self.finish(&json!({ "status": "interrupted" })).await
                    } else {
                        if let Some(turn) = &mut self.turn {
                            turn.flush();
                        }
                        Ok(())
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
                eprintln!("A step of Codex could not be stored: {error}");
                break;
            }
            if busy && self.turn.is_none() {
                quiet_since = Instant::now();
                self.interrupted = None;
            }
        }
        self.end(&thread, ended).await;
    }

    async fn end(mut self, thread: &str, ended: Option<Option<i64>>) {
        engine::forget(&self.app, thread);
        if let Ok(mut threads) = self.codex.threads.lock() {
            threads.remove(&self.native);
        }
        if let Some(turn) = self.turn.as_mut().filter(|_| engine::closing(&self.app)) {
            turn.leave().await;
            self.turn = None;
        }
        if let Some(mut turn) = self.turn.take() {
            let message = match ended {
                Some(Some(code)) => format!(
                    "The provider event stream closed unexpectedly: the provider process exited with code {code}. Check the server logs for the provider's output, then retry the turn."
                ),
                Some(None) => {
                    "The provider event stream closed unexpectedly. Retry the turn.".to_owned()
                }
                None => "The agent was closed.".to_owned(),
            };
            let interrupted = self.interrupted.is_some();
            if ended.is_some() && !interrupted {
                let session = turn.scope.session.clone();
                turn.patch(
                    "provider-session.updated",
                    &session,
                    json!({ "status": "error", "lastError": message, "updatedAt": time::now() }),
                );
            }
            let outcome = Outcome {
                status: if interrupted { "interrupted" } else { "failed" },
                failure: (!interrupted)
                    .then(|| engine::failure("unknown", "process_exited", &message)),
                // The run failed, but not the agent: it was cut off. `prepare` tells it so.
                turn: json!({ "status": "interrupted" }),
            };
            if let Err(error) = turn.finish(outcome).await {
                eprintln!("The end of a turn could not be stored: {error}");
            }
        }
    }

    async fn control(&mut self, control: Control) -> Result<bool, Failure> {
        match control {
            Control::Begin(start) => {
                let mut turn = Turn::new(self.app.clone(), start.scope.clone());
                engine::started(&mut turn, &start, &self.native, None).await?;
                self.turn = Some(turn);
                self.error = None;
                self.steers.clear();
                self.texts.clear();
                self.usage = Value::Null;
                let (approvals, reviewer, sandbox) = permissions(&start.runtime);
                let effort = effort(&start);
                let mode = if start.interaction == "plan" {
                    "plan"
                } else {
                    "default"
                };
                let answer = self
                    .codex
                    .ask(
                        "turn/start",
                        json!({
                            "threadId": self.native, "cwd": start.cwd, "model": start.model["model"], "effort": effort,
                            "summary": "auto", "approvalPolicy": approvals, "approvalsReviewer": reviewer, "sandboxPolicy": sandbox,
                            "turnTrigger": "user", "clientUserMessageId": start.message,
                            "input": self.input(start.prompt(), &start.attachments),
                            "collaborationMode": { "mode": mode, "settings": { "model": start.model["model"], "reasoning_effort": effort } },
                            "additionalContext": { "slop_factory": { "kind": "application", "value": start.instructions() } },
                        }),
                    )
                    .await;
                let turn = self.turn.as_mut().ok_or("the turn ended early")?;
                match answer {
                    Ok(answer) => {
                        let native = answer["turn"]["id"].as_str().unwrap_or_default().to_owned();
                        turn.begin(&native, "strong", start.ordinal, None);
                        self.running = Some(native);
                    }
                    Err(problem) => {
                        let mut turn = self.turn.take().ok_or("the turn ended early")?;
                        turn.finish(Outcome {
                            status: "failed",
                            failure: Some(problem),
                            turn: json!({}),
                        })
                        .await?;
                    }
                }
            }
            Control::Steer {
                message,
                text,
                attachments,
            } => {
                let sent = self
                    .codex
                    .ask(
                        "turn/steer",
                        json!({
                            "threadId": self.native, "expectedTurnId": self.running, "clientUserMessageId": message,
                            "input": self.input(text, &attachments),
                        }),
                    )
                    .await;
                match (sent, &mut self.turn) {
                    (Ok(_), _) => self.steers.push(message),
                    // The turn was over before the message got there, so it starts the next one.
                    (Err(_), Some(turn)) => {
                        let thread = turn.scope.thread.clone();
                        engine::requeue(&self.app, &thread, &message).await?;
                    }
                    (Err(_), None) => {}
                }
            }
            Control::Interrupt => {
                if let (Some(_), Some(running)) = (&self.turn, &self.running) {
                    self.interrupted.get_or_insert_with(Instant::now);
                    let (codex, params) = (
                        self.codex.clone(),
                        json!({ "threadId": self.native, "turnId": running }),
                    );
                    tokio::spawn(async move { codex.ask("turn/interrupt", params).await });
                }
            }
            Control::Answer { request, answer } => self.answer(&request, &answer).await,
            Control::Title(title) => {
                let (codex, params) = (
                    self.codex.clone(),
                    json!({ "threadId": self.native, "name": title }),
                );
                tokio::spawn(async move { codex.ask("thread/name/set", params).await });
            }
            Control::Close => return Ok(false),
        }
        Ok(true)
    }

    fn input(&self, text: String, list: &[Value]) -> Value {
        let mut parts = vec![json!({ "type": "text", "text": text })];
        let mut files = Vec::new();
        for attachment in list {
            let Some(path) = attachments::path_of(&self.app.identity.data_dir, attachment) else {
                continue;
            };
            let path = process::plain(&path);
            if attachments::is_picture(attachment) {
                parts.push(json!({ "type": "localImage", "path": path }));
            } else {
                files.push(path);
            }
        }
        if !files.is_empty() {
            let text = format!(
                "{}\n\nAttached files:\n{}",
                parts[0]["text"].as_str().unwrap_or_default(),
                files.join("\n")
            );
            parts[0]["text"] = text.into();
        }
        parts.into()
    }

    async fn answer(&mut self, request: &str, answer: &Value) {
        let Some(question) = self.asks.remove(request) else {
            return;
        };
        let method = question["method"].as_str().unwrap_or_default();
        let result = if method == "item/tool/requestUserInput" {
            let mut answers = json!({});
            for (id, value) in answer["answers"].as_object().into_iter().flatten() {
                let list = match value {
                    Value::Array(list) => list.clone(),
                    one => vec![one.clone()],
                };
                answers[id] = json!({ "answers": list });
            }
            json!({ "answers": answers })
        } else {
            let decision = answer["decision"].as_str().unwrap_or("decline");
            json!({ "decision": decision })
        };
        self.codex
            .tell(json!({ "id": question["id"], "result": result }))
            .await;
    }

    async fn hear(&mut self, message: Value) -> Result<(), Failure> {
        let params = &message["params"];
        let method = message["method"].as_str().unwrap_or_default();
        if method == "turn/completed" {
            // An interrupted turn can report its end after the next one began.
            let mine = self.running.as_deref() == params["turn"]["id"].as_str();
            return if mine {
                self.finish(&params["turn"]).await
            } else {
                Ok(())
            };
        }
        let Some(turn) = &mut self.turn else {
            return Ok(());
        };
        let item = &params["item"];
        let id = item["id"]
            .as_str()
            .or(params["itemId"].as_str())
            .unwrap_or_default();
        match method {
            "item/started" => match item["type"].as_str().unwrap_or_default() {
                "userMessage" => {
                    if let Some(message) = item["clientId"].as_str()
                        && let Some(index) = self.steers.iter().position(|known| known == message)
                    {
                        self.steers.remove(index);
                        turn.steered(message);
                    }
                }
                "agentMessage" | "reasoning" | "plan" => {}
                _ => start_item(turn, id, item),
            },
            "item/agentMessage/delta" => {
                let text = self.texts.entry(id.to_owned()).or_default();
                text.push_str(params["delta"].as_str().unwrap_or_default());
                turn.text(
                    id,
                    id,
                    "assistant_message",
                    json!({ "phase": "final_answer" }),
                    text,
                );
            }
            "item/commandExecution/outputDelta" => {
                let item = turn.item_id(params["itemId"].as_str().unwrap_or_default());
                queries::print(
                    &self.app,
                    &item,
                    params["delta"].as_str().unwrap_or_default(),
                );
            }
            "item/reasoning/summaryTextDelta" => {
                let native = thought(self.running.as_deref(), id, params["summaryIndex"].as_i64());
                let text = self.texts.entry(native.clone()).or_default();
                text.push_str(params["delta"].as_str().unwrap_or_default());
                turn.text(&native, id, "reasoning", json!({}), text);
            }
            "item/completed" => match item["type"].as_str().unwrap_or_default() {
                "userMessage" => {}
                "agentMessage" => {
                    let text = item["text"].as_str().unwrap_or_default();
                    let phase = item["phase"].as_str().unwrap_or("final_answer");
                    turn.text(id, id, "assistant_message", json!({ "phase": phase }), text);
                    turn.text_done(id, "completed", Some(text));
                    self.texts.remove(id);
                }
                "reasoning" => {
                    for (index, text) in
                        item["summary"].as_array().into_iter().flatten().enumerate()
                    {
                        let native = thought(self.running.as_deref(), id, Some(index as i64));
                        let text = text.as_str().unwrap_or_default();
                        turn.text(&native, id, "reasoning", json!({}), text);
                        turn.text_done(&native, "completed", Some(text));
                        self.texts.remove(&native);
                    }
                }
                "plan" => turn.proposed_plan(id, item["text"].as_str().unwrap_or_default()),
                _ => {
                    start_item(turn, id, item);
                    finish_item(turn, id, item);
                }
            },
            "turn/plan/updated" => {
                let steps = params["plan"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .map(|(index, step)| {
                        let status = match step["status"].as_str() {
                            Some("inProgress") => "running",
                            Some("completed") => "completed",
                            _ => "pending",
                        };
                        json!({ "id": format!("step-{}", index + 1), "text": step["step"], "status": status })
                    })
                    .collect();
                let native = format!("turn-plan:{}", self.running.as_deref().unwrap_or_default());
                turn.plan(&native, steps, false);
            }
            "thread/tokenUsage/updated" => {
                let usage = &params["tokenUsage"];
                let (last, window) = (&usage["last"], &usage["modelContextWindow"]);
                self.usage = json!({ "usedTokens": last["totalTokens"], "maxTokens": window });
                let fields = json!({ "tokenUsage": {
                    "usedTokens": last["totalTokens"], "maxTokens": window, "inputTokens": last["inputTokens"],
                    "cachedInputTokens": last["cachedInputTokens"], "outputTokens": last["outputTokens"],
                    "reasoningOutputTokens": last["reasoningOutputTokens"], "updatedAt": time::now(),
                } });
                self.totals["now"] = usage["total"].clone();
                let id = turn.id.clone();
                turn.patch("provider-turn.updated", &id, fields);
            }
            "error" if params["willRetry"] != true => self.error = Some(params["error"].clone()),
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                let command = method == "item/commandExecution/requestApproval";
                let mut fields = json!({});
                if command {
                    let text = params["command"].as_str().unwrap_or_default();
                    fields["prompt"] = match params["cwd"].as_str() {
                        Some(cwd) => format!("{text}\ncwd {cwd}"),
                        None => text.to_owned(),
                    }
                    .into();
                } else if let Some(file) = turn
                    .tool_item(id)
                    .and_then(|item| item["fileName"].as_str())
                {
                    fields["prompt"] = file.into();
                }
                if let Some(reason) = params["reason"].as_str() {
                    fields["reason"] = reason.into();
                }
                let ours = turn.ask(
                    id,
                    if command { "command" } else { "file-change" },
                    fields,
                    json!({}),
                );
                self.asks.insert(ours, message);
            }
            "item/tool/requestUserInput" => {
                let questions: Vec<Value> = params["questions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|question| {
                        json!({
                            "id": question["id"], "header": question["header"], "question": question["question"],
                            "options": question["options"].as_array().cloned().unwrap_or_default(),
                        })
                    })
                    .collect();
                let ours = turn.ask(
                    id,
                    "user_input",
                    json!({ "questions": questions }),
                    json!({}),
                );
                self.asks.insert(ours, message);
            }
            _ if !message["id"].is_null() => {
                let answer = json!({ "id": message["id"], "error": { "code": -32601, "message": "This server does not support this request." } });
                self.codex.tell(answer).await;
            }
            _ => {}
        }
        Ok(())
    }

    async fn finish(&mut self, result: &Value) -> Result<(), Failure> {
        let Some(mut turn) = self.turn.take() else {
            return Ok(());
        };
        self.running = None;
        self.asks.clear();
        self.texts.clear();
        let interrupted = self.interrupted.is_some() || result["status"] == "interrupted";
        let error = if result["error"].is_null() {
            self.error.take()
        } else {
            Some(result["error"].clone())
        };
        let failed = !interrupted && result["status"] == "failed";
        let failure = failed.then(|| {
            let error = error.unwrap_or_default();
            let info = &error["codexErrorInfo"];
            // The kind is a word, or an object with the kind as its only field.
            let code = info
                .as_str()
                .or_else(|| info.as_object()?.keys().next().map(String::as_str))
                .unwrap_or("error");
            let class = if code == "usageLimitExceeded" {
                "usage_limit"
            } else {
                "provider_error"
            };
            let mut failure = engine::failure(
                class,
                code,
                error["message"].as_str().unwrap_or("Codex failed."),
            );
            if class == "usage_limit" {
                failure["resetAt"] = Value::Null;
            }
            failure
        });
        let status = if interrupted {
            "interrupted"
        } else if failed {
            "failed"
        } else {
            "completed"
        };
        // The program counts for the whole thread, so this turn's share is what was added.
        let (before, now) = (self.totals["before"].clone(), self.totals["now"].clone());
        self.totals["before"] = now.clone();
        let added =
            |name: &str| now[name].as_i64().unwrap_or(0) - before[name].as_i64().unwrap_or(0);
        let mut used = json!({ "usageScope": "main_agent", "hasSubagents": false });
        if added("totalTokens") > 0 {
            used["usageStatus"] = if status == "completed" {
                "complete"
            } else {
                "partial"
            }
            .into();
            used["inputTokens"] = added("inputTokens").into();
            used["cachedInputTokens"] = added("cachedInputTokens").into();
            used["cacheCreationTokens"] = added("cacheWriteInputTokens").into();
            used["outputTokens"] = added("outputTokens").into();
            used["reasoningTokens"] = added("reasoningOutputTokens").into();
        } else {
            used["usageStatus"] = "unavailable".into();
        }
        // A message that Codex took but did not use before it stopped.
        for message in std::mem::take(&mut self.steers) {
            turn.steered(&message);
        }
        turn.finish(Outcome {
            status,
            failure,
            turn: json!({ "turnTokenUsage": used }),
        })
        .await
    }
}

/// Codex numbers the parts of a thought, and the original keys each part by turn, item and place.
fn thought(turn: Option<&str>, item: &str, index: Option<i64>) -> String {
    json!([
        turn.unwrap_or_default(),
        item,
        "summary",
        index.unwrap_or(0)
    ])
    .to_string()
}

/// The lines of a new file as a patch.
pub fn added(content: &str) -> String {
    let count = content.lines().count();
    let mut out = if count == 1 {
        "@@ -0,0 +1 @@\n".to_owned()
    } else {
        format!("@@ -0,0 +1,{count} @@\n")
    };
    for line in content.lines() {
        out.push('+');
        out.push_str(line);
        out.push('\n');
    }
    if !content.ends_with('\n') && !content.is_empty() {
        out.push_str("\\ No newline at end of file\n");
    }
    out
}

fn diff(change: &Value) -> String {
    let quote = |side: &str, path: &str| Value::from(format!("{side}/{path}")).to_string();
    let path = change["path"].as_str().unwrap_or_default();
    let text = change["diff"].as_str().unwrap_or_default();
    let target = change["kind"]["move_path"].as_str().unwrap_or(path);
    let (old, new) = (quote("a", path), quote("b", target));
    match change["kind"]["type"].as_str().or(change["kind"].as_str()) {
        Some("add") => format!(
            "diff --git {old} {new}\nnew file mode 100644\n--- /dev/null\n+++ {new}\n{}",
            added(text)
        ),
        Some("delete") => {
            let removed: String = added(text)
                .lines()
                .skip(1)
                .map(|line| line.replacen('+', "-", 1) + "\n")
                .collect();
            let count = text.lines().count();
            format!(
                "diff --git {old} {new}\ndeleted file mode 100644\n--- {old}\n+++ /dev/null\n@@ -1,{count} +0,0 @@\n{removed}"
            )
        }
        _ => {
            let end = if text.ends_with('\n') || text.is_empty() {
                ""
            } else {
                "\n"
            };
            format!("diff --git {old} {new}\n--- {old}\n+++ {new}\n{text}{end}")
        }
    }
}

fn start_item(turn: &mut Turn, id: &str, item: &Value) {
    let kind = item["type"].as_str().unwrap_or_default();
    match kind {
        "commandExecution" => turn.tool(
            id,
            "command_execution",
            json!({ "input": item["command"], "completionWake": "always" }),
        ),
        "fileChange" => {
            let changes: Vec<&Value> = item["changes"].as_array().into_iter().flatten().collect();
            let list: Vec<Value> = changes
                .iter()
                .map(|change| {
                    let kind = change["kind"]["type"]
                        .as_str()
                        .or(change["kind"].as_str())
                        .unwrap_or("update");
                    json!({ "path": change["path"], "operation": kind })
                })
                .collect();
            let diffs: String = changes.iter().map(|change| diff(change)).collect();
            let name = changes
                .first()
                .map_or("file".into(), |change| change["path"].clone());
            turn.tool(
                id,
                "file_change",
                json!({ "fileName": name, "changes": list, "diffStr": clip(&diffs) }),
            );
        }
        "webSearch" => {
            let query = item["query"].as_str().filter(|query| !query.is_empty());
            turn.tool(
                id,
                "web_search",
                query.map_or(json!({}), |query| json!({ "patterns": [query] })),
            );
        }
        "mcpToolCall" | "dynamicToolCall" => {
            let name = match item["server"].as_str() {
                Some(server) => format!("{server}.{}", item["tool"].as_str().unwrap_or_default()),
                None => item["tool"].as_str().unwrap_or("tool").to_owned(),
            };
            turn.tool(
                id,
                "dynamic_tool",
                json!({ "toolName": name, "input": item["arguments"] }),
            );
        }
        "imageView" => turn.tool(
            id,
            "dynamic_tool",
            json!({ "toolName": "view_image", "input": { "path": item["path"] } }),
        ),
        "collabAgentToolCall" => turn.tool(
            id,
            "dynamic_tool",
            json!({ "toolName": item["tool"], "input": { "prompt": item["prompt"] } }),
        ),
        _ => {}
    }
}

fn finish_item(turn: &mut Turn, id: &str, item: &Value) {
    let status = match item["status"].as_str() {
        Some("failed") => "failed",
        Some("declined") => "cancelled",
        _ => "completed",
    };
    let mut fields = json!({});
    if item["status"] == "declined" {
        fields["toolNonExecutionKind"] = "declined".into();
    }
    if let Some(output) = item["aggregatedOutput"].as_str() {
        fields["output"] = clip(output).into();
    }
    if !item["exitCode"].is_null() {
        fields["exitCode"] = item["exitCode"].clone();
    }
    if matches!(
        item["type"].as_str(),
        Some("mcpToolCall" | "dynamicToolCall" | "collabAgentToolCall")
    ) {
        let result = ["result", "error", "contentItems", "agentsStates"]
            .iter()
            .map(|name| &item[*name])
            .find(|value| !value.is_null());
        if let Some(result) = result {
            let text = result.to_string();
            fields["output"] = if text.len() <= 256 * 1024 {
                result.clone()
            } else {
                clip(&text).into()
            };
        }
    }
    turn.tool_done(id, status, fields);
}

/// The models an account offers and who is signed in, for the settings and the model list.
pub async fn describe(account: &Account) -> Result<(Value, Value), Value> {
    debug_assert_eq!(account.driver, CODEX);
    let codex = Codex::start(account).await?;
    let who = codex.ask("account/read", json!({})).await?;
    let models = codex.ask("model/list", json!({})).await?;
    Ok((who, models["data"].clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_full_access_runs_without_a_sandbox() {
        for runtime in ["approval-required", "something-new", ""] {
            let (approvals, _, sandbox) = permissions(runtime);
            assert_eq!(
                (approvals, sandbox["type"].as_str()),
                ("untrusted".into(), Some("readOnly"))
            );
        }
        assert_eq!(permissions("auto-accept-edits").2["type"], "workspaceWrite");
        assert_eq!(permissions("full-access").2["type"], "dangerFullAccess");
    }

    #[test]
    fn writes_patches_that_git_reads() {
        let change = json!({ "path": "/a b", "kind": { "type": "add" }, "diff": "one\ntwo\n" });
        assert_eq!(
            diff(&change),
            "diff --git \"a//a b\" \"b//a b\"\nnew file mode 100644\n--- /dev/null\n+++ \"b//a b\"\n@@ -0,0 +1,2 @@\n+one\n+two\n"
        );
        let change = json!({ "path": "/x", "kind": { "type": "update", "move_path": null }, "diff": "@@ -1 +1 @@\n-a\n+b" });
        assert!(diff(&change).ends_with("--- \"a//x\"\n+++ \"b//x\"\n@@ -1 +1 @@\n-a\n+b\n"));
        assert_eq!(
            added("one"),
            "@@ -0,0 +1 @@\n+one\n\\ No newline at end of file\n"
        );
    }
}
