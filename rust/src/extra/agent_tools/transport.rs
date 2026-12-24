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
use std::sync::{Arc, Mutex};

const PROTOCOL: &str = "2025-06-18";
const SUPPORTED: [&str; 2] = [PROTOCOL, "2026-07-28"];
const MAX_MESSAGE: usize = 4 * 1024 * 1024;
const MAX_SESSIONS: usize = 1_000;

/// The sessions, each with the agent process it belongs to.
#[derive(Default)]
pub struct Sessions {
    open: Mutex<HashMap<String, String>>,
}

impl Sessions {
    fn with<T>(&self, work: impl FnOnce(&mut HashMap<String, String>) -> T) -> T {
        work(&mut self.open.lock().unwrap_or_else(|held| held.into_inner()))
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
    // A session of another agent process is as unknown as one that never was.
    let known = session
        .is_some_and(|session| sessions.with(|open| open.get(session) == Some(&caller.session_id)));
    match *request.method() {
        Method::POST => {}
        Method::DELETE => {
            let Some(session) = session else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            if !known {
                return StatusCode::NOT_FOUND.into_response();
            }
            sessions.with(|open| open.remove(session));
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
    if !known {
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
    let session = uuid();
    sessions.with(|open| {
        // Agents that ended without closing theirs must not fill the memory.
        if open.len() >= MAX_SESSIONS {
            open.clear();
        }
        open.insert(session.clone(), caller.session_id.clone());
    });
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
