//! Who may enter: the pairing links that are open and the browsers and phones that are signed in.
//! The page Settings lists them, makes links and takes rights away.

use crate::App;
use crate::auth::{self, CLIENT_SCOPES, legacy_scopes};
use crate::db::Failure;
use crate::registry::{Call, Http, Outcome, Registry};
use crate::{json_response, read_json, scope_missing, time};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::MethodFilter;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

/// The first link of the original belongs to the owner's own window and is not listed.
const FIRST_LINK: &str = "administrative-bootstrap";
const WRITE: Option<&str> = Some("access:write");

/// The open connections of each session, and a signal for whoever shows or checks them.
#[derive(Default)]
pub struct Clients {
    open: Mutex<HashMap<String, usize>>,
    changed: watch::Sender<u64>,
}

/// One open connection. Dropping it says that it ended.
pub struct Connected {
    clients: Arc<Clients>,
    session: String,
}

impl Clients {
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    pub fn tell(&self) {
        self.changed.send_modify(|count| *count += 1);
    }

    fn connected(&self) -> Vec<String> {
        let open = self.open.lock().unwrap_or_else(|held| held.into_inner());
        open.keys().cloned().collect()
    }
}

/// Writes down that a client is here now.
pub async fn connect(app: &App, session: &str) -> Connected {
    let clients = app.shared::<Clients>();
    {
        let mut open = clients.open.lock().unwrap_or_else(|held| held.into_inner());
        *open.entry(session.to_owned()).or_default() += 1;
    }
    let id = session.to_owned();
    let stored = app.db.write(move |tx| {
        tx.execute(
            "UPDATE auth_sessions SET last_connected_at = ?1 WHERE session_id = ?2",
            [&time::now(), &id],
        )?;
        Ok(())
    });
    if let Err(error) = stored.await {
        eprintln!("a connection could not be written down: {error}");
    }
    clients.tell();
    Connected {
        clients,
        session: session.to_owned(),
    }
}

impl Drop for Connected {
    fn drop(&mut self) {
        let mut open = self
            .clients
            .open
            .lock()
            .unwrap_or_else(|held| held.into_inner());
        if let Some(count) = open.get_mut(&self.session) {
            *count -= 1;
            if *count == 0 {
                open.remove(&self.session);
            }
        }
        drop(open);
        self.clients.tell();
    }
}

pub fn register(registry: &mut Registry) {
    registry.share(Arc::new(Clients::default()));
    registry.method("subscribeAuthAccess", "access:read", follow);
    let post = MethodFilter::POST;
    registry.route(post, "/api/auth/pairing-token", WRITE, make_link);
    registry.route(post, "/api/auth/pairing-links/revoke", WRITE, revoke_link);
    registry.route(post, "/api/auth/clients/revoke", WRITE, revoke_client);
    registry.route(
        post,
        "/api/auth/clients/revoke-others",
        WRITE,
        revoke_others,
    );
}

async fn follow(call: Call) -> Outcome {
    let clients = call.app.shared::<Clients>();
    let mut changes = clients.changes();
    let mut revision = 0;
    loop {
        changes.borrow_and_update();
        let (open, own) = (clients.connected(), call.session.id.clone());
        let list = call.app.db.read(move |tx| list(tx, &open, &own)).await?;
        revision += 1;
        let event =
            json!({ "version": 1, "revision": revision, "type": "snapshot", "payload": list });
        if !call.reply.chunk(&event.to_string()).await || changes.changed().await.is_err() {
            return Ok(Ok("null".to_owned()));
        }
    }
}

fn list(tx: &Connection, open: &[String], own: &str) -> Result<Value, Failure> {
    let now = time::now();
    let mut statement = tx.prepare_cached(
        "SELECT id, scopes, subject, label, created_at, expires_at FROM auth_pairing_links
         WHERE revoked_at IS NULL AND consumed_at IS NULL AND expires_at > ?1 AND subject <> ?2
           AND subject NOT LIKE 'mcp-approval%' AND requires_connect_approval = 0
         ORDER BY created_at DESC, id DESC",
    )?;
    let mut rows = statement.query([now.as_str(), FIRST_LINK])?;
    let mut links = Vec::new();
    while let Some(row) = rows.next()? {
        let scopes: Vec<String> = serde_json::from_str(&row.get::<_, String>(1)?)?;
        let mut link = json!({
            "id": row.get::<_, String>(0)?, "scopes": legacy_scopes(&scopes), "permissions": scopes,
            "subject": row.get::<_, String>(2)?,
        });
        if let Some(label) = row.get::<_, Option<String>>(3)? {
            link["label"] = json!(label);
        }
        link["createdAt"] = json!(row.get::<_, String>(4)?);
        link["expiresAt"] = json!(row.get::<_, String>(5)?);
        links.push(link);
    }
    let mut statement = tx.prepare_cached(
        "SELECT session_id, subject, scopes, method, client_label, client_ip_address, client_user_agent,
           client_device_type, client_os, client_browser, issued_at, expires_at, last_connected_at
         FROM auth_sessions WHERE revoked_at IS NULL AND expires_at > ?1 ORDER BY issued_at DESC, session_id DESC",
    )?;
    let mut rows = statement.query([&now])?;
    let mut sessions = Vec::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let scopes: Vec<String> = serde_json::from_str(&row.get::<_, String>(2)?)?;
        let mut client = json!({ "deviceType": row.get::<_, String>(7)? });
        for (name, column) in [
            ("label", 4),
            ("ipAddress", 5),
            ("userAgent", 6),
            ("os", 8),
            ("browser", 9),
        ] {
            if let Some(value) = row.get::<_, Option<String>>(column)? {
                client[name] = json!(value);
            }
        }
        sessions.push(json!({
            "sessionId": id, "subject": row.get::<_, String>(1)?, "scopes": legacy_scopes(&scopes),
            "permissions": scopes, "method": row.get::<_, String>(3)?, "client": client,
            "issuedAt": row.get::<_, String>(10)?, "expiresAt": row.get::<_, String>(11)?,
            "lastConnectedAt": row.get::<_, Option<String>>(12)?,
            "connected": open.contains(&id), "current": id == own,
        }));
    }
    // The own window first, then who is here now. The sort keeps the order of the rest.
    sessions.sort_by_key(|session| (session["current"] != true, session["connected"] != true));
    Ok(json!({ "pairingLinks": links, "clientSessions": sessions, "connectDevices": [] }))
}

fn done(result: Result<Value, Failure>) -> Response {
    match result {
        Ok(answer) => json_response(StatusCode::OK, answer.to_string()),
        Err(error) => {
            eprintln!("a sign-in request failed: {error}");
            json_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                r#"{"_tag":"EnvironmentInternalError"}"#.to_owned(),
            )
        }
    }
}

fn not_valid(reason: &str) -> Response {
    let error = json!({ "_tag": "EnvironmentRequestInvalidError", "code": "invalid_request", "reason": reason, "traceId": crate::time::uuid() });
    json_response(StatusCode::BAD_REQUEST, error.to_string())
}

async fn make_link(http: Http) -> Response {
    let Some(asked) = read_json(http.request, 16 * 1024).await else {
        return not_valid("invalid_request");
    };
    // Links for agents and for other computers need checks that this server does not have.
    if ["access", "purpose", "bindToSessionKey"]
        .iter()
        .any(|name| !asked[*name].is_null())
    {
        return not_valid("invalid_request");
    }
    let scopes: Vec<String> = match asked["scopes"].as_array() {
        None => CLIENT_SCOPES
            .iter()
            .map(|scope| (*scope).to_owned())
            .collect(),
        Some(all) => all
            .iter()
            .filter_map(|scope| scope.as_str().map(str::to_owned))
            .collect(),
    };
    let twice = (1..scopes.len()).any(|index| scopes[..index].contains(&scopes[index]));
    if scopes.is_empty() || twice {
        return not_valid("invalid_scope");
    }
    // Nobody can give more than they have.
    let Some(session) = http.session else {
        return scope_missing("access:write");
    };
    if let Some(missing) = scopes.iter().find(|scope| !session.allows(scope)) {
        return scope_missing(missing);
    }
    let label = asked["label"]
        .as_str()
        .map(str::trim)
        .filter(|label| !label.is_empty());
    let link = auth::link(&http.app.db, &scopes, "one-time-token", label).await;
    http.app.shared::<Clients>().tell();
    done(link.map(|link| {
        let mut answer =
            json!({ "id": link.id, "credential": link.code, "expiresAt": link.expires_at });
        if let Some(label) = label {
            answer["label"] = json!(label);
        }
        answer
    }))
}

async fn change(app: &App, statement: &'static str, id: String) -> Result<usize, Failure> {
    let changed = app
        .db
        .write(move |tx| Ok(tx.execute(statement, params![time::now(), id])?))
        .await;
    app.shared::<Clients>().tell();
    changed
}

async fn revoke_link(http: Http) -> Response {
    let asked = read_json(http.request, 4096).await.unwrap_or_default();
    let Some(id) = asked["id"].as_str() else {
        return not_valid("invalid_request");
    };
    let statement = "UPDATE auth_pairing_links SET revoked_at = ?1 WHERE id = ?2 AND revoked_at IS NULL AND consumed_at IS NULL";
    let revoked = change(&http.app, statement, id.to_owned()).await;
    done(revoked.map(|count| json!({ "revoked": count > 0 })))
}

async fn revoke_client(http: Http) -> Response {
    let asked = read_json(http.request, 4096).await.unwrap_or_default();
    let Some(id) = asked["sessionId"].as_str() else {
        return not_valid("invalid_request");
    };
    if http.session.is_none_or(|session| session.id == id) {
        let error = json!({
            "_tag": "EnvironmentOperationForbiddenError", "code": "operation_forbidden",
            "reason": "current_session_revoke_not_allowed", "traceId": crate::time::uuid(),
        });
        return json_response(StatusCode::FORBIDDEN, error.to_string());
    }
    let statement =
        "UPDATE auth_sessions SET revoked_at = ?1 WHERE session_id = ?2 AND revoked_at IS NULL";
    let revoked = change(&http.app, statement, id.to_owned()).await;
    done(revoked.map(|count| json!({ "revoked": count > 0 })))
}

async fn revoke_others(http: Http) -> Response {
    let Some(session) = http.session else {
        return scope_missing("access:write");
    };
    let statement =
        "UPDATE auth_sessions SET revoked_at = ?1 WHERE session_id <> ?2 AND revoked_at IS NULL";
    let revoked = change(&http.app, statement, session.id).await;
    done(revoked.map(|count| json!({ "revokedCount": count })))
}
