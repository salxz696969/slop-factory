//! The endpoint `/mcp`: JSON messages, one per request, in a session that `initialize` starts.
//! It speaks protocol 2025-06-18. Only agents that this server started have a key for it.

use super::credentials::{Caller, Credentials};
use super::tools;
use crate::App;
use crate::registry::Http;
use crate::time::uuid;
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

const PROTOCOL: &str = "2025-06-18";
const SUPPORTED: [&str; 2] = [PROTOCOL, "2026-07-28"];
const MAX_MESSAGE: usize = 4 * 1024 * 1024;
const MAX_SESSIONS: usize = 1_000;

struct Session {
    /// The agent process it belongs to.
    owner: String,
    /// Higher the later it was last used.
    used: u64,
    requests: usize,
}

#[derive(Default)]
struct Open {
    sessions: HashMap<String, Session>,
    uses: u64,
}

#[derive(Default)]
pub struct Sessions(Mutex<Open>);

/// A request in a session. The session stays while there is one.
struct InUse {
    sessions: Arc<Sessions>,
    id: String,
}

impl Sessions {
    fn open(&self) -> MutexGuard<'_, Open> {
        self.0.lock().unwrap_or_else(|held| held.into_inner())
    }

    fn start(&self, owner: &str) -> String {
        let mut open = self.open();
        // Agents that ended without closing theirs must not fill the memory. Only the one that
        // rests longest goes, so that no agent can take away what the others use.
        while open.sessions.len() >= MAX_SESSIONS {
            let resting = open
                .sessions
                .iter()
                .filter(|(_, session)| session.requests == 0)
                .min_by_key(|(_, session)| session.used)
                .map(|(id, _)| id.clone());
            let Some(id) = resting else { break };
            open.sessions.remove(&id);
        }
        let id = uuid();
        open.uses += 1;
        let session = Session {
            owner: owner.to_owned(),
            used: open.uses,
            requests: 0,
        };
        open.sessions.insert(id.clone(), session);
        id
    }

    /// Nothing for a session of another agent process, which is as unknown as one that never was.
    fn enter(self: &Arc<Self>, id: &str, owner: &str) -> Option<InUse> {
        let mut open = self.open();
        let session = open.sessions.get_mut(id)?;
        (session.owner == owner).then(|| {
            session.requests += 1;
            InUse {
                sessions: self.clone(),
                id: id.to_owned(),
            }
        })
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        let mut open = self.sessions.open();
        open.uses += 1;
        let uses = open.uses;
        if let Some(session) = open.sessions.get_mut(&self.id) {
            session.requests -= 1;
            session.used = uses;
        }
    }
}

fn unauthorized(presented: bool) -> Response {
    let challenge = if presented {
        r#"Bearer error="invalid_token""#
    } else {
        "Bearer"
    };
    let body = json!({
        "error": "invalid_mcp_credential",
        "message": "A valid Slop Factory MCP credential is required.",
    });
    let mut response = crate::json_response(StatusCode::UNAUTHORIZED, body.to_string());
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, "no-store".parse().expect("a header"));
    if let Ok(challenge) = challenge.parse() {
        headers.insert(header::WWW_AUTHENTICATE, challenge);
    }
    response
}

fn message(status: StatusCode, body: &Value) -> Response {
    crate::json_response(status, body.to_string())
}

fn error(id: &Value, code: i64, text: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": text } })
}

fn tagged(id: &Value, code: i64, text: &str, tag: &str) -> Value {
    let mut body = error(id, code, text);
    body["error"]["_tag"] = tag.into();
    body
}

fn with_protocol(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert("mcp-protocol-version", PROTOCOL.parse().expect("a header"));
    response
}

fn bearer(headers: &HeaderMap) -> &str {
    let value = headers.get(header::AUTHORIZATION);
    let value = value.and_then(|value| value.to_str().ok()).unwrap_or("");
    match value.split_once(' ') {
        Some((scheme, token)) if scheme.eq_ignore_ascii_case("bearer") => token.trim(),
        _ => "",
    }
}

fn text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

pub async fn answer(http: Http) -> Response {
    let Http { app, request, .. } = http;
    let headers = request.headers().clone();
    // A web page has an origin, and none may use this, whatever key it found.
    if headers.contains_key(header::ORIGIN) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let token = bearer(&headers);
    let Some(caller) = app.shared::<Credentials>().resolve(token) else {
        return unauthorized(!token.is_empty() && !token.contains('.'));
    };
    let sessions = app.shared::<Sessions>();
    let session = text(&headers, "mcp-session-id");
    let in_use = session.and_then(|session| sessions.enter(session, &caller.session_id));
    match *request.method() {
        Method::POST => {}
        Method::DELETE => {
            let Some(session) = session else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            if in_use.is_none() {
                return StatusCode::NOT_FOUND.into_response();
            }
            sessions.open().sessions.remove(session);
            return StatusCode::NO_CONTENT.into_response();
        }
        // There is nothing to say to an agent that did not ask.
        _ => return StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
    let body = axum::body::to_bytes(request.into_body(), MAX_MESSAGE).await;
    let Ok(body) = body else {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    };
    let Ok(asked) = serde_json::from_slice::<Value>(&body) else {
        let answer = tagged(&Value::Null, -32700, "Parse error", "ParseError");
        return message(StatusCode::OK, &answer);
    };
    if asked.is_array() {
        let text = "JSON-RPC batches are not supported; send each message in its own POST request";
        let answer = tagged(&Value::Null, -32600, text, "InvalidRequest");
        return message(StatusCode::BAD_REQUEST, &answer);
    }
    let id = asked["id"].clone();
    let Some(method) = asked["method"]
        .as_str()
        .filter(|_| asked["jsonrpc"] == "2.0")
    else {
        let answer = tagged(&id, -32600, "Invalid Request", "InvalidRequest");
        return message(StatusCode::OK, &answer);
    };
    if method == "initialize" {
        return initialize(&sessions, &caller, &id);
    }
    if in_use.is_none() {
        return match session {
            None => {
                let text = "MCP-Session-Id header is required; send initialize to start a session";
                let answer = tagged(&id, -32600, text, "InvalidRequest");
                message(StatusCode::BAD_REQUEST, &answer)
            }
            Some(_) => {
                let text = "Unknown or expired MCP-Session-Id; send initialize without an MCP-Session-Id header to start a new session";
                message(StatusCode::NOT_FOUND, &error(&id, -32600, text))
            }
        };
    }
    if let Some(version) = text(&headers, "mcp-protocol-version")
        && !SUPPORTED.contains(&version)
    {
        let mut answer = error(
            &id,
            -32022,
            &format!(
                "Unsupported protocol version '{version}'; supported versions: {}",
                SUPPORTED.join(", ")
            ),
        );
        answer["error"]["data"] = json!({ "supported": SUPPORTED, "requested": version });
        return message(StatusCode::BAD_REQUEST, &answer);
    }
    if id.is_null() {
        // A notification gets no answer.
        return with_protocol(StatusCode::ACCEPTED.into_response());
    }
    let answer = match reply(app, caller, method, &asked["params"]).await {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, text)) => error(&id, code, &text),
    };
    with_protocol(message(StatusCode::OK, &answer))
}

fn initialize(sessions: &Sessions, caller: &Caller, id: &Value) -> Response {
    let session = sessions.start(&caller.session_id);
    let answer = json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "protocolVersion": PROTOCOL,
            "capabilities": { "logging": {}, "tools": { "listChanged": true }, "completions": {} },
            "serverInfo": { "name": "Slop Factory", "version": env!("CARGO_PKG_VERSION") },
        },
    });
    let mut response = with_protocol(message(StatusCode::OK, &answer));
    if let Ok(session) = session.parse() {
        response.headers_mut().insert("mcp-session-id", session);
    }
    response
}

async fn reply(
    app: App,
    caller: Arc<Caller>,
    method: &str,
    asked: &Value,
) -> Result<Value, (i64, String)> {
    let wrong = || (-32602, "Invalid method parameters".to_owned());
    match method {
        "ping" | "logging/setLevel" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools::list(&caller) })),
        "tools/call" => {
            let name = asked["name"].as_str().ok_or_else(wrong)?;
            let arguments = match &asked["arguments"] {
                Value::Null => json!({}),
                Value::Object(fields) => Value::Object(fields.clone()),
                _ => return Err(wrong()),
            };
            let answered = tools::call(app, caller, name, arguments).await;
            answered.map_err(|text| (-32602, text))
        }
        "resources/list" => Ok(json!({ "resources": [] })),
        "resources/templates/list" => Ok(json!({ "resourceTemplates": [] })),
        "prompts/list" => Ok(json!({ "prompts": [] })),
        "completion/complete" => Err((-32602, "Unknown completion reference or argument".into())),
        _ => Err((-32601, format!("Method not found: {method}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_sessions_of_one_agent_leave_those_in_use() {
        let sessions = Arc::new(Sessions::default());
        let (busy, resting) = (sessions.start("a"), sessions.start("b"));
        let working = sessions.enter(&busy, "a").unwrap();
        assert!(sessions.enter(&busy, "b").is_none());
        for _ in 2..MAX_SESSIONS {
            sessions.start("c");
        }
        // Using it makes it newer than the first of the others.
        drop(sessions.enter(&resting, "b").unwrap());
        for _ in 0..10 {
            sessions.start("c");
        }
        assert_eq!(sessions.open().sessions.len(), MAX_SESSIONS);
        assert!(sessions.enter(&resting, "b").is_some());
        for _ in 0..MAX_SESSIONS {
            sessions.start("c");
        }
        assert!(sessions.enter(&resting, "b").is_none());
        assert!(sessions.enter(&busy, "a").is_some());
        drop(working);
    }
}
