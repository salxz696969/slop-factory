//! Tools of the person for all agents: servers that speak MCP. They are named once here, and every agent that is
//! started gets those that are on. Keys stand in them, so the whole list lies in the folder of the secrets, and a
//! window gets only the names of the values.

use crate::App;
use crate::core::program::{self, Program};
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

const FILE: &str = "mcp-servers.json";
/// The app's own server has this name for every agent.
const OWN: &str = "slop-factory";
/// The first start of a server can download it.
const LONGEST_LOOK: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    off: bool,
    /// A program on this computer, or else an address.
    #[serde(skip_serializing_if = "String::is_empty")]
    command: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    args: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    url: String,
    /// What the program gets as its environment, or the address as headers.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    values: BTreeMap<String, String>,
}

/// Those that an agent gets, by name.
pub type Servers = BTreeMap<String, Server>;

impl Server {
    /// Windows starts a script such as `npx.cmd` only through its shell.
    fn runs(&self) -> (String, Vec<String>) {
        let found = cfg!(windows)
            .then(|| program::find(&self.command))
            .flatten();
        let ending = found.and_then(|found| Some(found.extension()?.to_ascii_lowercase()));
        if ending.is_some_and(|ending| ending == "cmd" || ending == "bat") {
            let words = ["/c".to_owned(), self.command.clone()].into_iter();
            return ("cmd".into(), words.chain(self.args.clone()).collect());
        }
        (self.command.clone(), self.args.clone())
    }

    fn for_window(&self, name: &str) -> Value {
        let values: Vec<&String> = self.values.keys().collect();
        json!({
            "name": name, "on": !self.off, "command": self.command, "args": self.args, "url": self.url,
            "values": values,
        })
    }
}

pub fn for_claude(servers: &Servers) -> Map<String, Value> {
    let one = |(name, server): (&String, &Server)| {
        let how = if server.url.is_empty() {
            let (command, args) = server.runs();
            json!({ "type": "stdio", "command": command, "args": args, "env": server.values })
        } else {
            json!({ "type": "http", "url": server.url, "headers": server.values })
        };
        (name.clone(), how)
    };
    servers.iter().map(one).collect()
}

/// The names are those of Codex's settings.
pub fn for_codex(servers: &Servers) -> Map<String, Value> {
    let one = |(name, server): (&String, &Server)| {
        let how = if server.url.is_empty() {
            let (command, args) = server.runs();
            json!({ "command": command, "args": args, "env": server.values })
        } else {
            json!({ "url": server.url, "http_headers": server.values })
        };
        (format!("mcp_servers.{name}"), how)
    };
    servers.iter().map(one).collect()
}

/// An agent that speaks ACP says whether it can reach an address itself.
pub fn for_acp(servers: &Servers, abilities: &Value) -> Vec<Value> {
    let http = abilities["mcpCapabilities"]["http"] == true;
    let one = |(name, server): (&String, &Server)| {
        let values: Vec<Value> = server
            .values
            .iter()
            .map(|(name, value)| json!({ "name": name, "value": value }))
            .collect();
        if server.url.is_empty() {
            let (command, args) = server.runs();
            // They want the whole path.
            let command =
                program::find(&command).map_or(command, |found| found.display().to_string());
            Some(json!({ "name": name, "command": command, "args": args, "env": values }))
        } else {
            http.then(
                || json!({ "type": "http", "name": name, "url": server.url, "headers": values }),
            )
        }
    };
    servers.iter().filter_map(one).collect()
}

// --- The list ---

pub struct Known {
    file: PathBuf,
    servers: Mutex<Servers>,
}

impl Known {
    pub fn open(data_dir: &Path) -> Self {
        let file = data_dir.join("secrets").join(FILE);
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        Known {
            file,
            servers: Mutex::new(serde_json::from_str(&text).unwrap_or_default()),
        }
    }

    fn all(&self) -> Servers {
        self.servers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn change(
        &self,
        change: impl FnOnce(&mut Servers) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut servers = self.servers.lock().unwrap_or_else(PoisonError::into_inner);
        let mut next = servers.clone();
        change(&mut next)?;
        let text = serde_json::to_vec_pretty(&next).map_err(|error| error.to_string())?;
        self.file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| crate::activity::replace(&self.file, &text))
            .map_err(|error| format!("The servers could not be saved: {error}"))?;
        *servers = next;
        Ok(())
    }
}

/// Those that are on now.
pub fn on(app: &App) -> Servers {
    let mut all = app.shared::<Known>().all();
    all.retain(|_, server| !server.off);
    all
}

fn is_name(name: &str) -> bool {
    let fits = |letter: char| letter.is_ascii_alphanumeric() || "-_".contains(letter);
    (1..=48).contains(&name.len()) && name.chars().all(fits) && name != OWN
}

fn save(servers: &mut Servers, before: &str, name: &str, asked: &Value) -> Result<(), String> {
    if name == OWN {
        return Err("This name belongs to the app's own tools. Choose another one.".into());
    }
    if !is_name(name) {
        return Err("A name has letters, numbers, - and _ only.".into());
    }
    if name != before && servers.contains_key(name) {
        return Err(format!("There is a server {name} already."));
    }
    let text = |field: &str| asked[field].as_str().unwrap_or_default().trim().to_owned();
    let (command, url) = (text("command"), text("url"));
    if command.is_empty() == url.is_empty() {
        return Err("A server is a command or an address.".into());
    }
    let is_web = ["http://", "https://"]
        .iter()
        .any(|start| url.starts_with(start) && url.len() > start.len());
    if command.is_empty() && !is_web {
        return Err("An address begins with https:// or http://.".into());
    }
    let earlier = servers.get(before).cloned().unwrap_or_default();
    let mut values = BTreeMap::new();
    for (key, value) in asked["values"].as_object().into_iter().flatten() {
        if key.trim().is_empty() {
            continue;
        }
        // The window does not know the values, so it says `null` for one that stays.
        let value = value
            .as_str()
            .or(earlier.values.get(key).map(String::as_str));
        values.insert(
            key.trim().to_owned(),
            value
                .ok_or_else(|| format!("{key} has no value."))?
                .to_owned(),
        );
    }
    let args = asked["args"].as_array().into_iter().flatten();
    let server = Server {
        off: asked["on"] == false,
        command,
        args: args
            .filter_map(|it| it.as_str().map(str::to_owned))
            .collect(),
        url,
        values,
    };
    servers.remove(before);
    servers.insert(name.to_owned(), server);
    Ok(())
}

fn answer(known: &Known, done: Result<(), String>) -> Outcome {
    Ok(match done {
        Ok(()) => {
            let all = known.all();
            let all = all.iter().map(|(name, server)| server.for_window(name));
            Ok(json!({ "servers": all.collect::<Vec<_>>() }).to_string())
        }
        Err(message) => Err(refusal(&message)),
    })
}

fn refusal(message: &str) -> Value {
    failed(json!({ "_tag": "McpServerError", "message": message }))
}

pub fn register(registry: &mut Registry, data_dir: &Path) {
    registry.share(Arc::new(Known::open(data_dir)));
    registry.method("mcp.list", "orchestration:read", |call| async move {
        answer(&call.app.shared::<Known>(), Ok(()))
    });
    // A server is a program that runs on this computer, so naming one needs as much as an account.
    registry.method("mcp.save", "providers:manage", |call: Call| async move {
        let known = call.app.shared::<Known>();
        let (before, name) = (call.text("before"), call.text("name"));
        let done = known.change(|all| save(all, &before, name.trim(), &call.payload));
        answer(&known, done)
    });
    registry.method("mcp.turn", "providers:manage", |call: Call| async move {
        let known = call.app.shared::<Known>();
        let done = known.change(|all| {
            let server = all.get_mut(&call.text("name"));
            server.ok_or("There is no such server.")?.off = call.payload["on"] != true;
            Ok(())
        });
        answer(&known, done)
    });
    registry.method("mcp.remove", "providers:manage", |call: Call| async move {
        let known = call.app.shared::<Known>();
        let done = known.change(|all| {
            all.remove(&call.text("name"))
                .map(|_| ())
                .ok_or_else(|| "There is no such server.".to_owned())
        });
        answer(&known, done)
    });
    registry.lasting("mcp.check", "providers:manage", |call| async move {
        let server = call.app.shared::<Known>().all().remove(&call.text("name"));
        let Some(server) = server else {
            return Ok(Err(refusal("There is no such server.")));
        };
        let looked = tokio::time::timeout(LONGEST_LOOK, tools_of(server)).await;
        Ok(match looked {
            Ok(Ok(tools)) => Ok(json!({ "tools": tools }).to_string()),
            Ok(Err(why)) => Err(refusal(&why)),
            Err(_) => Err(refusal("It did not answer.")),
        })
    });
}

// --- Whether one works ---

fn hello() -> Value {
    json!({
        "protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": { "name": "slop-factory", "version": env!("CARGO_PKG_VERSION") },
    })
}

fn request(id: u32, method: &str, params: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

fn names(answer: &Value) -> Vec<String> {
    let tools = answer["result"]["tools"].as_array().into_iter().flatten();
    tools
        .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
        .collect()
}

async fn tools_of(server: Server) -> Result<Vec<String>, String> {
    if !server.url.is_empty() {
        return tokio::task::spawn_blocking(move || tools_at(&server))
            .await
            .map_err(|error| error.to_string())?;
    }
    let found = program::find(&server.command)
        .ok_or_else(|| format!("{} is not on this computer.", server.command))?;
    let mut command = program::command(&found);
    command
        .args(&server.args)
        .envs(&server.values)
        .current_dir(std::env::home_dir().unwrap_or_else(std::env::temp_dir));
    let (program, mut lines) = Program::start(command).map_err(|error| error.to_string())?;
    let talk = async {
        let mut ask = async |id: u32, method: &str, params: Value| {
            program.send(&request(id, method, &params));
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(heard) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if heard["id"] == id && heard.get("method").is_none() {
                    return match heard["error"]["message"].as_str() {
                        Some(error) => Err(error.to_owned()),
                        None => Ok(heard),
                    };
                }
            }
            let said = program.last_complaint().await;
            let last = said.lines().rfind(|line| !line.trim().is_empty());
            Err(last
                .unwrap_or("It ended without an answer.")
                .trim()
                .to_owned())
        };
        ask(1, "initialize", hello()).await?;
        program.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        ask(2, "tools/list", json!({})).await
    };
    let heard = tokio::time::timeout(LONGEST_LOOK - Duration::from_secs(2), talk).await;
    program.kill().await;
    heard
        .map_err(|_| "It did not answer.".to_owned())?
        .map(|heard| names(&heard))
}

/// The same over the web. The answer is JSON, or a stream of events with the JSON in it.
fn tools_at(server: &Server) -> Result<Vec<String>, String> {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false);
    let agent: ureq::Agent = config.build().into();
    let mut session = None;
    let mut ask = |body: Value| -> Result<Value, String> {
        let mut post = agent
            .post(&server.url)
            .header("Accept", "application/json, text/event-stream");
        for (name, value) in &server.values {
            post = post.header(name, value);
        }
        if let Some(session) = &session {
            post = post
                .header("Mcp-Session-Id", session)
                .header("MCP-Protocol-Version", "2025-06-18");
        }
        let mut answer = post.send_json(&body).map_err(|error| error.to_string())?;
        match answer.status().as_u16() {
            200..=299 => {}
            401 | 403 => {
                return Err("It wants a sign-in. Put its key in a header.".into());
            }
            code => return Err(format!("It answered with {code}.")),
        }
        let given = answer.headers().get("mcp-session-id");
        if let Some(given) = given.and_then(|given| given.to_str().ok()) {
            session = Some(given.to_owned());
        }
        let text = answer
            .body_mut()
            .with_config()
            .limit(4 << 20)
            .read_to_string()
            .map_err(|error| error.to_string())?;
        Ok(in_answer(&text, &body["id"]))
    };
    let begun = ask(request(1, "initialize", &hello()))?;
    if let Some(error) = begun["error"]["message"].as_str() {
        return Err(error.to_owned());
    }
    if begun["result"].is_null() {
        return Err("There is no MCP server at this address.".into());
    }
    let _ = ask(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    Ok(names(&ask(request(2, "tools/list", &json!({})))?))
}

fn in_answer(text: &str, id: &Value) -> Value {
    if let Ok(whole) = serde_json::from_str(text) {
        return whole;
    }
    let events = text.lines().filter_map(|line| line.strip_prefix("data:"));
    let mut events = events.filter_map(|line| serde_json::from_str::<Value>(line).ok());
    events.find(|event| event["id"] == *id).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let folder = std::env::temp_dir().join(crate::time::uuid());
        std::fs::create_dir(&folder).unwrap();
        folder
    }

    fn known(folder: &Path) -> Known {
        let known = Known::open(folder);
        let program = json!({
            "command": "npx", "args": ["-y", "a tool"], "values": { "KEY": "secret" },
        });
        let web = json!({ "url": "https://example.com/mcp", "values": { "Authorization": "Bearer secret" } });
        known
            .change(|all| save(all, "", "files", &program))
            .unwrap();
        known.change(|all| save(all, "", "web", &web)).unwrap();
        known
    }

    #[test]
    fn a_window_never_gets_a_value() {
        let folder = folder();
        let known = known(&folder);
        let said = answer(&known, Ok(())).unwrap().unwrap();
        assert!(said.contains("KEY") && said.contains("Authorization") && !said.contains("secret"));
        // It stays when the window says nothing about it, also under another name.
        let next = json!({ "command": "uvx", "args": [], "values": { "KEY": null, "MORE": "2" } });
        known
            .change(|all| save(all, "files", "disk", &next))
            .unwrap();
        let all = Known::open(&folder).all();
        assert_eq!(all.keys().collect::<Vec<_>>(), ["disk", "web"]);
        let values = BTreeMap::from([("KEY".into(), "secret".into()), ("MORE".into(), "2".into())]);
        assert_eq!(
            (&*all["disk"].command, &all["disk"].values),
            ("uvx", &values)
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_is_no_server_is_refused() {
        let folder = folder();
        let known = known(&folder);
        let good = json!({ "command": "npx" });
        for (before, name, server) in [
            ("", "files", &good),
            ("files", "web", &good),
            ("", "slop-factory", &good),
            ("", "a b", &good),
            ("", "", &good),
            ("", "new", &json!({})),
            ("", "new", &json!({ "command": "a", "url": "https://b" })),
            ("", "new", &json!({ "url": "file:///etc" })),
            (
                "",
                "new",
                &json!({ "command": "a", "values": { "KEY": null } }),
            ),
        ] {
            let before_it = known.all();
            assert!(known.change(|all| save(all, before, name, server)).is_err());
            assert_eq!(known.all(), before_it);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn each_agent_gets_them_in_its_own_words() {
        let folder = folder();
        let all = known(&folder).all();
        let claude = Value::Object(for_claude(&all));
        assert_eq!(claude["files"]["type"], "stdio");
        assert_eq!(claude["web"]["headers"]["Authorization"], "Bearer secret");
        let codex = Value::Object(for_codex(&all));
        assert_eq!(codex["mcp_servers.files"]["env"]["KEY"], "secret");
        assert_eq!(
            codex["mcp_servers.web"]["http_headers"]["Authorization"],
            "Bearer secret"
        );
        let few = for_acp(&all, &json!({}));
        assert_eq!((few.len(), &few[0]["env"][0]["name"]), (1, &json!("KEY")));
        let web = &for_acp(&all, &json!({ "mcpCapabilities": { "http": true } }))[1];
        assert_eq!(
            (&web["type"], &web["name"]),
            (&json!("http"), &json!("web"))
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn asks_a_program_for_its_tools() {
        let script = r#"read a; echo 'starting'; echo '{"jsonrpc":"2.0","id":1,"result":{}}'; read b; read c;
            echo '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"read"},{"name":"write"}]}}'; sleep 5"#;
        let server = |script: &str| Server {
            command: "sh".into(),
            args: vec!["-c".into(), script.into()],
            ..Server::default()
        };
        assert_eq!(tools_of(server(script)).await.unwrap(), ["read", "write"]);
        let why = tools_of(server("echo 'no key' >&2; exit 1")).await;
        assert_eq!(why.unwrap_err(), "no key");
        let nowhere = Server {
            command: "slop-no-such-program".into(),
            ..Server::default()
        };
        assert!(
            tools_of(nowhere)
                .await
                .unwrap_err()
                .contains("is not on this computer")
        );
    }

    #[tokio::test]
    async fn asks_an_address_for_its_tools() {
        use axum::http::{HeaderMap, StatusCode, header::CONTENT_TYPE};
        use axum::response::IntoResponse;
        let answer = async |headers: HeaderMap, body: String| {
            if headers
                .get("authorization")
                .is_none_or(|key| key != "Bearer secret")
            {
                return StatusCode::UNAUTHORIZED.into_response();
            }
            let asked: Value = serde_json::from_str(&body).unwrap();
            match asked["method"].as_str().unwrap() {
                "initialize" => (
                    [(CONTENT_TYPE.as_str(), "application/json"), ("mcp-session-id", "one")],
                    r#"{"jsonrpc":"2.0","id":1,"result":{}}"#,
                )
                    .into_response(),
                "tools/list" if headers["mcp-session-id"] == "one" => (
                    [(CONTENT_TYPE, "text/event-stream")],
                    "event: message\ndata: {\"id\":2,\"result\":{\"tools\":[{\"name\":\"look\"}]}}\n\n",
                )
                    .into_response(),
                _ => StatusCode::ACCEPTED.into_response(),
            }
        };
        let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", door.local_addr().unwrap());
        let routes = axum::Router::new().route("/mcp", axum::routing::post(answer));
        tokio::spawn(async move { axum::serve(door, routes).await });
        let server = |key: &str| Server {
            url: url.clone(),
            values: BTreeMap::from([("Authorization".into(), key.into())]),
            ..Server::default()
        };
        assert_eq!(tools_of(server("Bearer secret")).await.unwrap(), ["look"]);
        assert!(
            tools_of(server("no"))
                .await
                .unwrap_err()
                .contains("sign-in")
        );
    }
}
