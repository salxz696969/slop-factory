//! The MCPs that Claude brings itself: the connectors of its account on claude.ai, and those that were added in
//! Claude Code. The app does not keep them. It asks Claude which there are, and lets the person sign in to one.

use crate::App;
use crate::core::accounts::{self, Account};
use crate::core::program::{Output, Program};
use crate::core::providers;
use crate::db::Failure;
use crate::registry::{Call, Registry};
use crate::rpc::failed;
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// The connectors of claude.ai are in the list only after a moment.
const SETTLES: Duration = Duration::from_millis(2500);
const LONGEST_LOOK: Duration = Duration::from_secs(15);
/// How long the page in the browser can be open.
const LONGEST_SIGN_IN: Duration = Duration::from_secs(300);
const AGAIN: Duration = Duration::from_millis(500);

type SignIns = Mutex<BTreeMap<(String, String), watch::Receiver<Option<Result<(), String>>>>>;

fn text<'a>(value: &'a Value, field: &str) -> &'a str {
    value[field].as_str().unwrap_or_default()
}

/// What a window gets of one. Its address and its keys stay here. `None` for those of the app and of Claude Code.
fn for_window(server: &Value) -> Option<Value> {
    let (name, scope) = (text(server, "name"), text(server, "scope"));
    if name.is_empty() || scope == "dynamic" {
        return None;
    }
    let tools = server["tools"].as_array().map_or(0, Vec::len);
    Some(json!({
        "name": name, "title": name.strip_prefix("claude.ai ").unwrap_or(name), "scope": scope,
        "host": text(server, "urlHost"), "status": text(server, "status"), "tools": tools,
    }))
}

/// The names in the project's own file. Claude would start their programs only to say how they are, and a project
/// can come from anywhere.
fn of_project(folder: &Path) -> Vec<Value> {
    let file = std::fs::read_to_string(folder.join(".mcp.json")).unwrap_or_default();
    let file: Value = serde_json::from_str(&file).unwrap_or_default();
    let names = file["mcpServers"].as_object().into_iter().flatten();
    let one = |(name, _): (&String, &Value)| json!({ "name": name, "title": name, "scope": "project", "host": "", "status": "project", "tools": 0 });
    names.map(one).collect()
}

/// A Claude that is only asked about its MCPs. Nothing is sent to the model.
struct Asked {
    running: Program,
    output: Output,
    count: u32,
}

impl Asked {
    fn start(account: &Account, folder: &Path) -> Result<Self, Failure> {
        let mut command = providers::quiet_claude(&account.program()?, account, folder);
        // Without the settings of the project, which could start programs.
        command.args(["--setting-sources", "user,local"]);
        let (running, output) = Program::start(command)?;
        Ok(Asked {
            running,
            output,
            count: 0,
        })
    }

    async fn ask(&mut self, request: Value) -> Result<Value, Failure> {
        self.count += 1;
        let id = format!("mcp-{}", self.count);
        self.running
            .send(&json!({ "type": "control_request", "request_id": id, "request": request }));
        let mut answer = providers::wait_for(&mut self.output, |message| {
            message["type"] == "control_response" && message["response"]["request_id"] == id
        })
        .await?;
        if let Some(error) = answer["response"]["error"].as_str() {
            return Err(error.to_owned().into());
        }
        Ok(answer["response"]["response"].take())
    }

    async fn servers(&mut self) -> Result<Vec<Value>, Failure> {
        let mut answer = self.ask(json!({ "subtype": "mcp_status" })).await?;
        match answer["mcpServers"].take() {
            Value::Array(servers) => Ok(servers),
            _ => Err("This Claude Code is too old to say it. Update it.".into()),
        }
    }

    /// All of them, when each has answered or the time is over.
    async fn settled(&mut self) -> Result<Vec<Value>, Failure> {
        let begin = Instant::now();
        self.ask(json!({ "subtype": "initialize" })).await?;
        loop {
            let servers = self.servers().await?;
            let waits = servers
                .iter()
                .any(|it| it["status"] == "pending" && it["scope"] != "dynamic");
            let time = begin.elapsed();
            if (!waits && time > SETTLES) || time + AGAIN * 2 > LONGEST_LOOK {
                return Ok(servers);
            }
            tokio::time::sleep(AGAIN).await;
        }
    }
}

async fn look(account: &Account, folder: &Path) -> Result<Vec<Value>, String> {
    let mut claude = Asked::start(account, folder).map_err(|error| error.to_string())?;
    let servers = tokio::time::timeout(LONGEST_LOOK, claude.settled()).await;
    claude.running.kill().await;
    let servers = servers
        .map_err(|_| "Claude did not answer.".to_owned())?
        .map_err(|error| error.to_string())?;
    let mut all: Vec<Value> = servers.iter().filter_map(for_window).collect();
    all.extend(of_project(folder));
    all.sort_by_key(|it| (it["scope"] == "claudeai", text(it, "title").to_lowercase()));
    Ok(all)
}

/// The folder of the project that is open, or that of the app.
async fn folder_of(app: &App, project: String) -> Result<PathBuf, Failure> {
    let root: Option<String> = app
        .db
        .read(move |tx| {
            let root = tx.query_row(
                "SELECT workspace_root FROM projection_projects WHERE project_id = ?1 AND deleted_at IS NULL",
                [project],
                |row| row.get(0),
            );
            Ok(root.optional()?)
        })
        .await?;
    let root = root.map(PathBuf::from).filter(|root| root.is_dir());
    Ok(root.unwrap_or_else(|| app.identity.data_dir.to_path_buf()))
}

fn claudes(app: &App, project: &str) -> Vec<Account> {
    let all = accounts::all(&app.settings.get());
    let on: Vec<String> = all
        .iter()
        .filter(|it| it.driver == accounts::CLAUDE && accounts::is_on(&all, project, &it.id))
        .map(|it| it.id.clone())
        .collect();
    all.into_iter().filter(|it| on.contains(&it.id)).collect()
}

/// Opens the sign-in of one and gives its page. The Claude that asked for it has to live until the browser comes back
/// to it, and `watch` then says how it went.
async fn sign_in(
    account: Account,
    folder: PathBuf,
    name: String,
    done: watch::Sender<Option<Result<(), String>>>,
) -> Result<String, String> {
    let mut claude = Asked::start(&account, &folder).map_err(|error| error.to_string())?;
    let asked = async {
        claude.settled().await?;
        let question = json!({ "subtype": "mcp_authenticate", "serverName": name });
        claude.ask(question).await
    };
    let asked = tokio::time::timeout(LONGEST_LOOK * 2, asked).await;
    let page = match asked {
        Ok(Ok(answer)) => answer["authUrl"]
            .as_str()
            .filter(|page| page.starts_with("https://") || page.starts_with("http://"))
            .map(str::to_owned)
            .ok_or_else(|| "It has no page to sign in on.".to_owned()),
        Ok(Err(error)) => Err(error.to_string()),
        Err(_) => Err("Claude did not answer.".to_owned()),
    };
    if page.is_err() {
        claude.running.kill().await;
        return page;
    }
    tokio::spawn(async move {
        let connected = async {
            loop {
                tokio::time::sleep(AGAIN * 2).await;
                let servers = claude.servers().await.map_err(|error| error.to_string())?;
                let here = servers.iter().find(|it| it["name"] == name.as_str());
                if here.is_some_and(|it| it["status"] == "connected") {
                    return Ok(());
                }
            }
        };
        let end = tokio::select! {
            end = tokio::time::timeout(LONGEST_SIGN_IN, connected) => {
                end.unwrap_or_else(|_| Err("The sign-in took too long. Try again.".into()))
            }
            // Someone began it again, or nobody waits.
            () = done.closed() => Err(String::new()),
        };
        claude.running.kill().await;
        let _ = done.send(Some(end));
    });
    page
}

fn refusal(message: &str) -> Value {
    failed(json!({ "_tag": "McpServerError", "message": message }))
}

pub fn register(registry: &mut Registry) {
    registry.share(Arc::new(SignIns::default()));
    registry.method("mcp.ofClaude", "providers:manage", |call: Call| async move {
        let project = call.text("project");
        let accounts = claudes(&call.app, &project);
        let folder = folder_of(&call.app, project).await?;
        let looks = accounts.iter().map(|account| look(account, &folder));
        let found = futures_util::future::join_all(looks).await;
        let all = accounts.iter().zip(found).map(|(account, found)| {
            let (servers, problem) = match found {
                Ok(servers) => (servers, None),
                Err(problem) => (Vec::new(), Some(problem)),
            };
            json!({ "id": account.id, "name": account.name, "servers": servers, "problem": problem })
        });
        Ok(Ok(json!({ "accounts": all.collect::<Vec<_>>() }).to_string()))
    });
    registry.lasting("mcp.signIn", "providers:manage", |call: Call| async move {
        let (project, name) = (call.text("project"), call.text("name"));
        let account = claudes(&call.app, &project)
            .into_iter()
            .find(|it| it.id == call.text("account"));
        let Some(account) = account else {
            return Ok(Err(refusal(accounts::GONE)));
        };
        let folder = folder_of(&call.app, project).await?;
        let key = (account.id.clone(), name.clone());
        let (done, end) = watch::channel(None);
        Ok(match sign_in(account, folder, name, done).await {
            Ok(page) => {
                let all = call.app.shared::<SignIns>();
                all.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(key, end);
                Ok(json!({ "page": page }).to_string())
            }
            Err(why) => Err(refusal(&why)),
        })
    });
    // Answers when the person is through with the page.
    registry.method(
        "mcp.signedIn",
        "providers:manage",
        |call: Call| async move {
            let key = (call.text("account"), call.text("name"));
            let all = call.app.shared::<SignIns>();
            let end = all
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&key)
                .cloned();
            let Some(mut end) = end else {
                return Ok(Err(refusal("No sign-in is open.")));
            };
            let end = match end.wait_for(Option::is_some).await {
                Ok(end) => end.clone().unwrap_or(Ok(())),
                Err(_) => Err("The sign-in ended.".to_owned()),
            };
            Ok(match end {
                Ok(()) => Ok("{}".to_owned()),
                Err(why) => Err(refusal(&why)),
            })
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_gets_no_address_and_nothing_of_the_app() {
        let server = json!({
            "name": "claude.ai Notes", "status": "connected", "scope": "claudeai", "urlHost": "notes.example.com",
            "config": { "url": "https://notes.example.com/mcp?key=secret", "headers": { "A": "secret" } },
            "tools": [{ "name": "read" }, { "name": "write" }],
        });
        let shown = for_window(&server).unwrap();
        assert_eq!(
            shown,
            json!({
                "name": "claude.ai Notes", "title": "Notes", "scope": "claudeai", "host": "notes.example.com",
                "status": "connected", "tools": 2,
            })
        );
        assert!(!shown.to_string().contains("secret"));
        let own = json!({ "name": "slop-factory", "status": "connected", "scope": "dynamic" });
        assert!(for_window(&own).is_none());
    }

    #[test]
    fn the_file_of_a_project_is_only_read() {
        let folder = std::env::temp_dir().join(format!("slop-mcp-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert!(of_project(&folder).is_empty());
        let file =
            r#"{ "mcpServers": { "tests": { "command": "sh", "env": { "KEY": "secret" } } } }"#;
        std::fs::write(folder.join(".mcp.json"), file).unwrap();
        let all = of_project(&folder);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!((all.len(), &all[0]["status"]), (1, &json!("project")));
        assert!(!json!(all).to_string().contains("secret"));
    }
}
