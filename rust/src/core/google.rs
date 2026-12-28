use super::accounts::{self, Account, GOOGLE};
use super::program::{self, Output, Program};
use super::runs::{self, End, Plan, text};
use super::streaming::{Mode, Writing};
use super::turn::{Turn, failure};
use super::{prompt, store};
use crate::App;
use crate::db::Failure;
use crate::time;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::time::timeout;

fn models(list: &str) -> Vec<Value> {
    list.lines()
        .filter_map(|line| {
            let (slug, name) = line.split_once('\t')?;
            slug.starts_with("gemini-")
                .then(|| json!({"slug":slug,"name":name.trim(),"capabilities":null}))
        })
        .collect()
}

async fn discover(account: &Account) -> Result<Vec<Value>, Failure> {
    let mut command = program::command(&account.program()?);
    account.prepare(&mut command);
    let result = command.arg("models").kill_on_drop(true).output().await?;
    let found = models(&String::from_utf8_lossy(&result.stdout));
    if !result.status.success() || found.is_empty() {
        return Err(
            "Google returned no Gemini models. Run agy login and refresh providers.".into(),
        );
    }
    Ok(found)
}

pub async fn provider(account: &Account) -> Value {
    let mut out = json!({
        "instanceId": account.id, "driver": GOOGLE, "displayName": account.name,
        "enabled": account.enabled, "installed": false, "version": null, "status": "disabled",
        "auth": {"status":"unknown"}, "checkedAt": time::now(),
        "models": [], "slashCommands": [], "skills": [], "showInteractionModeToggle": true,
        "reportsContextWindow": false, "investigatesCheckout": true,
        "setup": {"canAuthenticate":false,"canInstall":false},
        "continuation":{"groupKey":"antigravity:default"}
    });
    if account.enabled {
        out["installed"] = json!(account.program().is_ok());
        match timeout(Duration::from_secs(20), discover(account)).await {
            Ok(Ok(found)) => {
                out["status"] = json!("ready");
                out["auth"] = json!({"status":"authenticated","label":"Google"});
                out["models"] = json!(found);
            }
            error => {
                out["status"] = json!("error");
                out["message"] = json!(match error {
                    Ok(Err(err)) => err.to_string(),
                    _ => "Google model discovery timed out.".to_owned(),
                });
            }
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

async fn event(output: &mut Output) -> Result<Value, Failure> {
    let line = output
        .next_line()
        .await?
        .ok_or("Google closed the conversation unexpectedly. Check agy login.")?;
    Ok(serde_json::from_str(&line)?)
}

pub async fn begin(app: &App, plan: &Plan) -> Result<Arc<Session>, Failure> {
    let account = accounts::find(app, &plan.turn.instance).ok_or(accounts::GONE)?;
    let mut command = program::command(&account.program()?);
    account.prepare(&mut command);
    let model = text(&plan.run["modelSelection"], "model");
    if !model.starts_with("gemini-") {
        return Err("Choose a Gemini model for Google.".into());
    }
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
    if let Some(native) = plan.native_thread() {
        command.args(["--conversation", native]);
    }
    let (mut program, mut output) = Program::start(command)?;
    let initialized = timeout(Duration::from_secs(45), event(&mut output)).await;
    let init = match initialized {
        Ok(Ok(value)) if value["event"] == "init" => value,
        other => {
            program.kill().await;
            return Err(match other {
                Ok(Ok(value)) => text(&value["result"], "error").to_owned().into(),
                Ok(Err(error)) => error,
                _ => "Google took too long to start.".into(),
            });
        }
    };
    let mut plan = plan.clone();
    plan.without_copy();
    let prepared = prepare(app, &plan, &init).await;
    let message = match prepared {
        Ok(message) => message,
        Err(error) => {
            program.kill().await;
            return Err(error);
        }
    };
    program.send_last(&json!({"event":"user","message":{"role":"user","content":message}}));
    let session = Arc::new(Session {
        instance: account.id,
        program,
        stopped: AtomicBool::new(false),
    });
    let active = session.clone();
    let app = app.clone();
    tokio::spawn(async move {
        let turn = &plan.turn;
        let mut writing = Writing::new(format!("{}:reply", turn.native), Mode::of(&app));
        let result = listen(&app, turn, &mut output, &mut writing).await;
        if result.is_err() || active.program.exit_code().await.is_none() {
            active.program.kill().await;
        }
        let (status, problem) = if active.stopped.load(Ordering::Acquire) {
            ("interrupted", None)
        } else if let Err(error) = result {
            ("failed", Some(failure("unknown", None, &error.to_string())))
        } else {
            ("completed", None)
        };
        let events = if writing.text().is_empty() {
            Vec::new()
        } else {
            turn.reply(
                &writing.native,
                writing.text(),
                status,
                &writing.started,
                &json!({}),
            )
        };
        let end = End {
            status,
            failure: problem,
            turn: json!({}),
            conversation: json!({}),
        };
        if runs::finish(&app, turn, end, events).await.is_err() {
            eprintln!("Could not store the end of a Google turn");
        }
    });
    Ok(session)
}

async fn prepare(app: &App, plan: &Plan, init: &Value) -> Result<String, Failure> {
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
    let about = prompt::about_this_app("Google Antigravity");
    let body = before.note + &before.earlier.before(&message.text);
    let turn = &plan.turn;
    let now = time::now();
    let session = json!({
        "id":turn.session,"driver":GOOGLE,"providerInstanceId":turn.instance,"status":"ready",
        "cwd":turn.cwd,"model":plan.run["modelSelection"]["model"],"lastError":null,
        "capabilities":{},"startupPhase":if plan.native_thread().is_some(){"resume"}else{"launch"},
        "createdAt":now,"updatedAt":now
    });
    let mut events = runs::running(plan, native, Some(session), &json!({}));
    events.push(turn.record(&json!({})));
    events.extend(before.earlier.delivered(native, "inline", &turn.run_meta()));
    runs::store_running(app, plan, native, events).await?;
    Ok(format!("{about}\n{computer}\n{body}"))
}

async fn listen(
    app: &App,
    turn: &Turn,
    output: &mut Output,
    writing: &mut Writing,
) -> Result<(), Failure> {
    let (native, started) = (writing.native.clone(), writing.started.clone());
    loop {
        let value = event(output).await?;
        let step = &value["step_update"];
        if value["event"] == "step_update" && step["step_type"] == "agent_response" {
            if let Some(shown) = writing.add(text(step, "text_delta")) {
                store(
                    app,
                    &turn.thread,
                    turn.reply(&native, shown, "running", &started, &json!({})),
                )
                .await?;
            }
        } else if value["event"] == "result" {
            let result = &value["result"];
            if result["status"] != "SUCCESS" {
                return Err(result["error"]
                    .as_str()
                    .unwrap_or("Google could not complete the turn.")
                    .to_owned()
                    .into());
            }
            if writing.text().is_empty() {
                writing.add(text(result, "response"));
            }
            return Ok(());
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
    }
}
