//! The Slop Factory server in Rust, written to compare with the original in `apps/server`.

mod activity;
pub mod agents;
mod assets;
mod attachments;
mod auth;
mod backup;
mod branches;
mod clients;
mod config;
mod core;
mod db;
mod extra;
mod files;
mod folder_commands;
mod forge;
mod git_actions;
mod home;
pub mod keychain;
mod mcp_of_claude;
mod mcp_servers;
mod media;
mod message_search;
mod meters;
mod moved;
mod outside;
mod paths;
mod phone_page;
mod phone_push;
mod preferences;
mod pressure;
mod previews;
mod registry;
mod removals;
mod repositories;
mod reservations;
mod review;
mod rpc;
mod search;
mod secrets;
mod settings;
mod shell;
mod shortcuts;
mod terminal;
mod thread;
mod time;
pub mod tips;
mod upkeep;
mod usage;
mod viewer_page;
mod wire;
mod workspaces;

use assets::serve;
use auth::{Auth, Session};
use axum::body::Body;
use axum::extract::{Path as UrlPath, Query, Request, State, WebSocketUpgrade};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodFilter, get};
use config::{Config, ConfigParts, Identity, ORCHESTRATION_PROTOCOL};
use db::{Db, Failure};
use registry::{Http, Modules, Registry};
use serde_json::{Value, json};
use settings::Settings;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use thread::History;

/// Everything a module can reach. Cloning it is cheap.
#[derive(Clone)]
pub struct App {
    pub db: Db,
    pub auth: Auth,
    pub identity: Identity,
    pub settings: Settings,
    pub config: Config,
    pub modules: Modules,
}

impl App {
    /// The state a module put in the registry with `share`.
    pub fn shared<T: Send + Sync + 'static>(&self) -> Arc<T> {
        self.modules.shared()
    }
}

/// Every module adds its methods, routes and state here, in one line each.
fn modules(
    registry: &mut Registry,
    config: &mut ConfigParts,
    data_dir: &Path,
) -> Result<(), Failure> {
    rpc::register(registry);
    registry::register(registry);
    phone_page::register(registry);
    viewer_page::register(registry);
    phone_push::register(registry);
    previews::register(registry);
    activity::register(registry);
    clients::register(registry);
    config::register(registry, data_dir);
    files::register(registry);
    forge::register(registry);
    search::register(registry);
    repositories::register(registry);
    review::register(registry);
    branches::register(registry);
    git_actions::register(registry);
    extra::register(registry);
    register(registry);
    terminal::register(registry, data_dir)?;
    assets::register(registry, data_dir)?;
    attachments::register(registry);
    preferences::register(registry, config);
    shortcuts::register(registry, config);
    secrets::register(registry, config);
    core::register(registry, config);
    usage::register(registry);
    outside::register(registry);
    backup::register(registry);
    moved::register(registry, data_dir);
    mcp_servers::register(registry, data_dir);
    mcp_of_claude::register(registry);
    folder_commands::register(registry);
    Ok(())
}

fn register(registry: &mut Registry) {
    registry.route(
        MethodFilter::GET,
        "/.well-known/t3/environment",
        None,
        environment,
    );
    registry.route(MethodFilter::GET, "/api/auth/session", None, session);
    registry.route(MethodFilter::POST, "/api/auth/browser-session", None, pair);
    registry.route(
        MethodFilter::GET,
        "/api/orchestration/threads/{thread_id}/bounded",
        Some("orchestration:read"),
        bounded,
    );
}

const THREADS: &str = "/api/orchestration/threads/";

struct Options {
    data_dir: PathBuf,
    port: u16,
    trusted_origins: Vec<String>,
}

enum Command {
    Serve(Options),
    Pair(Options),
    Import { from: PathBuf, to: PathBuf },
}

const USAGE: &str = "\
Usage:
  slop-factory-server [serve] [options]   Start the server and print a pairing link
  slop-factory-server pair [options]      Print a new pairing link for a server that is running
  slop-factory-server import <from> <to>  Copy a data folder; the original is only read

Options:
  --data-dir <folder>    Where the data is kept. Default: .slop-factory-rust/userdata in your home folder
  --port <number>        Default: 13773
  --web-origin <address> The address of the web app when another program serves it, such as http://127.0.0.1:5733";

fn command() -> Result<Command, Failure> {
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    let name = match arguments.first() {
        Some(first) if !first.starts_with("--") => arguments.remove(0),
        _ => "serve".to_owned(),
    };
    if name == "import" {
        let [from, to] = <[String; 2]>::try_from(arguments).map_err(|_| USAGE)?;
        return Ok(Command::Import {
            from: from.into(),
            to: to.into(),
        });
    }
    let mut data_dir = None;
    let mut port = 13773;
    let mut trusted_origins = Vec::new();
    let mut arguments = arguments.into_iter();
    while let Some(name) = arguments.next() {
        let value = arguments.next().ok_or(USAGE)?;
        match name.as_str() {
            "--data-dir" => data_dir = Some(PathBuf::from(value)),
            "--port" => port = value.parse().map_err(|_| USAGE)?,
            "--web-origin" => trusted_origins.push(value.trim_end_matches('/').to_owned()),
            _ => return Err(USAGE.into()),
        }
    }
    let data_dir = match data_dir {
        Some(folder) => folder,
        None => std::env::home_dir()
            .ok_or("No home folder was found, so name a folder with --data-dir.")?
            .join(".slop-factory-rust")
            .join("userdata"),
    };
    let options = Options {
        data_dir: home::check_allowed(&data_dir)?,
        port,
        trusted_origins,
    };
    match name.as_str() {
        "serve" => Ok(Command::Serve(options)),
        "pair" => Ok(Command::Pair(options)),
        _ => Err(USAGE.into()),
    }
}

async fn pairing_link(db: &Db, options: &Options) -> Result<String, Failure> {
    let code = auth::pairing_code(db).await?;
    let own = format!("http://127.0.0.1:{}", options.port);
    let origin = options.trusted_origins.first().unwrap_or(&own);
    Ok(format!("{origin}/pair#token={code}"))
}

/// Runs the server inside another program, which gives the folder, the port and the end.
pub async fn run_inside(
    data_dir: &Path,
    port: u16,
    ready: impl FnOnce(String),
    stop: impl Future<Output = ()> + Send + 'static,
) -> Result<(), Failure> {
    let options = Options {
        data_dir: home::check_allowed(data_dir)?,
        port,
        trusted_origins: Vec::new(),
    };
    serve(options, ready, stop).await
}

/// The folder as the system writes it, or why this program must not write there.
pub fn check_allowed(folder: &Path) -> Result<PathBuf, Failure> {
    home::check_allowed(folder)
}

/// The account of the list that a new thread takes when the wanted one is nearly used, for the window.
pub use backup::put_in_place;
pub use core::for_new_thread;
pub use core::provide_cli;
pub use phone_page::{provide_bar_colors, provide_look, provide_update};
pub use phone_push::{notify_phone, notify_phone_usage};

/// Copies a data folder. The original is only read.
pub fn import(from: &Path, to: &Path) -> Result<(), Failure> {
    home::import(from, to)
}

pub fn json_response(status: StatusCode, body: String) -> Response {
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}

pub fn unauthorized() -> Response {
    json_response(
        StatusCode::UNAUTHORIZED,
        json!({ "_tag": "EnvironmentAuthInvalidError", "code": "auth_invalid", "reason": "invalid_credential", "traceId": time::uuid() })
            .to_string(),
    )
}

pub fn broken(error: Failure) -> Response {
    eprintln!("request failed: {}", db::reason(&error));
    json_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        json!({ "_tag": "EnvironmentInternalError", "code": "internal_error", "reason": "internal_error", "traceId": time::uuid() })
            .to_string(),
    )
}

pub async fn sign_in(app: &App, headers: &HeaderMap) -> Result<Session, Response> {
    match app.auth.session(&app.db, headers).await {
        Ok(Some(session)) => Ok(session),
        Ok(None) => Err(unauthorized()),
        Err(error) => Err(broken(error)),
    }
}

pub fn scope_missing(scope: &str) -> Response {
    let mut body = auth::scope_required(scope);
    body["_tag"] = "EnvironmentScopeRequiredError".into();
    body["code"] = "insufficient_scope".into();
    body["traceId"] = time::uuid().into();
    json_response(StatusCode::FORBIDDEN, body.to_string())
}

/// The body of a request as JSON, up to a size.
pub async fn read_json(request: Request<Body>, limit: usize) -> Option<Value> {
    let body = axum::body::to_bytes(request.into_body(), limit)
        .await
        .ok()?;
    serde_json::from_slice(&body).ok()
}

async fn environment(http: Http) -> Response {
    json_response(StatusCode::OK, http.app.identity.environment().to_string())
}

async fn session(http: Http) -> Response {
    let app = http.app;
    match app.auth.session(&app.db, http.request.headers()).await {
        Ok(session) => json_response(
            StatusCode::OK,
            app.identity.session_state(session.as_ref()).to_string(),
        ),
        Err(error) => broken(error),
    }
}

/// Signs a browser in with the code of a pairing link.
async fn pair(http: Http) -> Response {
    let (app, headers) = (http.app, http.request.headers().clone());
    let body = read_json(http.request, 4096).await.unwrap_or_default();
    let Some(code) = body["credential"].as_str() else {
        return json_response(
            StatusCode::BAD_REQUEST,
            json!({ "_tag": "EnvironmentRequestInvalidError", "code": "invalid_request", "reason": "invalid_request", "traceId": time::uuid() }).to_string(),
        );
    };
    let session = match app.auth.pair(&app.db, &headers, code).await {
        Ok(Some(session)) => session,
        Ok(None) => return unauthorized(),
        Err(error) => return broken(error),
    };
    app.shared::<clients::Clients>().tell();
    let cookie = format!(
        "{}={}; Max-Age=2592000; Path=/; HttpOnly; SameSite=Lax",
        app.identity.cookie_name(),
        session.token
    );
    let mut response = json_response(
        StatusCode::OK,
        json!({
            "authenticated": true,
            "scopes": auth::legacy_scopes(&session.scopes),
            "permissions": session.scopes,
            "sessionMethod": "browser-session-cookie",
            "expiresAt": session.expires_at,
        })
        .to_string(),
    );
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(cookie) = cookie.parse() {
        headers.insert(header::SET_COOKIE, cookie);
    }
    response
}

fn refused(status: StatusCode, tag: &str, code: &str, reason: &str) -> Response {
    let error = json!({ "_tag": tag, "code": code, "reason": reason, "traceId": time::uuid() });
    json_response(status, error.to_string())
}

/// The app takes this answer as proof that the thread is gone.
fn no_thread() -> Response {
    refused(
        StatusCode::NOT_FOUND,
        "EnvironmentResourceNotFoundError",
        "not_found",
        "thread_not_found",
    )
}

/// The opening of a thread, which the app asks for before its socket is there. Of the shorter forms
/// it can ask for, this server knows one, and the answer says when it is used.
async fn bounded(http: Http) -> Response {
    let request = http.request;
    let asked = request.uri().query().unwrap_or_default().split('&');
    let compact = asked.into_iter().any(|flag| flag == "compactTurnItems=1");
    let path = request.uri().path();
    let id = path
        .strip_prefix(THREADS)
        .and_then(|rest| rest.strip_suffix("/bounded"))
        .and_then(serve::decode);
    let Some(id) = id else {
        return no_thread();
    };
    let found = http
        .app
        .db
        .read(move |connection| thread::bounded(connection, &id, compact))
        .await;
    match found {
        Ok(Some(body)) => opened(&body, http.app.identity.runs.newest(), request.headers()),
        Ok(None) => no_thread(),
        Err(error) => broken(error),
    }
}

/// The tag leaves out the server's run, so the app keeps an unchanged thread after a restart.
fn opened(body: &str, run: &str, request: &HeaderMap) -> Response {
    let hash = assets::hex(&Sha256::digest(body));
    let tag = format!("W/\"tbs-{}\"", &hash[..32]);
    let mut response = if serve::has(request, &tag) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        let rest = &body[1..];
        json_response(StatusCode::OK, format!(r#"{{"eventLogId":"{run}",{rest}"#))
    };
    let headers = response.headers_mut();
    serve::set(headers, header::ETAG, &tag);
    serve::set(headers, header::CACHE_CONTROL, "private, no-cache");
    response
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
        return scope_missing("orchestration:read");
    }
    let given = |name: &str| query.get(name).map(String::as_str).unwrap_or_default();
    let view = given("view");
    if view == "work" {
        // Only the original folds work away, so nobody can ask this server for the rest of it.
        return broken("folded work can only be read by the server that folded it".into());
    }
    if outside::is_outside(&thread_id) {
        return match outside::older(&app, &thread_id, given("cursor")).await {
            Ok(Some(page)) => json_response(StatusCode::OK, page),
            Ok(None) => no_thread(),
            Err(error) => broken(error),
        };
    }
    let asked = thread::Asked {
        cursor: given("cursor").trim().to_owned(),
        through: Some(given("throughEntryId").trim().to_owned()).filter(|id| !id.is_empty()),
        to_start: given("throughStart") == "1",
        detach: given("detach") == "1",
        conversation: view == "conversation",
        phone: view == "phone",
    };
    let page = app
        .db
        .read(move |connection| thread::history_page(connection, &thread_id, &asked))
        .await;
    match page {
        Ok(History::Page(page)) => json_response(StatusCode::OK, page),
        Ok(History::NoThread) => no_thread(),
        Ok(History::WrongCursor) => refused(
            StatusCode::BAD_REQUEST,
            "EnvironmentRequestInvalidError",
            "invalid_request",
            "invalid_history_cursor",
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
    #[cfg(windows)]
    if let (Ok(mut close), Ok(mut off), Ok(mut stop), Ok(mut shut)) = (
        tokio::signal::windows::ctrl_close(),
        tokio::signal::windows::ctrl_logoff(),
        tokio::signal::windows::ctrl_break(),
        tokio::signal::windows::ctrl_shutdown(),
    ) {
        // Closing the console window, signing out and shutting down leave a few seconds.
        tokio::select! {
            _ = close.recv() => {}
            _ = off.recv() => {}
            _ = stop.recv() => {}
            _ = shut.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// `ready` gets a pairing link once the server listens, and the server ends when `stop` does.
async fn serve(
    options: Options,
    ready: impl FnOnce(String),
    stop: impl Future<Output = ()> + Send + 'static,
) -> Result<(), Failure> {
    home::make_private(&options.data_dir)?;
    // Before anything is read or made, so two servers never share a folder.
    let _lock = home::lock(&options.data_dir)?;
    home::prepare(&options.data_dir)?;
    // Only this computer can connect, whatever the options say.
    let address = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), options.port);
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|error| format!("Port {} cannot be used: {error}", options.port))?;

    let (mut registry, mut parts) = (Registry::default(), ConfigParts::default());
    modules(&mut registry, &mut parts, &options.data_dir)?;
    let (modules, routes) = registry.finish();
    let db = Db::open(&options.data_dir)?;
    let app = App {
        auth: Auth::load(&options.data_dir, options.trusted_origins.clone())?,
        identity: Identity::load(&db, &options.data_dir, options.port).await?,
        settings: Settings::open(&options.data_dir),
        config: parts.finish(),
        modules,
        db,
    };
    let link = pairing_link(&app.db, &options).await?;
    let terminals = app.shared::<terminal::Terminals>();
    removals::go_on(&options.data_dir).await?;
    core::recover(&app).await?;
    phone_push::listen(&app);
    tokio::spawn(activity::follow_threads(app.clone()));
    tokio::spawn(preferences::follow(app.clone()));
    tokio::spawn(shortcuts::follow(app.clone()));
    tokio::spawn(moved::follow(app.clone()));
    tokio::spawn(secrets::sweep(app.clone()));
    tokio::spawn(upkeep::follow(app.clone()));
    tokio::spawn(core::settle_quiet_threads(app.clone()));
    tokio::spawn(core::judge_endings(app.clone()));
    tokio::spawn(core::close_idle_agents(app.clone()));
    tokio::spawn(core::follow_limited_threads(app.clone()));
    let looking = app.clone();
    tokio::spawn(async move {
        core::refresh_providers(&looking).await;
        core::follow_accounts(looking).await;
    });
    let closing = app.clone();
    let routes = routes
        .route(
            "/api/orchestration/threads/{thread_id}/history",
            get(history),
        )
        .route("/ws", get(socket))
        .fallback(missing)
        .with_state(app);
    ready(link);
    axum::serve(Listener(listener), routes)
        .with_graceful_shutdown(stop)
        .await?;
    core::stop(&closing).await?;
    closing.shared::<core::Core>().close().await;
    tokio::task::spawn_blocking(move || terminals.stop_all()).await?;
    Ok(())
}

/// Accepts connections that no other program gets. On Windows a program that is started takes over
/// what is open here, so an agent would keep the connection of a window that was closed.
struct Listener(tokio::net::TcpListener);

impl axum::serve::Listener for Listener {
    type Io = tokio::net::TcpStream;
    type Addr = std::net::SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        let (stream, address) = axum::serve::Listener::accept(&mut self.0).await;
        #[cfg(windows)]
        if let Err(error) = socket2::SockRef::from(&stream).set_no_inherit(true) {
            eprintln!("a connection could not be kept from other programs: {error}");
        }
        (stream, address)
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.0.local_addr()
    }
}

async fn start() -> Result<(), Failure> {
    match command()? {
        Command::Serve(options) => {
            let port = options.port;
            let ready = move |link| {
                println!("pairingUrl: {link}\nListening on http://127.0.0.1:{port}");
            };
            serve(options, ready, stop_asked()).await
        }
        Command::Pair(options) => {
            let link = pairing_link(&Db::open(&options.data_dir)?, &options).await?;
            println!("pairingUrl: {link}");
            Ok(())
        }
        Command::Import { from, to } => import(&from, &to),
    }
}

// Not called where this file is a library.
#[allow(dead_code)]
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

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, header};

    #[tokio::test]
    async fn an_unchanged_thread_is_not_sent_again() {
        let body = r#"{"snapshotSequence":1}"#;
        let first = super::opened(body, "a", &HeaderMap::new());
        assert_eq!(first.status(), 200);
        let mut request = HeaderMap::new();
        let tag = first.headers()[header::ETAG].clone();
        assert!(tag.as_bytes().starts_with(b"W/\"tbs-"));
        let sent = axum::body::to_bytes(first.into_body(), 100).await.unwrap();
        assert_eq!(sent, r#"{"eventLogId":"a","snapshotSequence":1}"#);
        request.insert(header::IF_NONE_MATCH, tag);
        // Also after a restart, but not when something changed.
        assert_eq!(super::opened(body, "b", &request).status(), 304);
        let changed = r#"{"snapshotSequence":2}"#;
        assert_eq!(super::opened(changed, "a", &request).status(), 200);
    }

    #[tokio::test]
    async fn no_two_modules_answer_the_same_question() {
        let (mut registry, mut config) = Default::default();
        let folder = std::env::temp_dir().join(format!("slop-modules-{}", crate::time::uuid()));
        std::fs::create_dir(&folder).unwrap();
        // It panics on a name that is taken.
        super::modules(&mut registry, &mut config, &folder).unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }
}
