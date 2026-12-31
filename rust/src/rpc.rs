//! The WebSocket protocol: JSON requests, answered once (`Exit`) or as a stream (`Chunk`s).

use crate::auth::Session;
use crate::registry::{Call, Outcome, Registry};
use crate::{App, shell, thread};
use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::{Semaphore, mpsc};
use tokio::task::AbortHandle;

const PART_BYTES: usize = 48 * 1024;
const PART_PREFIX: char = '\u{1e}';
const LIVE_BATCH: usize = 500;
const SESSION_CHECK: Duration = Duration::from_secs(15);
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
    /// The socket it came from, since one session can have several windows.
    pub connection: u64,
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
    size: usize,
}

impl Window {
    fn new(per_ack: usize) -> Self {
        Self::of(per_ack, per_ack * 2)
    }

    fn of(per_ack: usize, size: usize) -> Self {
        Window {
            free: Arc::new(Semaphore::new(size)),
            per_ack,
            size,
        }
    }

    /// The client confirms the output of a terminal piece by piece, whatever it does elsewhere.
    fn for_method(method: &str, ack_window: usize) -> Self {
        match method {
            "terminal.attach" | "terminal.observe" => Self::of(1, 8),
            _ => Self::new(ack_window),
        }
    }

    /// `false` when nobody confirms any more.
    async fn take(&self) -> bool {
        self.free.acquire().await.map(|it| it.forget()).is_ok()
    }

    fn close(&self) {
        self.free.close();
    }

    fn confirm(&self) {
        let taken = self.size.saturating_sub(self.free.available_permits());
        self.free.add_permits(self.per_ack.min(taken));
    }
}

impl Reply {
    /// `false` once the client is gone.
    pub async fn chunk(&self, values: &str) -> bool {
        if !self.window.take().await {
            return false;
        }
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

pub fn defect(message: &str) -> Value {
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
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let connection = NEXT.fetch_add(1, Ordering::Relaxed);
    // What is typed into a terminal must arrive in order, so it is handled one at a time.
    let (typed, mut in_order) = mpsc::unbounded_channel::<(Frame, Reply)>();
    let typing = tokio::spawn({
        let (app, session) = (app.clone(), session.clone());
        async move {
            while let Some((frame, reply)) = in_order.recv().await {
                answer(app.clone(), session.clone(), frame, reply).await;
            }
        }
    });
    let mut open = Requests::default();
    let _connected = crate::clients::connect(&app, &session.id).await;
    let work = async {
        loop {
            let text = match incoming.next().await {
                Some(Ok(Message::Text(text))) => text,
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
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
                return;
            };
            for frame in frames {
                match frame.kind.as_str() {
                    "Request" => {
                        let reply = Reply {
                            connection,
                            id: frame.id.to_string().into(),
                            out: out.clone(),
                            window: Window::for_method(&frame.tag, ack_window),
                        };
                        if frame.tag == "terminal.write" {
                            let _ = typed.send((frame, reply));
                            continue;
                        }
                        let task = answer(app.clone(), session.clone(), frame, reply.clone());
                        if !open.start(&reply, task) {
                            reply.exit(Err(defect("Too many open requests."))).await;
                        }
                    }
                    "Ack" => {
                        if let Some((reply, _)) = open.0.get(frame.request_id.to_string().as_str())
                        {
                            reply.window.confirm();
                        }
                    }
                    "Interrupt" => {
                        if let Some((reply, task)) =
                            open.0.remove(frame.request_id.to_string().as_str())
                        {
                            task.abort();
                            reply.window.close();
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
    };
    // Beside the work and not in it, so that a client that is slow to read cannot put it off.
    tokio::select! {
        biased;
        () = session_lost(&app, &session) => {}
        () = work => {}
    }
    drop(open);
    typing.abort();
    writer.abort();
}

/// Returns when the session of a connection was taken away or is over.
async fn session_lost(app: &App, session: &Session) {
    let mut clients = app.shared::<crate::clients::Clients>().changes();
    let mut check = tokio::time::interval(SESSION_CHECK);
    loop {
        tokio::select! {
            _ = check.tick() => {}
            _ = clients.changed() => {}
        }
        if !app.auth.still_active(&app.db, session).await {
            return;
        }
    }
}

/// The requests of one connection that still run. They end with it.
#[derive(Default)]
struct Requests(HashMap<Arc<str>, (Reply, AbortHandle)>);

impl Requests {
    /// `false` when there are too many. One whose id is in use is ignored, as in the original:
    /// an answer would end the request that has the id.
    fn start(&mut self, reply: &Reply, task: impl Future<Output = ()> + Send + 'static) -> bool {
        self.0.retain(|_, (_, task)| !task.is_finished());
        if self.0.contains_key(&reply.id) {
            return true;
        }
        if self.0.len() >= MAX_OPEN_REQUESTS {
            return false;
        }
        let task = tokio::spawn(task).abort_handle();
        self.0.insert(reply.id.clone(), (reply.clone(), task));
        true
    }
}

impl Drop for Requests {
    fn drop(&mut self) {
        for (reply, task) in self.0.values() {
            task.abort();
            reply.window.close();
        }
    }
}

async fn answer(app: App, session: Arc<Session>, frame: Frame, reply: Reply) {
    let modules = app.modules.clone();
    let call = Call {
        app,
        session,
        payload: frame.payload,
        reply: reply.clone(),
    };
    reply.exit(modules.run(&frame.tag, call).await).await;
}

/// The methods of the server itself and of the thread list and threads.
pub fn register(registry: &mut Registry) {
    let read = "orchestration:read";
    registry.method("orchestration.subscribeShell", read, |call| async move {
        subscribe_shell(&call.app, &call.payload, &call.reply).await
    });
    registry.method("orchestration.subscribeThread", read, |call| async move {
        subscribe_thread(&call.app, &call.payload, &call.reply).await
    });
    registry.method("orchestration.getTurnItem", read, |call| async move {
        let (thread_id, item_id) = (call.text("threadId"), call.text("itemId"));
        let item = call
            .app
            .db
            .read(move |connection| thread::turn_item(connection, &thread_id, &item_id))
            .await?;
        Ok(Ok(item.unwrap_or_else(|| "null".to_owned())))
    });
    registry.method("subscribeServerLifecycle", read, |call| async move {
        let events = call.app.identity.lifecycle(crate::time::now());
        let events: Vec<_> = events
            .as_array()
            .into_iter()
            .flatten()
            .map(Value::to_string)
            .collect();
        Ok(Ok(stream(&call.reply, events.join(",")).await))
    });
    // Nothing here ever changes on this server, so each says so once and stays open.
    for (name, first) in [
        ("orchestration.subscribePromptSuggestion", "null"),
        ("subscribeHtmlPreviewTheme", "true"),
    ] {
        registry.method(name, read, move |call| async move {
            Ok(Ok(stream(&call.reply, first.to_owned()).await))
        });
    }
    for (name, scope, answer) in [
        ("preview.reportProfiles", "preview:operate", "null"),
        ("peerLinks.names", read, r#"{"links":[]}"#),
        (
            "server.getProviderRuntimeModeLimits",
            read,
            r#"{"limits":[]}"#,
        ),
        ("server.probe", read, "null"),
        ("server.reportClientActivity", read, "null"),
    ] {
        registry.method(
            name,
            scope,
            move |_| async move { Ok(Ok(answer.to_owned())) },
        );
    }
}

/// Sends one value and holds the stream open until the client ends it.
pub async fn stream(reply: &Reply, values: String) -> String {
    reply.chunk(&values).await;
    std::future::pending().await
}

/// Says that the app has everything. `through` is how far, after a list of only the changes.
fn synchronized(app: &App, payload: &Value, through: Option<i64>) -> String {
    if payload["requestCompletionMarker"] != true {
        return String::new();
    }
    let mut marker = json!({ "kind": "synchronized" });
    if let Some(through) = through {
        marker["throughSequence"] = through.into();
    }
    let id = app.identity.runs.newest();
    if payload["eventLogId"] != id {
        marker["eventLogId"] = id.into();
    }
    format!(",{marker}")
}

/// The place to go on from, if this log really holds it.
fn cursor(app: &App, payload: &Value) -> Option<i64> {
    let log = payload["eventLogId"].as_str();
    payload["afterSequence"]
        .as_i64()
        .filter(|after| app.identity.runs.holds(log, *after) && *after <= *app.db.events().borrow())
}

/// The threads of this app, and beside them the chats that others started.
async fn subscribe_shell(app: &App, payload: &Value, reply: &Reply) -> Outcome {
    if payload["outsideChats"] != true {
        return subscribe_own(app, payload, reply).await;
    }
    tokio::select! {
        outcome = subscribe_own(app, payload, reply) => outcome,
        () = async {
            crate::outside::tell(app, reply).await;
            std::future::pending::<()>().await;
        } => Ok(Ok("null".to_owned())),
    }
}

async fn subscribe_own(app: &App, payload: &Value, reply: &Reply) -> Outcome {
    let mut live = app.db.events();
    let runs = app.identity.runs.clone();
    let without = shell::Without {
        idle: payload["omitIdleSubagents"] == true,
        older: payload["omitOlderSettled"] == true,
    };
    let after = cursor(app, payload);
    let (mut follower, first, resumed) = app
        .db
        .read(move |connection| shell::Follower::open(connection, runs.newest(), after, without))
        .await?;
    let through = resumed.then_some(follower.last);
    let opening = first.join(",") + &synchronized(app, payload, through);
    let opening = opening.trim_start_matches(',');
    if !opening.is_empty() && !reply.chunk(opening).await {
        return Ok(Ok("null".to_owned()));
    }
    loop {
        let last = follower.last;
        if live.wait_for(|sequence| *sequence > last).await.is_err() {
            break;
        }
        let items;
        (follower, items) = app
            .db
            .read(move |connection| {
                let items = follower.changes(connection)?;
                Ok((follower, items))
            })
            .await?;
        if !items.is_empty() && !reply.chunk(&items.join(",")).await {
            break;
        }
    }
    Ok(Ok("null".to_owned()))
}

async fn subscribe_thread(app: &App, payload: &Value, reply: &Reply) -> Outcome {
    let mut live = app.db.events();
    let thread_id: Arc<str> = payload["threadId"].as_str().unwrap_or_default().into();
    let phone = payload["phoneSnapshot"] == true;
    let bounded = phone || payload["acceptBoundedSnapshot"] == true;
    let id = thread_id.clone();
    let after = cursor(app, payload);
    if crate::outside::is_outside(&thread_id) {
        if crate::outside::follow(app, &thread_id, reply)
            .await?
            .is_some()
        {
            return Ok(Ok("null".to_owned()));
        }
        return Ok(Err(failed(json!({
            "_tag": "OrchestrationV2GetThreadProjectionError", "threadId": &*thread_id,
            "message": "This chat is not there any more.",
        }))));
    }
    let first = app
        .db
        .read(move |connection| {
            if let Some(after) = after
                && let Some(missed) = thread::missed(connection, &id, after)?
            {
                return Ok(Some((missed.last, missed.items.join(","))));
            }
            thread::snapshot(connection, &id, bounded, phone)
        })
        .await?;
    let Some((mut last, first)) = first else {
        return Ok(Err(failed(json!({
            "_tag": "OrchestrationV2GetThreadProjectionError",
            "threadId": &*thread_id,
            "message": format!("Failed to load orchestration V2 thread {thread_id}"),
        }))));
    };
    let opening = first + &synchronized(app, payload, None);
    let opening = opening.trim_start_matches(',');
    if !opening.is_empty() && !reply.chunk(opening).await {
        return Ok(Ok("null".to_owned()));
    }
    while live.wait_for(|sequence| *sequence > last).await.is_ok() {
        let newest = *live.borrow();
        // Everything up to `newest`, in batches: another thread's events also move the sequence.
        loop {
            let (id, after) = (thread_id.clone(), last);
            let events = app
                .db
                .read(move |connection| thread::events_after(connection, &id, after, LIVE_BATCH))
                .await?;
            if events.last == after {
                last = newest.max(last);
                break;
            }
            last = events.last;
            if !reply.chunk(&events.items.join(",")).await {
                return Ok(Ok("null".to_owned()));
            }
        }
    }
    Ok(Ok("null".to_owned()))
}

/// A way back that a test reads from. Nothing confirms its chunks, so there may be any number.
#[cfg(test)]
pub fn test_reply(connection: u64) -> (Reply, mpsc::Receiver<String>) {
    let (out, answers) = mpsc::channel(1);
    let reply = Reply {
        connection,
        id: "1".into(),
        out,
        window: Window::of(1, Semaphore::MAX_PERMITS),
    };
    (reply, answers)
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

    #[tokio::test]
    async fn a_second_request_with_an_open_id_never_starts() {
        let (reply, _out) = test_reply(1);
        let held = Arc::new(());
        let task = |held: Arc<()>| async move {
            let _held = held;
            std::future::pending::<()>().await;
        };
        let mut open = Requests::default();
        assert!(open.start(&reply, task(held.clone())));
        assert!(open.start(&reply, task(held.clone())));
        assert_eq!((open.0.len(), Arc::strong_count(&held)), (1, 2));
        for at in 1..MAX_OPEN_REQUESTS {
            let id = at.to_string() + "x";
            let other = Reply {
                id: id.into(),
                ..reply.clone()
            };
            assert!(open.start(&other, task(held.clone())));
        }
        let one_more = Reply {
            id: "more".into(),
            ..reply.clone()
        };
        assert!(!open.start(&one_more, task(held.clone())));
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
