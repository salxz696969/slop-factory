//! The WebSocket protocol: JSON requests, answered once (`Exit`) or as a stream (`Chunk`s).

use crate::auth::Session;
use crate::db::Failure;
use crate::{App, extra, files, review, shell, thread};
use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Semaphore, mpsc};
use tokio::task::AbortHandle;

const PART_BYTES: usize = 48 * 1024;
const PART_PREFIX: char = '\u{1e}';
/// A thread's changes in one go. More than this and the client gets a new snapshot instead.
const REPLAY_LIMIT: usize = 128;
const LIVE_BATCH: usize = 500;
const SESSION_CHECK: Duration = Duration::from_secs(15);
const STATUS_EVERY: Duration = Duration::from_secs(3);
const MAX_OPEN_REQUESTS: usize = 256;

/// Every message has some of these.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Frame {
    #[serde(rename = "_tag")]
    kind: String,
    #[serde(default)]
    id: Value,
    #[serde(default)]
    request_id: Value,
    #[serde(default)]
    tag: String,
    #[serde(default)]
    payload: Value,
}

/// One request's way back to the client.
#[derive(Clone)]
pub struct Reply {
    id: Arc<str>,
    out: mpsc::Sender<String>,
    window: Window,
}

/// Chunks the client has not confirmed yet are bounded, so a slow client slows the sender.
/// The client confirms `per_ack` chunks at once, so two such groups may be on their way.
#[derive(Clone)]
struct Window {
    free: Arc<Semaphore>,
    per_ack: usize,
}

impl Window {
    fn new(per_ack: usize) -> Self {
        Window {
            free: Arc::new(Semaphore::new(per_ack * 2)),
            per_ack,
        }
    }

    async fn take(&self) {
        if let Ok(permit) = self.free.acquire().await {
            permit.forget();
        }
    }

    fn confirm(&self) {
        let taken = (self.per_ack * 2).saturating_sub(self.free.available_permits());
        self.free.add_permits(self.per_ack.min(taken));
    }
}

impl Reply {
    /// `false` once the client is gone.
    pub async fn chunk(&self, values: &str) -> bool {
        self.window.take().await;
        let frame = format!(
            r#"{{"_tag":"Chunk","requestId":{},"values":[{values}]}}"#,
            self.id
        );
        self.out.send(frame).await.is_ok()
    }

    async fn exit(&self, outcome: Result<String, Value>) {
        let exit = match outcome {
            Ok(value) => format!(r#"{{"_tag":"Success","value":{value}}}"#),
            Err(cause) => json!({ "_tag": "Failure", "cause": [cause] }).to_string(),
        };
        let frame = format!(r#"{{"_tag":"Exit","requestId":{},"exit":{exit}}}"#, self.id);
        let _ = self.out.send(frame).await;
    }
}

/// An error the client's own types describe.
pub fn failed(error: Value) -> Value {
    json!({ "_tag": "Fail", "error": error })
}

fn defect(message: &str) -> Value {
    json!({ "_tag": "Die", "defect": { "name": "Error", "message": message } })
}

fn split(frame: String, parts: bool) -> Vec<String> {
    if !parts || frame.len() <= PART_BYTES {
        return vec![frame];
    }
    let mut out = Vec::with_capacity(frame.len() / PART_BYTES + 1);
    let mut rest = frame.as_str();
    while rest.len() > PART_BYTES {
        let mut end = PART_BYTES - 1;
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        let (part, remaining) = rest.split_at(end);
        let mut text = String::with_capacity(end + 1);
        text.push(PART_PREFIX);
        text.push_str(part);
        out.push(text);
        rest = remaining;
    }
    out.push(rest.to_owned());
    out
}

pub async fn serve(app: App, session: Session, socket: WebSocket, ack_window: usize, parts: bool) {
    let (mut sink, mut incoming) = socket.split();
    let (out, mut queue) = mpsc::channel::<String>(64);
    let writer = tokio::spawn(async move {
        while let Some(frame) = queue.recv().await {
            for part in split(frame, parts) {
                if sink.feed(Message::Text(part.into())).await.is_err() {
                    return;
                }
            }
            if sink.flush().await.is_err() {
                return;
            }
        }
    });
    let session = Arc::new(session);
    let mut open: HashMap<Arc<str>, (Reply, AbortHandle)> = HashMap::new();
    let mut check = tokio::time::interval(SESSION_CHECK);
    loop {
        let message = tokio::select! {
            message = incoming.next() => message,
            _ = check.tick() => {
                open.retain(|_, (_, task)| !task.is_finished());
                if app.auth.still_active(&app.db, &session).await {
                    continue;
                }
                break;
            }
        };
        let text = match message {
            Some(Ok(Message::Text(text))) => text,
            Some(Ok(Message::Close(_)) | Err(_)) | None => break,
            Some(Ok(_)) => continue,
        };
        // A frame is one message or a list of them.
        let raw = text.trim_start();
        let frames = if raw.starts_with('[') {
            serde_json::from_str::<Vec<Frame>>(raw)
        } else {
            serde_json::from_str::<Frame>(raw).map(|frame| vec![frame])
        };
        let Ok(frames) = frames else {
            break;
        };
        for frame in frames {
            match frame.kind.as_str() {
                "Request" => {
                    let reply = Reply {
                        id: frame.id.to_string().into(),
                        out: out.clone(),
                        window: Window::new(ack_window),
                    };
                    if open.len() >= MAX_OPEN_REQUESTS {
                        open.retain(|_, (_, task)| !task.is_finished());
                        if open.len() >= MAX_OPEN_REQUESTS {
                            reply.exit(Err(defect("Too many open requests."))).await;
                            continue;
                        }
                    }
                    let (app, session, answer) = (app.clone(), session.clone(), reply.clone());
                    let task = tokio::spawn(async move {
                        let outcome =
                            handle(&app, &session, &frame.tag, frame.payload, &answer).await;
                        answer.exit(outcome).await;
                    });
                    open.insert(reply.id.clone(), (reply, task.abort_handle()));
                }
                "Ack" => {
                    if let Some((reply, _)) = open.get(frame.request_id.to_string().as_str()) {
                        reply.window.confirm();
                    }
                }
                "Interrupt" => {
                    if let Some((reply, task)) = open.remove(frame.request_id.to_string().as_str())
                    {
                        task.abort();
                        let cause = json!({ "_tag": "Interrupt", "fiberId": null });
                        reply.exit(Err(cause)).await;
                    }
                }
                "Ping" => {
                    let _ = out.send(r#"{"_tag":"Pong"}"#.to_owned()).await;
                }
                _ => {}
            }
        }
    }
    for (_, task) in open.into_values() {
        task.abort();
    }
    writer.abort();
}

/// What a method needs, as `RpcAuthorization.ts` says. A method missing here is not offered.
fn required_scope(method: &str) -> Option<&'static str> {
    Some(match method {
        "projects.listEntries"
        | "projects.readFile"
        | "review.getBranchCommits"
        | "review.getDiffFileContents"
        | "review.getDiffPreview" => "filesystem:read",
        "subscribeAuthAccess" => "access:read",
        "subscribeTerminalMetadata" => "terminal:read",
        "preview.list" | "preview.reportProfiles" | "subscribePreviewEvents" => "preview:operate",
        "orchestration.dispatchCommand" => "orchestration:operate",
        "subscribeServerConfig"
        | "subscribeServerLifecycle"
        | "subscribeProjectClones"
        | "subscribeVcsBranch"
        | "subscribeVcsStatus"
        | "subscribeHtmlPreviewTheme"
        | "server.probe"
        | "server.refreshProviders"
        | "server.getHostResources"
        | "server.getProviderRuntimeModeLimits"
        | "server.reportClientActivity"
        | "peerLinks.names"
        | "orchestration.getTurnItem"
        | "orchestration.subscribePromptSuggestion"
        | "orchestration.subscribeShell"
        | "orchestration.subscribeThread" => "orchestration:read",
        _ => return None,
    })
}

async fn handle(
    app: &App,
    session: &Session,
    method: &str,
    payload: Value,
    reply: &Reply,
) -> Result<String, Value> {
    let call = extra::Call {
        app,
        session,
        method,
        payload: &payload,
    };
    if let Some(outcome) = extra::answer(call).await {
        return outcome.unwrap_or_else(|error| {
            eprintln!("{method} failed: {error}");
            Err(defect("The Rust server could not answer this request."))
        });
    }
    let Some(scope) = required_scope(method) else {
        return Err(defect("The Rust server does not do this yet."));
    };
    if !session.allows(scope) {
        return Err(failed(json!({
            "_tag": "EnvironmentAuthorizationError",
            "message": format!("The authenticated token is missing required scope: {scope}."),
            "requiredScope": scope,
            "requiredPermission": scope,
        })));
    }
    run(app, session, method, payload, reply)
        .await
        .unwrap_or_else(|error| {
            // The reason stays here: it can name files or repeat stored text.
            eprintln!("{method} failed: {error}");
            Err(defect("The Rust server could not answer this request."))
        })
}

type Outcome = Result<Result<String, Value>, Failure>;

async fn run(app: &App, session: &Session, method: &str, payload: Value, reply: &Reply) -> Outcome {
    let text = |name: &str| payload[name].as_str().unwrap_or_default().to_owned();
    let answer = match method {
        "orchestration.subscribeShell" => return subscribe_shell(app, &payload, reply).await,
        "orchestration.subscribeThread" => return subscribe_thread(app, &payload, reply).await,
        "orchestration.getTurnItem" => {
            let (thread_id, item_id) = (text("threadId"), text("itemId"));
            let item = app
                .db
                .read(move |connection| thread::turn_item(connection, &thread_id, &item_id))
                .await?;
            item.unwrap_or_else(|| "null".to_owned())
        }
        "orchestration.dispatchCommand" => {
            return Ok(Err(failed(json!({
                "_tag": "OrchestrationV2DispatchCommandError",
                "commandId": payload["commandId"],
                "commandType": payload["type"],
                "message": "The Rust server only reads. Use the normal server to change things.",
            }))));
        }
        "subscribeServerConfig" => {
            stream(
                reply,
                app.identity
                    .server_config(session, app.now().await?)
                    .to_string(),
            )
            .await
        }
        "subscribeServerLifecycle" => {
            let events = app.identity.lifecycle(app.now().await?);
            let events: Vec<_> = events
                .as_array()
                .into_iter()
                .flatten()
                .map(Value::to_string)
                .collect();
            stream(reply, events.join(",")).await
        }
        // Nothing here ever changes on this server, so each says so once and stays open.
        "subscribeProjectClones" => stream(reply, "[]".into()).await,
        "subscribePromptSuggestion" | "orchestration.subscribePromptSuggestion" => {
            stream(reply, "null".into()).await
        }
        "subscribeHtmlPreviewTheme" => stream(reply, "true".into()).await,
        "subscribeTerminalMetadata" => {
            let managed = json!({ "type": "snapshot", "terminals": [], "managerId": "rust" });
            stream(reply, managed.to_string()).await
        }
        "subscribeVcsBranch" => stream(reply, files::branch(&text("cwd")).await.to_string()).await,
        "subscribeVcsStatus" => return subscribe_status(app, &text("cwd"), &payload, reply).await,
        "review.getBranchCommits" => return Ok(review::commits(&app.db, &payload).await),
        "review.getDiffFileContents" => {
            return Ok(review::contents(&app.db, &app.identity.data_dir, &payload).await);
        }
        "review.getDiffPreview" => {
            return Ok(review::preview(&app.db, &payload, app.now().await?).await);
        }
        "subscribePreviewEvents" | "subscribeAuthAccess" => std::future::pending().await,
        "preview.list" => r#"{"sessions":[],"serverEpoch":"rust","revision":0}"#.to_owned(),
        "peerLinks.names" => r#"{"links":[]}"#.to_owned(),
        "server.getProviderRuntimeModeLimits" => r#"{"limits":[]}"#.to_owned(),
        "server.refreshProviders" => r#"{"providers":[]}"#.to_owned(),
        "server.getHostResources" => files::host_resources().await?.to_string(),
        "projects.listEntries" => {
            return Ok(files::list_entries(&text("cwd"), &text("directoryPath")).await);
        }
        "projects.readFile" => {
            let missing_is_fine = payload["allowMissing"] == true;
            let data_dir = app.identity.data_dir.clone();
            return Ok(files::read_file(
                &data_dir,
                &text("cwd"),
                &text("relativePath"),
                missing_is_fine,
            )
            .await);
        }
        _ => "null".to_owned(),
    };
    Ok(Ok(answer))
}

/// Sends one value and holds the stream open until the client ends it.
async fn stream(reply: &Reply, values: String) -> String {
    reply.chunk(&values).await;
    std::future::pending().await
}

/// Looks again every few seconds, but only while someone watches this project.
async fn subscribe_status(app: &App, cwd: &str, payload: &Value, reply: &Reply) -> Outcome {
    let mut last = Value::Null;
    let mut tag = "snapshot";
    loop {
        let mut status = match review::status(&app.db, cwd).await {
            Ok(status) => status,
            Err(cause) if tag == "snapshot" => return Ok(Err(cause)),
            // Git can fail for a moment while something else changes the repository.
            Err(_) => last.clone(),
        };
        if status != last {
            last = status.clone();
            if payload["omitWorkingTreeFiles"] == true {
                status["workingTree"]["files"] = json!([]);
                status["workingTree"]["filesOmitted"] = true.into();
            }
            let mut event = json!({ "_tag": tag, "local": status });
            if tag == "snapshot" {
                event["remote"] = Value::Null;
            }
            if !reply.chunk(&event.to_string()).await {
                return Ok(Ok("null".into()));
            }
            tag = "localUpdated";
        }
        tokio::time::sleep(STATUS_EVERY).await;
    }
}

fn synchronized(app: &App, payload: &Value) -> String {
    if payload["requestCompletionMarker"] != true {
        return String::new();
    }
    let id = &*app.identity.event_log_id;
    if payload["eventLogId"] == id {
        r#",{"kind":"synchronized"}"#.to_owned()
    } else {
        format!(r#",{{"kind":"synchronized","eventLogId":"{id}"}}"#)
    }
}

/// A cursor holds only within the log it is from, and never past its end.
fn cursor(app: &App, payload: &Value) -> Option<i64> {
    let same_log = payload["eventLogId"] == *app.identity.event_log_id;
    payload["afterSequence"]
        .as_i64()
        .filter(|after| same_log && *after <= *app.live.borrow())
}

async fn subscribe_shell(app: &App, payload: &Value, reply: &Reply) -> Outcome {
    let mut live = app.live.clone();
    let log = app.identity.event_log_id.clone();
    let (mut last, first) = app
        .db
        .read(move |connection| shell::snapshot(connection, &log))
        .await?;
    if !reply.chunk(&(first + &synchronized(app, payload))).await {
        return Ok(Ok("null".to_owned()));
    }
    while live.wait_for(|sequence| *sequence > last).await.is_ok() {
        let after = last;
        let (sequence, items) = app
            .db
            .read(move |connection| shell::changes_after(connection, after))
            .await?;
        last = sequence;
        if !items.is_empty() && !reply.chunk(&items.join(",")).await {
            break;
        }
    }
    Ok(Ok("null".to_owned()))
}

async fn subscribe_thread(app: &App, payload: &Value, reply: &Reply) -> Outcome {
    let mut live = app.live.clone();
    let thread_id: Arc<str> = payload["threadId"].as_str().unwrap_or_default().into();
    let bounded = payload["acceptBoundedSnapshot"] == true;
    let id = thread_id.clone();
    let after = cursor(app, payload);
    let first = app
        .db
        .read(move |connection| {
            if let Some(after) = after {
                let (last, items) = thread::events_after(connection, &id, after, REPLAY_LIMIT + 1)?;
                if items.len() <= REPLAY_LIMIT && thread::holds(connection, after)? {
                    return Ok(Some((last, items.join(","))));
                }
            }
            thread::snapshot(connection, &id, bounded)
        })
        .await?;
    let Some((mut last, first)) = first else {
        return Ok(Err(failed(json!({
            "_tag": "OrchestrationV2GetThreadProjectionError",
            "threadId": &*thread_id,
            "message": format!("Failed to load orchestration V2 thread {thread_id}"),
        }))));
    };
    let opening = first + &synchronized(app, payload);
    let opening = opening.trim_start_matches(',');
    if !opening.is_empty() && !reply.chunk(opening).await {
        return Ok(Ok("null".to_owned()));
    }
    while live.wait_for(|sequence| *sequence > last).await.is_ok() {
        let newest = *live.borrow();
        // Everything up to `newest`, in batches: another thread's events also move the sequence.
        loop {
            let (id, after) = (thread_id.clone(), last);
            let (sequence, items) = app
                .db
                .read(move |connection| thread::events_after(connection, &id, after, LIVE_BATCH))
                .await?;
            if sequence == after {
                last = newest.max(last);
                break;
            }
            last = sequence;
            if !reply.chunk(&items.join(",")).await {
                return Ok(Ok("null".to_owned()));
            }
        }
    }
    Ok(Ok("null".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_join_into_the_frame() {
        let frame = "aé😀".repeat(PART_BYTES / 3);
        let parts = split(frame.clone(), true);
        assert!(parts.len() > 1);
        assert!(parts.iter().all(|part| part.len() <= PART_BYTES));
        let (last, held) = parts.split_last().unwrap();
        assert!(!last.starts_with(PART_PREFIX));
        let mut joined: String = held
            .iter()
            .map(|part| part.strip_prefix(PART_PREFIX).unwrap())
            .collect();
        joined.push_str(last);
        assert_eq!(joined, frame);
        assert_eq!(split(frame.clone(), false), [frame]);
    }

    #[tokio::test]
    async fn one_confirmation_frees_a_whole_group() {
        let window = Window::new(4);
        for _ in 0..8 {
            window.take().await;
        }
        assert_eq!(window.free.available_permits(), 0);
        window.confirm();
        assert_eq!(window.free.available_permits(), 4);
        for _ in 0..5 {
            window.confirm();
        }
        assert_eq!(window.free.available_permits(), 8);
    }

    #[test]
    fn reads_the_frames_the_app_sends() {
        let read = |text| serde_json::from_str::<Frame>(text).unwrap();
        let request = read(r#"{"_tag":"Request","id":0,"tag":"a","payload":{"b":1},"headers":[]}"#);
        assert_eq!(
            (request.id.to_string().as_str(), request.tag.as_str()),
            ("0", "a")
        );
        assert_eq!(request.payload["b"], 1);
        assert_eq!(read(r#"{"_tag":"Ack","requestId":12}"#).request_id, 12);
        assert_eq!(read(r#"{"_tag":"Eof"}"#).kind, "Eof");
    }
}
