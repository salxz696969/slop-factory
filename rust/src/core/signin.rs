//! Signing in to an account and out of it, from Settings. As `ProviderAuthService.ts`,
//! `providerAuthFlow.ts`, `ClaudeAuth.ts` and `CodexCliAuth.ts`: the agent's own program does it and
//! keeps what it gets. Nothing of that is read, stored or printed here.

mod others;

use super::accounts::{self, Account, CLAUDE, CODEX};
use super::program::{self, Output, Program};
use super::runs::text;
use super::turn::merge;
use crate::App;
use crate::db::Failure;
use crate::extra::process;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use crate::time;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch};

const LIMIT: Duration = Duration::from_secs(5 * 60);
const SHORT: Duration = Duration::from_secs(30);
const LONGEST_CODE: usize = 4096;

/// What went wrong, in words for the person.
type Said<T> = Result<T, String>;

/// What a person gave: a code or a key. Never printed.
struct Answer {
    text: String,
    taken: oneshot::Sender<Said<()>>,
}

struct Flow {
    id: String,
    owner: String,
    ends: i64,
    answers: mpsc::UnboundedSender<Answer>,
    task: tokio::task::AbortHandle,
}

/// What windows see. Only the one that began sees the links.
#[derive(Clone)]
struct Shown {
    owner: Option<String>,
    state: Value,
    /// The account was signed out when the last try began.
    was_out: bool,
}

struct SignIn {
    shown: watch::Sender<Shown>,
    flow: Mutex<Option<Flow>>,
    /// Set while a sign-out works.
    leaving: Mutex<bool>,
}

#[derive(Default)]
pub struct SignIns {
    all: Mutex<HashMap<String, Arc<SignIn>>>,
    /// One change of a sign-in at a time, because accounts can share one.
    changing: tokio::sync::Mutex<()>,
}

fn held<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|held| held.into_inner())
}

fn methods(app: &App, account: &Account) -> Value {
    if accounts::speaks_acp(account.driver) {
        others::methods(app, account)
    } else if account.driver == CLAUDE {
        json!([
            { "id": "claudeai", "name": "Claude subscription", "type": "agent",
              "description": "Use a Claude Pro, Max, Team, or Enterprise plan." },
            { "id": "console", "name": "Anthropic Console", "type": "agent",
              "description": "Use API usage billing from an Anthropic Console account." },
            { "id": "sso", "name": "Single sign-on", "type": "agent",
              "description": "Use your organization's SSO." },
        ])
    } else {
        json!([
            { "id": "chatgpt", "name": "ChatGPT account", "description": null, "type": "agent" },
            { "id": "apiKey", "name": "API key", "description": null, "type": "credentials" },
        ])
    }
}

fn idle(app: &App, account: &Account) -> Value {
    json!({
        "instanceId": account.id, "phase": "idle", "flowId": null, "authorizationUrl": null,
        "expiresAt": null, "message": null, "interaction": null, "credentialOwner": "provider",
        "methods": methods(app, account),
    })
}

/// Whether an account signs in with its own program. One that ChatGPT looks after does not.
pub fn is_own(app: &App, account: &Account) -> bool {
    if accounts::speaks_acp(account.driver) {
        return others::can(app, account);
    }
    let settings = app.settings.get();
    settings["providerInstances"][&account.id]["config"]["setupMode"] != "managed"
}

pub fn register(registry: &mut Registry) {
    registry.share(Arc::new(SignIns::default()));
    let scope = "providers:manage";
    registry.lasting("provider.auth.start", scope, |call| async move {
        reply(&call, "start", start(&call).await)
    });
    registry.lasting("provider.auth.respond", scope, |call| async move {
        reply(&call, "respond", respond(&call).await)
    });
    registry.lasting("provider.auth.complete", scope, |call| async move {
        reply(&call, "complete", complete(&call).await)
    });
    registry.lasting("provider.auth.cancel", scope, |call| async move {
        reply(&call, "cancel", cancel(&call).await)
    });
    registry.lasting("provider.auth.logout", scope, |call| async move {
        reply(&call, "logout", logout(&call).await)
    });
    registry.method("provider.auth.removeMethod", scope, |call| async move {
        let no = "This provider does not support removing saved sign-in methods.";
        reply(&call, "removeMethod", Err(no.to_owned()))
    });
    registry.method("provider.auth.subscribe", scope, follow);
}

const NOT_ACTIVE: &str = "This sign-in is no longer active in this client.";

fn reply(call: &Call, operation: &str, outcome: Said<Value>) -> Outcome {
    Ok(outcome.map(|state| state.to_string()).map_err(|detail| {
        // The original finds this out in the part that all answers share.
        let operation = if detail == NOT_ACTIVE {
            "respond"
        } else {
            operation
        };
        failed(json!({
            "_tag": "ProviderSetupError", "instanceId": call.payload["instanceId"],
            "operation": operation, "detail": detail,
        }))
    }))
}

fn account(call: &Call) -> Said<(Account, Arc<SignIn>)> {
    let account = accounts::find(&call.app, &call.text("instanceId"))
        .ok_or("This provider instance is no longer available.")?;
    if !is_own(&call.app, &account) {
        return Err("This provider does not support sign-in in Slop Factory.".to_owned());
    }
    let sign_in = known(&call.app, &account);
    Ok((account, sign_in))
}

fn known(app: &App, account: &Account) -> Arc<SignIn> {
    let sign_ins = app.shared::<SignIns>();
    let mut all = held(&sign_ins.all);
    let known = all.entry(account.id.clone()).or_insert_with(|| {
        Arc::new(SignIn {
            shown: watch::Sender::new(Shown {
                owner: None,
                state: idle(app, account),
                was_out: false,
            }),
            flow: Mutex::default(),
            leaving: Mutex::default(),
        })
    });
    known.clone()
}

impl SignIn {
    fn is_busy(&self) -> bool {
        held(&self.flow).is_some() || *held(&self.leaving)
    }

    /// Changes what is shown, as long as this try is the current one.
    fn publish(&self, flow: &str, fields: &Value) {
        let current = held(&self.flow);
        if current.as_ref().is_some_and(|current| current.id == flow) {
            self.shown
                .send_modify(|shown| merge(&mut shown.state, fields));
        }
    }

    fn state(&self) -> Value {
        self.shown.borrow().state.clone()
    }

    /// Hands an answer to the try that waits for it.
    async fn answer(&self, call: &Call, kind: &str, text: String) -> Said<Value> {
        let (taken, wait) = oneshot::channel();
        {
            let flow = held(&self.flow);
            let flow = flow.as_ref().filter(|flow| {
                flow.owner == call.session.id
                    && call.payload["flowId"] == flow.id.as_str()
                    && time::now_ms() < flow.ends
            });
            let flow = flow.ok_or(NOT_ACTIVE)?;
            let state = self.state();
            let interaction = &state["interaction"];
            let fits = match kind {
                "complete" => interaction["acceptsCallback"] == true,
                kind => {
                    interaction["type"] == kind
                        && interaction["id"] == call.payload["interactionId"]
                }
            };
            if !fits || flow.answers.send(Answer { text, taken }).is_err() {
                return Err(if kind == "complete" {
                    "This sign-in does not accept a redirect URL."
                } else {
                    "This sign-in interaction is no longer available."
                }
                .to_owned());
            }
        }
        match wait.await {
            Ok(outcome) => outcome.map(|()| self.state()),
            Err(_) => Err(NOT_ACTIVE.to_owned()),
        }
    }
}

/// The accounts that use the same sign-in, with this one.
fn sharing(app: &App, account: &Account) -> Vec<Account> {
    let home = account.home_folder();
    let same = |other: &Account| {
        other.driver == account.driver && other.home_folder() == home && is_own(app, other)
    };
    accounts::known(app).into_iter().filter(same).collect()
}

fn check_others(app: &App, account: &Account) -> Said<()> {
    let others = sharing(app, account);
    let sign_ins = app.shared::<SignIns>();
    let all = held(&sign_ins.all);
    let busy = |other: &Account| {
        other.id != account.id && all.get(&other.id).is_some_and(|other| other.is_busy())
    };
    if others.iter().any(busy) {
        return Err(
            "Another provider instance is changing this shared sign-in. Finish or cancel it first."
                .to_owned(),
        );
    }
    Ok(())
}

async fn start(call: &Call) -> Said<Value> {
    let app = &call.app;
    let sign_ins = app.shared::<SignIns>();
    let _alone = sign_ins.changing.lock().await;
    let (account, sign_in) = account(call)?;
    check_others(app, &account)?;
    if let Some(flow) = held(&sign_in.flow).as_ref()
        && flow.owner == call.session.id
    {
        return Ok(sign_in.state());
    }
    if sign_in.is_busy() {
        return Err("Provider setup is already in progress.".to_owned());
    }
    let id = time::uuid();
    let ends = time::now_ms() + LIMIT.as_millis() as i64;
    let mut state = idle(app, &account);
    merge(
        &mut state,
        &json!({
            "phase": "starting", "flowId": id, "expiresAt": time::iso(ends),
            "message": "Starting sign-in.",
        }),
    );
    let (answers, heard) = mpsc::unbounded_channel();
    let method = match call.payload["methodId"].as_str() {
        Some(method) => method.to_owned(),
        None if account.driver == CLAUDE => "claudeai".to_owned(),
        None if account.driver == CODEX => "chatgpt".to_owned(),
        None => text(&methods(app, &account)[0], "id").to_owned(),
    };
    let was_out = super::providers::is_signed_out(app, &account.id);
    let mut current = held(&sign_in.flow);
    let work = work(Try {
        app: app.clone(),
        account,
        sign_in: sign_in.clone(),
        id: id.clone(),
        method,
        here: call.payload["callbackMode"] == "server",
        answers: heard,
    });
    *current = Some(Flow {
        id,
        owner: call.session.id.clone(),
        ends,
        answers,
        task: tokio::spawn(work).abort_handle(),
    });
    sign_in.shown.send_replace(Shown {
        owner: Some(call.session.id.clone()),
        state: state.clone(),
        was_out,
    });
    Ok(state)
}

async fn respond(call: &Call) -> Said<Value> {
    let (_, sign_in) = account(call)?;
    let response = &call.payload["response"];
    let kind = text(response, "type").to_owned();
    let key = text(&response["values"], "apiKey").trim().to_owned();
    sign_in.answer(call, &kind, key).await
}

async fn complete(call: &Call) -> Said<Value> {
    let (_, sign_in) = account(call)?;
    let code = call.text("callbackUrl");
    sign_in.answer(call, "complete", code).await
}

async fn cancel(call: &Call) -> Said<Value> {
    let (account, sign_in) = account(call)?;
    let flow = {
        let mut current = held(&sign_in.flow);
        let asked = call.payload["flowId"].as_str();
        let is_mine =
            |flow: &&mut Flow| flow.owner == call.session.id && Some(flow.id.as_str()) == asked;
        if current.as_mut().filter(is_mine).is_none() {
            return Err(NOT_ACTIVE.to_owned());
        }
        sign_in.shown.send_modify(|shown| {
            merge(
                &mut shown.state,
                &json!({
                    "phase": "cancelled", "interaction": null, "authorizationUrl": null,
                    "expiresAt": null, "message": "Sign-in cancelled.",
                }),
            );
        });
        current.take()
    };
    if let Some(flow) = flow {
        flow.task.abort();
    }
    // The program can have saved an account before it ended.
    let app = call.app.clone();
    tokio::spawn(async move { super::providers::look_again(&app, &account.id).await });
    Ok(sign_in.state())
}

async fn logout(call: &Call) -> Said<Value> {
    let app = &call.app;
    let sign_ins = app.shared::<SignIns>();
    let _alone = sign_ins.changing.lock().await;
    let (account, sign_in) = account(call)?;
    check_others(app, &account)?;
    *held(&sign_in.leaving) = true;
    if let Some(flow) = held(&sign_in.flow).take() {
        flow.task.abort();
    }
    stop_agents(app, &account).await;
    let outcome = match account.driver {
        CLAUDE => claude_logout(&account).await,
        CODEX => codex_logout(&account).await,
        _ => others::sign_out(&account).await,
    };
    look_at_all(app, &account).await;
    let mut state = idle(app, &account);
    let done = json!({ "message": match (&outcome, account.driver) {
        (Err(_), _) => "Could not sign out. Try again.".to_owned(),
        (_, CLAUDE) => "Signed out of Claude Code.".to_owned(),
        _ => format!("Signed out of {}.", account.agent_name()),
    }});
    merge(&mut state, &done);
    if outcome.is_err() {
        state["phase"] = json!("failed");
    }
    sign_in.shown.send_replace(Shown {
        owner: None,
        state: state.clone(),
        was_out: false,
    });
    *held(&sign_in.leaving) = false;
    outcome.map(|()| state)
}

/// What a running agent knows of its account is old now.
async fn stop_agents(app: &App, account: &Account) {
    let all = sharing(app, account);
    let ids: Vec<String> = all.iter().map(|one| one.id.clone()).collect();
    super::leave(app, &ids).await;
    for other in all.iter().filter(|other| other.id != account.id) {
        let sign_in = known(app, other);
        if !sign_in.is_busy() {
            let mut state = idle(app, other);
            state["message"] = json!("This provider's shared sign-in changed.");
            sign_in.shown.send_replace(Shown {
                owner: None,
                state,
                was_out: false,
            });
        }
    }
}

async fn look_at_all(app: &App, account: &Account) {
    let all = sharing(app, account);
    let looks = all
        .iter()
        .map(|one| super::providers::look_again(app, &one.id));
    futures_util::future::join_all(looks).await;
}

/// Shows the state to one window, and each change of it.
async fn follow(call: Call) -> Outcome {
    let (_, sign_in) = match account(&call) {
        Ok(found) => found,
        Err(detail) => return reply(&call, "subscribe", Err(detail)),
    };
    let mut shown = sign_in.shown.subscribe();
    let mut providers = call.app.config.listen();
    let mut last = Value::Null;
    loop {
        let now = shown.borrow_and_update().clone();
        let mut state = now.state;
        if now
            .owner
            .as_ref()
            .is_some_and(|owner| *owner != call.session.id)
        {
            merge(
                &mut state,
                &json!({ "flowId": null, "authorizationUrl": null, "interaction": null, "expiresAt": null }),
            );
            if held(&sign_in.flow).is_some() {
                state["message"] = json!("Sign-in is in progress in another client.");
            }
        }
        // Somebody signed in another way since, so that this try failed says nothing any more.
        if matches!(text(&state, "phase"), "failed" | "cancelled")
            && now.was_out
            && super::providers::is_signed_in(&call.app, text(&call.payload, "instanceId"))
        {
            merge(
                &mut state,
                &json!({ "phase": "idle", "flowId": null, "message": null }),
            );
        }
        if state != last {
            if !call.reply.chunk(&state.to_string()).await {
                break;
            }
            last = state;
        }
        tokio::select! {
            changed = shown.changed() => if changed.is_err() { break },
            _ = providers.recv() => {}
        }
    }
    Ok(Ok("null".to_owned()))
}

/// One try to sign in.
struct Try {
    app: App,
    account: Account,
    sign_in: Arc<SignIn>,
    id: String,
    method: String,
    /// The browser is on this computer, so a page can come back to it.
    here: bool,
    answers: mpsc::UnboundedReceiver<Answer>,
}

async fn work(mut one: Try) {
    let outcome = tokio::time::timeout(LIMIT, one.sign_in()).await;
    let outcome = outcome.unwrap_or_else(|_| Err("Sign-in expired. Start again.".to_owned()));
    let (phase, message) = match &outcome {
        Ok(()) => ("succeeded", "Sign-in complete."),
        Err(message) => ("failed", message.as_str()),
    };
    one.sign_in.publish(
        &one.id,
        &json!({
            "phase": phase, "interaction": null, "authorizationUrl": null, "expiresAt": null,
            "message": message,
        }),
    );
    let mut current = held(&one.sign_in.flow);
    if current.as_ref().is_some_and(|flow| flow.id == one.id) {
        *current = None;
    }
}

/// A program for one sign-in, with all it started. It ends when nobody waits for it any more.
struct Running {
    program: Option<Program>,
    /// What to tell it before that.
    farewell: Option<Value>,
}

impl Running {
    fn start(command: tokio::process::Command) -> Result<(Self, Output), Failure> {
        let (program, output) = Program::start(command)?;
        let running = Running {
            program: Some(program),
            farewell: None,
        };
        Ok((running, output))
    }

    fn program(&self) -> &Program {
        self.program.as_ref().expect("there until it is dropped")
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let Some(program) = self.program.take() else {
            return;
        };
        let farewell = self.farewell.take();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                if let Some(farewell) = farewell {
                    program.send(&farewell);
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                program.kill().await;
            });
        }
    }
}

impl Try {
    async fn sign_in(&mut self) -> Said<()> {
        let all = methods(&self.app, &self.account);
        let known = |all: &Vec<Value>| all.iter().any(|one| one["id"] == self.method.as_str());
        if !all.as_array().is_some_and(known) {
            return Err("The provider did not advertise this sign-in method.".to_owned());
        }
        stop_agents(&self.app, &self.account).await;
        match self.account.driver {
            CODEX => self.codex().await,
            CLAUDE => self.claude().await,
            _ => self.other().await,
        }
    }

    fn ask(&self, interaction: &Value) {
        self.sign_in.publish(
            &self.id,
            &json!({
                "phase": "waiting", "interaction": interaction, "authorizationUrl": interaction["url"],
                "message": "Complete sign-in to continue.",
            }),
        );
    }

    fn checking(&self) {
        self.sign_in.publish(
            &self.id,
            &json!({
                "phase": "verifying", "interaction": null, "authorizationUrl": null,
                "message": "Checking provider sign-in.",
            }),
        );
    }

    /// Claude shows a page, and the person brings back the code that it gives. On this computer the
    /// page can come back by itself, when the program names the one that it would have opened.
    async fn claude(&mut self) -> Said<()> {
        const NOT_READY: &str = "Could not prepare Claude Code sign-in.";
        let program = self.account.program()?;
        let folder = Folder::new().map_err(|_| NOT_READY)?;
        let opened = folder.0.join("url");
        let mut command = program::command(&program);
        self.account.prepare(&mut command);
        command
            .args(["auth", "login", &format!("--{}", self.method)])
            .current_dir(&folder.0)
            // Claude takes this for "no browser" and only prints the address.
            .env("BROWSER", "true");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let helper = folder.0.join("browser");
            let script = "#!/bin/sh\ncd \"$(dirname \"$0\")\" && printf '%s\\n' \"$@\" > url.partial && mv url.partial url\n";
            std::fs::write(&helper, script)
                .and_then(|()| {
                    let mode = std::fs::Permissions::from_mode(0o700);
                    std::fs::set_permissions(&helper, mode)
                })
                .map_err(|_| NOT_READY)?;
            command.env("BROWSER", &helper);
        }
        let (running, mut output) =
            Running::start(command).map_err(|_| "Could not start Claude Code sign-in.")?;
        let read = |path: &PathBuf| {
            let text = std::fs::read_to_string(path).ok()?;
            text.lines().find_map(claude_page).map(str::to_owned)
        };
        let printed = loop {
            let opened = async {
                loop {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    if self.here
                        && let Some(page) = read(&opened)
                    {
                        break page;
                    }
                }
            };
            tokio::select! {
                page = opened => break page,
                line = output.next_line() => match line {
                    Ok(Some(line)) => if let Some(page) = page_in(&line) { break page },
                    _ => return Err("Claude Code stopped before it showed a sign-in link.".to_owned()),
                },
            }
        };
        let mut page = printed;
        if self.here && cfg!(unix) && read(&opened).is_none() {
            // It prints the address a moment before it opens the page.
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        let mut comes_back = false;
        if self.here
            && let Some(opened) = read(&opened)
        {
            comes_back = comes_back_here(&opened);
            page = opened;
        }
        self.ask(&json!({
            "type": "browser", "id": self.id, "url": page, "requiresConsent": false,
            "acceptsCallback": !comes_back, "callbackKind": "code",
        }));
        let mut sent = false;
        loop {
            tokio::select! {
                line = output.next_line() => if !matches!(line, Ok(Some(_))) { break },
                Some(answer) = self.answers.recv() => {
                    let code = answer.text.trim();
                    let outcome = if sent {
                        Err("A code was already sent. Start sign-in again to retry.".to_owned())
                    } else if code.is_empty() || code.len() > LONGEST_CODE || code.contains(char::is_whitespace) {
                        Err("Paste the code that claude.ai shows, then try again.".to_owned())
                    } else {
                        sent = true;
                        running.program().write(code);
                        self.checking();
                        Ok(())
                    };
                    let _ = answer.taken.send(outcome);
                }
            }
        }
        let code = running.program().exit_code().await;
        self.checking();
        look_at_all(&self.app, &self.account).await;
        if code != Some(0) {
            return Err("Claude Code could not finish sign-in. Start sign-in again.".to_owned());
        }
        if !claude_is_in(&self.account).await {
            return Err(
                "Claude Code did not report a signed-in account. Start sign-in again.".to_owned(),
            );
        }
        Ok(())
    }

    async fn codex(&mut self) -> Said<()> {
        const STOPPED: &str = "Codex stopped before sign-in finished. Start again.";
        let mut codex = Codex::open(&self.account).await?;
        if self.method == "apiKey" {
            self.ask(&json!({
                "type": "credentials", "id": "apiKey",
                "fields": [{ "name": "apiKey", "label": "OpenAI API key", "secret": true }],
            }));
            let key = loop {
                tokio::select! {
                    message = codex.next() => { message.ok_or(STOPPED)?; }
                    Some(answer) = self.answers.recv() => {
                        if answer.text.is_empty() {
                            let _ = answer.taken.send(Err("Enter an OpenAI API key.".to_owned()));
                            continue;
                        }
                        let _ = answer.taken.send(Ok(()));
                        break answer.text;
                    }
                }
            };
            let login = json!({ "type": "apiKey", "apiKey": key });
            if codex.ask("account/login/start", login).await.is_err() {
                return Err("Codex did not accept the API key.".to_owned());
            }
            return self.confirm(&mut codex).await;
        }
        let how = if self.here {
            "chatgpt"
        } else {
            "chatgptDeviceCode"
        };
        let started = codex
            .ask("account/login/start", json!({ "type": how }))
            .await
            .map_err(|message| codex_refused(&message))?;
        let login = text(&started, "loginId").to_owned();
        codex.running.farewell = Some(json!({
            "id": 99, "method": "account/login/cancel", "params": { "loginId": login },
        }));
        let page = |name: &str| {
            let page = text(&started, name);
            let is_page = page.starts_with("https://") || page.starts_with("http://");
            is_page
                .then(|| page.to_owned())
                .ok_or("Codex returned an invalid sign-in link.")
        };
        match text(&started, "type") {
            "chatgpt" => self.ask(&json!({
                "type": "browser", "id": "browser", "url": page("authUrl")?,
                "requiresConsent": false, "acceptsCallback": false,
            })),
            "chatgptDeviceCode" => {
                let code = text(&started, "userCode").trim();
                if code.is_empty() || code.len() > 256 {
                    return Err("Codex returned an invalid device code.".to_owned());
                }
                self.ask(&json!({
                    "type": "deviceCode", "id": "deviceCode", "url": page("verificationUrl")?, "userCode": code,
                }));
            }
            _ => return Err("Codex returned an unexpected sign-in response.".to_owned()),
        }
        let done = loop {
            let message = match codex.early.pop() {
                Some(message) => message,
                None => codex.next().await.ok_or(STOPPED)?,
            };
            let params = &message["params"];
            if message["method"] == "account/login/completed" && params["loginId"] == login.as_str()
            {
                break params.clone();
            }
        };
        codex.running.farewell = None;
        if done["success"] != true {
            return Err(codex_refused(text(&done, "error")));
        }
        self.confirm(&mut codex).await
    }

    async fn confirm(&self, codex: &mut Codex) -> Said<()> {
        self.checking();
        let read = codex
            .ask("account/read", json!({ "refreshToken": false }))
            .await
            .map_err(|_| "Codex could not confirm the sign-in. Try again.")?;
        if !read["account"].is_object() {
            return Err("Codex did not report a signed-in account. Start again.".to_owned());
        }
        look_at_all(&self.app, &self.account).await;
        Ok(())
    }
}

/// An empty folder that goes away again.
struct Folder(PathBuf);

impl Folder {
    fn new() -> std::io::Result<Self> {
        let folder = std::env::temp_dir().join(format!("slop-claude-login-{}", time::uuid()));
        std::fs::create_dir(&folder)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700))?;
        }
        Ok(Folder(folder))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A page of Claude to sign in on. Any other address is not shown.
fn claude_page(address: &str) -> Option<&str> {
    let address = address.trim();
    if address.len() > 16_384 || address.contains(char::is_whitespace) {
        return None;
    }
    let parsed: axum::http::Uri = address.parse().ok()?;
    let host = parsed.host()?;
    let ours = ["claude.ai", "claude.com", "anthropic.com"]
        .iter()
        .any(|own| {
            host == *own
                || host
                    .strip_suffix(own)
                    .is_some_and(|rest| rest.ends_with('.'))
        });
    let plain = !parsed.authority()?.as_str().contains('@');
    (parsed.scheme_str() == Some("https") && ours && plain).then_some(address)
}

/// The first such page in a line of a program, which can hold colors and links of a terminal.
fn page_in(line: &str) -> Option<String> {
    static MARKS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new("\u{1b}(?:\\][^\u{7}\u{1b}]*(?:\u{7}|\u{1b}\\\\)|\\[[0-9;?]*[ -/]*[@-~])")
            .expect("a valid expression")
    });
    let plain = MARKS.replace_all(line, "");
    plain
        .match_indices("https://")
        .filter_map(|(at, _)| plain[at..].split_whitespace().next())
        .find_map(|word| {
            let word = word.trim_end_matches(|letter| ".,;:!?)>]\"'".contains(letter));
            claude_page(word).map(str::to_owned)
        })
}

/// Whether the page ends on this computer, so that nobody has to paste a code.
fn comes_back_here(page: &str) -> bool {
    let query = page.split_once('?').map_or("", |(_, query)| query);
    let target = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("redirect_uri="));
    let target = target.map(|target| target.replace("%3A", ":").replace("%2F", "/"));
    let target = target.map(|target| target.replace("%3a", ":").replace("%2f", "/"));
    let target = target.and_then(|target| target.parse::<axum::http::Uri>().ok());
    target.is_some_and(|target| {
        target.scheme_str() == Some("http")
            && matches!(
                target.host(),
                Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
            )
    })
}

/// Runs a short `claude auth` command: its exit code and what it printed.
async fn claude_auth(account: &Account, words: &[&str]) -> Option<(Option<i32>, String)> {
    let program = account.program().ok()?;
    let mut command = program::command(&program);
    account.prepare(&mut command);
    command
        .arg("auth")
        .args(words)
        .current_dir(std::env::home_dir()?);
    let limits = process::Limits {
        time: SHORT,
        bytes: 64 * 1024,
    };
    let done = process::run_whole(command, None, limits).await.ok()??;
    Some((done.code, done.text()))
}

async fn claude_is_in(account: &Account) -> bool {
    let answer = claude_auth(account, &["status", "--json"]).await;
    answer.is_some_and(|(code, said)| {
        let said: Value = serde_json::from_str(&said).unwrap_or_default();
        code == Some(0) && said["loggedIn"] == true
    })
}

async fn claude_logout(account: &Account) -> Said<()> {
    match claude_auth(account, &["logout"]).await {
        Some((Some(0), _)) => Ok(()),
        _ => Err("Could not sign out of Claude Code.".to_owned()),
    }
}

/// `codex app-server`, only for a sign-in.
struct Codex {
    running: Running,
    output: Output,
    next: i64,
    /// What it said while something else was asked.
    early: Vec<Value>,
}

impl Codex {
    async fn open(account: &Account) -> Said<Self> {
        const NO_START: &str = "Could not start Codex. Try again.";
        let program = account
            .program()
            .map_err(|_| "Codex is not installed. Install Codex, then sign in.")?;
        let mut command = program::command(&program);
        command.arg("app-server").args(&account.arguments);
        account.prepare(&mut command);
        let (running, output) = Running::start(command).map_err(|_| NO_START)?;
        let mut codex = Codex {
            running,
            output,
            next: 1,
            early: Vec::new(),
        };
        let hello = json!({
            "capabilities": { "experimentalApi": true },
            "clientInfo": { "name": "Slop Factory", "title": "Slop Factory", "version": env!("CARGO_PKG_VERSION") },
        });
        let ready = tokio::time::timeout(SHORT, codex.ask("initialize", hello)).await;
        ready.map_err(|_| NO_START)?.map_err(|_| NO_START)?;
        let ready = json!({ "method": "initialized" });
        codex.running.program().send(&ready);
        Ok(codex)
    }

    async fn next(&mut self) -> Option<Value> {
        loop {
            let line = self.output.next_line().await.ok()??;
            if let Ok(message) = serde_json::from_str(&line) {
                return Some(message);
            }
        }
    }

    /// The error is the text of Codex, which can name what was sent. It is not shown as it is.
    async fn ask(&mut self, method: &str, params: Value) -> Said<Value> {
        let id = self.next;
        self.next += 1;
        let ask = json!({ "id": id, "method": method, "params": params });
        self.running.program().send(&ask);
        loop {
            let mut message = self.next().await.ok_or("Codex ended.")?;
            if message["id"] != id || !message["method"].is_null() {
                self.early.push(message);
            } else if message["error"].is_null() {
                return Ok(message["result"].take());
            } else {
                return Err(text(&message["error"], "message").to_owned());
            }
        }
    }
}

/// One question to a Codex that is started only for it.
pub async fn ask_codex(account: &Account, method: &str, params: Value) -> Said<Value> {
    Codex::open(account).await?.ask(method, params).await
}

fn codex_refused(message: &str) -> String {
    let message = message.to_lowercase();
    let off = message.contains("device code login is not enabled")
        || [
            "device code request failed with status 403",
            "device code request failed with status 404",
        ]
        .iter()
        .any(|words| message.contains(words));
    if off {
        "ChatGPT refused device code sign-in. Turn on device code sign-in for Codex in ChatGPT security settings, or use an API key."
    } else {
        "Codex could not finish ChatGPT sign-in. Start again."
    }
    .to_owned()
}

async fn codex_logout(account: &Account) -> Said<()> {
    let work = async {
        let mut codex = Codex::open(account).await?;
        let done = codex.ask("account/logout", Value::Null).await;
        done.map(|_| ())
            .map_err(|_| "Codex could not sign out. Try again.".to_owned())
    };
    tokio::time::timeout(SHORT, work)
        .await
        .unwrap_or_else(|_| Err("Codex did not finish signing out in time.".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_only_pages_of_claude() {
        let line = "\u{1b}[1mOpen\u{1b}[0m \u{1b}]8;;https://claude.ai/oauth?a=1\u{7}https://claude.ai/oauth?a=1\u{1b}]8;;\u{7}.";
        assert_eq!(
            page_in(line).as_deref(),
            Some("https://claude.ai/oauth?a=1")
        );
        assert_eq!(
            page_in("see https://platform.claude.com/x, or not").as_deref(),
            Some("https://platform.claude.com/x")
        );
        for other in [
            "https://notclaude.ai/x",
            "https://claude.ai.example.com/",
            "https://me@claude.ai/",
            "http://claude.ai/",
        ] {
            assert_eq!(page_in(other), None, "{other}");
        }
        let back =
            |to: &str| comes_back_here(&format!("https://claude.ai/a?x=1&redirect_uri={to}&y=2"));
        assert!(back("http%3A%2F%2Flocalhost%3A54545%2Fcallback"));
        assert!(
            !back("https%3A%2F%2Fplatform.claude.com%2Fcallback")
                && !comes_back_here("https://claude.ai/")
        );
    }
}
