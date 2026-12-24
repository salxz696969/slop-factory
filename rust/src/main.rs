//! A read-only server for the Slop Factory web app, written to compare with the original.

mod auth;
mod clock;
mod config;
mod db;
mod files;
mod live;
mod review;
mod rpc;
mod shell;
mod terminal;
mod thread;
mod wire;

use auth::{Auth, Session};
use axum::Router;
use axum::extract::{Path as UrlPath, Query, Request, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use config::{Identity, ORCHESTRATION_PROTOCOL};
use db::{Db, Failure};
use serde_json::json;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use tokio::sync::watch;

#[derive(Clone)]
pub struct App {
    pub db: Db,
    pub auth: Auth,
    pub identity: Identity,
    pub live: watch::Receiver<i64>,
    pub terminals: terminal::Terminals,
}

impl App {
    /// The time as the client reads it, from SQLite, which this server has anyway.
    pub async fn now(&self) -> Result<String, Failure> {
        self.db
            .read(|connection| {
                Ok(connection.query_row(
                    "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
                    [],
                    |row| row.get(0),
                )?)
            })
            .await
    }
}

struct Options {
    data_dir: PathBuf,
    port: u16,
    trusted_origins: Vec<String>,
}

const USAGE: &str = "Usage: slop-factory-server --data-dir <folder with statev2.sqlite> [--port 13773] [--web-origin http://127.0.0.1:5733]";

fn options() -> Result<Options, Failure> {
    let mut data_dir = None;
    let mut port = 13773;
    let mut trusted_origins = Vec::new();
    let mut arguments = std::env::args().skip(1);
    while let Some(name) = arguments.next() {
        let value = arguments.next().ok_or(USAGE)?;
        match name.as_str() {
            "--data-dir" => data_dir = Some(PathBuf::from(value)),
            "--port" => port = value.parse()?,
            "--web-origin" => trusted_origins.push(value),
            _ => return Err(USAGE.into()),
        }
    }
    Ok(Options {
        data_dir: data_dir.ok_or(USAGE)?,
        port,
        trusted_origins,
    })
}

fn json_response(status: StatusCode, body: String) -> Response {
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}

fn unauthorized() -> Response {
    json_response(
        StatusCode::UNAUTHORIZED,
        json!({ "_tag": "EnvironmentAuthInvalidError", "code": "auth_invalid", "reason": "invalid_credential", "traceId": "" })
            .to_string(),
    )
}

fn broken(error: Failure) -> Response {
    eprintln!("request failed: {error}");
    json_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        json!({ "_tag": "EnvironmentInternalError", "code": "internal_error", "reason": "internal_error", "traceId": "" })
            .to_string(),
    )
}

async fn sign_in(app: &App, headers: &HeaderMap) -> Result<Session, Response> {
    match app.auth.session(&app.db, headers).await {
        Ok(Some(session)) => Ok(session),
        Ok(None) => Err(unauthorized()),
        Err(error) => Err(broken(error)),
    }
}

async fn environment(State(app): State<App>) -> Response {
    json_response(StatusCode::OK, app.identity.environment().to_string())
}

async fn session(State(app): State<App>, headers: HeaderMap) -> Response {
    match app.auth.session(&app.db, &headers).await {
        Ok(session) => json_response(
            StatusCode::OK,
            app.identity.session_state(session.as_ref()).to_string(),
        ),
        Err(error) => broken(error),
    }
}

async fn history(
    State(app): State<App>,
    UrlPath(thread_id): UrlPath<String>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let session = match sign_in(&app, &headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    if !session.allows("orchestration:read") {
        return json_response(
            StatusCode::FORBIDDEN,
            json!({ "code": "insufficient_scope" }).to_string(),
        );
    }
    let cursor = query.get("cursor").cloned().unwrap_or_default();
    let page = app
        .db
        .read(move |connection| thread::history_page(connection, &thread_id, &cursor))
        .await;
    match page {
        Ok(Some(page)) => json_response(StatusCode::OK, page),
        Ok(None) => json_response(
            StatusCode::BAD_REQUEST,
            json!({ "code": "invalid_request" }).to_string(),
        ),
        Err(error) => broken(error),
    }
}

async fn socket(
    State(app): State<App>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let protocol = query
        .get("orchestrationProtocol")
        .and_then(|value| value.parse().ok());
    if protocol != Some(ORCHESTRATION_PROTOCOL) {
        let body = json!({
            "code": "orchestration_protocol_incompatible",
            "message": format!("Update this client to one that supports orchestration protocol {ORCHESTRATION_PROTOCOL}."),
            "orchestrationProtocolVersion": ORCHESTRATION_PROTOCOL,
        });
        return json_response(StatusCode::UPGRADE_REQUIRED, body.to_string());
    }
    let session = match sign_in(&app, &headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let window = query
        .get("ackWindow")
        .and_then(|value| value.parse::<usize>().ok())
        .map_or(1, |window| window.clamp(1, 4));
    let parts = query.contains_key("frameParts");
    upgrade
        .max_message_size(1024 * 1024)
        .on_upgrade(move |socket| rpc::serve(app, session, socket, window, parts))
}

async fn missing(request: Request) -> Response {
    // The app sends its traces here. Nothing keeps them, so it need not try again.
    if request.uri().path() == "/api/observability/v1/traces" {
        return StatusCode::NO_CONTENT.into_response();
    }
    json_response(
        StatusCode::NOT_FOUND,
        json!({ "code": "not_found" }).to_string(),
    )
}

async fn stop_asked() {
    #[cfg(unix)]
    if let Ok(mut end) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        tokio::select! {
            _ = end.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}

async fn start() -> Result<(), Failure> {
    let options = options()?;
    let db = Db::open(&options.data_dir)?;
    let app = App {
        auth: Auth::load(&options.data_dir, options.trusted_origins)?,
        identity: Identity::load(&db, &options.data_dir, options.port).await?,
        live: live::follow(&db)?,
        terminals: terminal::Terminals::new(&options.data_dir)?,
        db,
    };
    let terminals = app.terminals.clone();
    let routes = Router::new()
        .route("/.well-known/t3/environment", get(environment))
        .route("/api/auth/session", get(session))
        .route(
            "/api/orchestration/threads/{thread_id}/history",
            get(history),
        )
        .route("/ws", get(socket))
        .fallback(missing)
        .with_state(app);
    // Only this computer can connect, whatever the options say.
    let address = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), options.port);
    let listener = tokio::net::TcpListener::bind(address).await?;
    println!("Listening on http://{address}");
    axum::serve(listener, routes)
        .with_graceful_shutdown(stop_asked())
        .await?;
    tokio::task::spawn_blocking(move || terminals.stop_all()).await?;
    Ok(())
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    match start().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
