//! Speaks the WebSocket protocol of the servers, on a thread of its own.

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{LazyLock, mpsc};
use std::time::Duration;
use tokio::sync::mpsc as queue;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const PART_PREFIX: char = '\u{1e}';
/// The server may have twice this many unconfirmed chunks of one stream under way.
const ACK_WINDOW: u32 = 4;
const PING: Duration = Duration::from_secs(10);

pub enum Event {
    Up,
    /// No connection. The window keeps what it has and the client tries again.
    Down,
    /// The server does not know this session any more.
    SignedOut,
    Values(u64, Vec<Value>),
    Done(u64, Result<Value, String>),
}

#[derive(Debug)]
pub enum Order {
    Request {
        id: u64,
        tag: String,
        payload: Value,
    },
    Cancel(u64),
    /// The window has taken in a chunk of this stream.
    Heard(u64),
}

pub struct Client {
    next: Cell<u64>,
    orders: queue::UnboundedSender<Order>,
    pub events: mpsc::Receiver<Event>,
}

impl Client {
    /// `wake` is called after each event, so that a window at rest draws again.
    pub fn start(address: &str, cookie: String, wake: impl Fn() + Send + 'static) -> Self {
        let (orders, taken) = queue::unbounded_channel();
        let (sender, events) = mpsc::channel();
        let url = format!(
            "{}/ws?orchestrationProtocol=2&frameParts=1&ackWindow={ACK_WINDOW}",
            address.replacen("http", "ws", 1)
        );
        let send = move |event| {
            let kept = sender.send(event).is_ok();
            wake();
            kept
        };
        std::thread::Builder::new()
            .name("connection".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
                if let Ok(runtime) = runtime {
                    runtime.block_on(stay_connected(url, cookie, taken, send));
                }
            })
            .ok();
        Client { next: Cell::new(1), orders, events }
    }

    /// A client whose server is the test.
    #[cfg(test)]
    pub fn for_test() -> (Self, queue::UnboundedReceiver<Order>, mpsc::Sender<Event>) {
        let (orders, taken) = queue::unbounded_channel();
        let (sender, events) = mpsc::channel();
        (Client { next: Cell::new(1), orders, events }, taken, sender)
    }

    /// Asks the server for something. The answers carry the number this returns.
    pub fn request(&self, tag: impl Into<String>, payload: Value) -> u64 {
        let id = self.next.replace(self.next.get() + 1);
        let _ = self.orders.send(Order::Request { id, tag: tag.into(), payload });
        id
    }

    pub fn cancel(&self, id: u64) {
        let _ = self.orders.send(Order::Cancel(id));
    }

    /// Says that a chunk was taken in. The server sends only so many ahead, so a window that does not get to
    /// it, for example because it is hidden, does not fill the memory.
    pub fn heard(&self, id: u64) {
        let _ = self.orders.send(Order::Heard(id));
    }
}

async fn stay_connected(
    url: String,
    cookie: String,
    mut orders: queue::UnboundedReceiver<Order>,
    send: impl Fn(Event) -> bool,
) {
    let mut wait = Duration::from_millis(250);
    loop {
        match connect(&url, &cookie).await {
            Ok(socket) => {
                wait = Duration::from_millis(250);
                if !send(Event::Up) || !talk(socket, &mut orders, &send).await {
                    return;
                }
            }
            Err(Refused::Session) => {
                send(Event::SignedOut);
                return;
            }
            Err(Refused::Connection) => {}
        }
        if !send(Event::Down) {
            return;
        }
        let end = tokio::time::Instant::now() + wait;
        wait = (wait * 2).min(Duration::from_secs(5));
        // What is asked for meanwhile cannot be answered, and must not wait for ever.
        loop {
            tokio::select! {
                () = tokio::time::sleep_until(end) => break,
                order = orders.recv() => match order {
                    Some(Order::Request { id, .. }) => {
                        if !send(Event::Done(id, Err(AWAY.into()))) {
                            return;
                        }
                    }
                    Some(Order::Cancel(_) | Order::Heard(_)) => {}
                    None => return,
                },
            }
        }
    }
}

enum Refused {
    Session,
    Connection,
}

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect(url: &str, cookie: &str) -> Result<Socket, Refused> {
    use tokio_tungstenite::tungstenite::{Error, protocol::WebSocketConfig};
    let mut request = url.into_client_request().map_err(|_| Refused::Connection)?;
    let cookie = cookie.parse().map_err(|_| Refused::Session)?;
    request.headers_mut().insert("cookie", cookie);
    let config = WebSocketConfig::default().max_message_size(Some(256 << 20)).max_frame_size(Some(64 << 20));
    match tokio_tungstenite::connect_async_with_config(request, Some(config), true).await {
        Ok((socket, _)) => Ok(socket),
        Err(Error::Http(response)) if matches!(response.status().as_u16(), 401 | 403) => Err(Refused::Session),
        Err(_) => Err(Refused::Connection),
    }
}

/// Returns `false` when the window is gone.
async fn talk(socket: Socket, orders: &mut queue::UnboundedReceiver<Order>, send: &impl Fn(Event) -> bool) -> bool {
    let (mut sink, mut incoming) = socket.split();
    let mut open: HashMap<u64, (String, u32)> = HashMap::new();
    let mut held = String::new();
    let mut ping = tokio::time::interval(PING);
    let mut heard = true;
    let alive = 'talking: loop {
        let mut out = Vec::new();
        tokio::select! {
            order = orders.recv() => match order {
                Some(Order::Request { id, tag, payload }) => {
                    open.insert(id, (tag.clone(), 0));
                    out.push(json!({ "_tag": "Request", "id": id, "tag": tag, "payload": payload, "headers": [] }));
                }
                Some(Order::Cancel(id)) => {
                    if open.remove(&id).is_some() {
                        out.push(json!({ "_tag": "Interrupt", "requestId": id }));
                    }
                }
                Some(Order::Heard(id)) => {
                    if let Some((tag, chunks)) = open.get_mut(&id) {
                        *chunks += 1;
                        // The output of a terminal is confirmed piece by piece.
                        if tag.starts_with("terminal.") || *chunks % ACK_WINDOW == 0 {
                            out.push(json!({ "_tag": "Ack", "requestId": id }));
                        }
                    }
                }
                None => break false,
            },
            _ = ping.tick() => {
                if !std::mem::take(&mut heard) {
                    break true;
                }
                out.push(json!({ "_tag": "Ping" }));
            }
            message = incoming.next() => {
                let text = match message {
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break true,
                    Some(Ok(_)) => continue,
                };
                heard = true;
                if let Some(part) = text.strip_prefix(PART_PREFIX) {
                    held.push_str(part);
                    continue;
                }
                let parsed = if held.is_empty() {
                    serde_json::from_str(&text)
                } else {
                    held.push_str(&text);
                    serde_json::from_str(&std::mem::take(&mut held))
                };
                let frames = match parsed {
                    Ok(Value::Array(frames)) => frames,
                    Ok(frame) => vec![frame],
                    Err(_) => break true,
                };
                for mut frame in frames {
                    let id = match &frame["requestId"] {
                        Value::String(id) => id.parse().unwrap_or(0),
                        id => id.as_u64().unwrap_or(0),
                    };
                    match frame["_tag"].as_str() {
                        Some("Chunk") => {
                            if !open.contains_key(&id) {
                                continue;
                            }
                            let values = match frame["values"].take() {
                                Value::Array(values) => values,
                                _ => Vec::new(),
                            };
                            if !send(Event::Values(id, values)) {
                                break 'talking false;
                            }
                        }
                        Some("Exit") => {
                            if open.remove(&id).is_none() {
                                continue;
                            }
                            let mut exit = frame["exit"].take();
                            let outcome = if exit["_tag"] == "Success" {
                                Ok(exit["value"].take())
                            } else {
                                Err(reason(&exit["cause"]))
                            };
                            if !send(Event::Done(id, outcome)) {
                                break 'talking false;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        for frame in out {
            if sink.send(Message::text(frame.to_string())).await.is_err() {
                break 'talking true;
            }
        }
    };
    for id in open.into_keys() {
        send(Event::Done(id, Err(LOST.into())));
    }
    alive
}

/// Nothing was sent.
pub const AWAY: &str = "Not connected to the server.";
/// Nobody knows whether a request arrived.
pub const LOST: &str = "The connection to the server was lost.";

pub const BINARY_FILE: &str = "No preview for this binary file.";

/// A file was not saved, because it is not what it was when it was read.
pub const CHANGED_ON_DISK: &str = "Another program changed the file.";

/// The words for a person out of a failed answer.
fn reason(cause: &Value) -> String {
    let first = cause.get(0).unwrap_or(cause);
    if first["error"]["_tag"] == "ProjectReadFileError" && first["error"]["failure"] == "binary_file" {
        return BINARY_FILE.into();
    }
    // Its message names only the file and the folder.
    if first.pointer("/error/failure").is_some_and(|failure| failure == "changed_on_disk") {
        return CHANGED_ON_DISK.into();
    }
    ["/error/message", "/error/detail", "/defect/message", "/defect", "/error/_tag"]
        .iter()
        .find_map(|path| first.pointer(path)?.as_str())
        .unwrap_or("The server could not answer.")
        .to_owned()
}

/// For the plain requests. A server that does not answer must not hold on to a thread for ever.
pub static PLAIN: LazyLock<ureq::Agent> = LazyLock::new(|| {
    let config = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(10)));
    // Open connections that nobody uses would keep the server inside from ending.
    config.timeout_recv_response(Some(Duration::from_secs(60))).max_idle_connections(0).build().into()
});

/// Trades the code of a pairing link for a session, and gives the cookie that proves it.
pub fn sign_in(address: &str, code: &str) -> Result<String, String> {
    let answer = PLAIN
        .post(format!("{address}/api/auth/browser-session"))
        .header("content-type", "application/json")
        .header("origin", address)
        .send(json!({ "credential": code }).to_string());
    match answer {
        Ok(response) => response
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|cookie| cookie.to_str().ok()?.split(';').next())
            .find(|cookie| cookie.starts_with("t3_session"))
            .map(str::to_owned)
            .ok_or_else(|| "The server did not start a session.".into()),
        Err(ureq::Error::StatusCode(401 | 403)) => {
            Err("This pairing link was used already or is too old. Make a new one.".into())
        }
        Err(ureq::Error::StatusCode(code)) => Err(format!("The server answered with error {code}.")),
        Err(_) => Err(format!("No server answers at {address}.")),
    }
}

/// A plain request, for the few things that do not go through the socket.
pub fn post(address: &str, cookie: &str, path: &str, body: &Value) -> Result<Value, String> {
    let sent = PLAIN
        .post(format!("{address}{path}"))
        .header("content-type", "application/json")
        .header("origin", address)
        .header("cookie", cookie)
        .send(body.to_string());
    let text = sent.and_then(|mut answer| answer.body_mut().read_to_string());
    let text = text.map_err(|error| format!("The server did not answer: {error}"))?;
    serde_json::from_str(&text).map_err(|_| "The answer of the server could not be read.".into())
}

/// Reads something from the server that is too large for the connection of the window.
pub fn get(address: &str, cookie: &str, path: &str) -> Result<Value, String> {
    let request = PLAIN.get(format!("{address}{path}")).header("x-t3-orchestration-protocol", "2");
    let sent = request.header("cookie", cookie).call();
    let text = sent.and_then(|mut answer| answer.body_mut().with_config().limit(256 << 20).read_to_string());
    let text = text.map_err(|error| format!("The server did not answer: {error}"))?;
    serde_json::from_str(&text).map_err(|_| "The answer of the server could not be read.".into())
}

/// The address and the code in a pairing link.
pub fn read_link(link: &str) -> Option<(String, String)> {
    let (address, rest) = link.trim().split_once("/pair")?;
    let code = rest.split_once("token=")?.1.split('&').next()?;
    let known = address.starts_with("http://") && !code.is_empty();
    known.then(|| (address.to_owned(), code.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pairing_link_has_an_address_and_a_code() {
        let link = " http://127.0.0.1:13773/pair#token=ABC123\n";
        let expected = Some(("http://127.0.0.1:13773".to_owned(), "ABC123".to_owned()));
        assert_eq!(read_link(link), expected);
        assert_eq!(read_link("http://127.0.0.1:13773/"), None);
        assert_eq!(read_link("file:///pair#token=ABC"), None);
    }

    #[test]
    fn a_failure_says_why() {
        let cause = json!([{ "_tag": "Fail", "error": { "_tag": "X", "message": "No such thread" } }]);
        assert_eq!(reason(&cause), "No such thread");
        assert_eq!(reason(&json!([])), "The server could not answer.");
    }

    #[test]
    fn a_chunk_is_confirmed_once_the_window_took_it() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = format!("http://{}", door.local_addr().unwrap());
            let client = Client::start(&address, "t3_session=x".into(), || {});
            let id = client.request("terminal.attach", json!({}));
            let mut server = tokio_tungstenite::accept_async(door.accept().await.unwrap().0).await.unwrap();
            // A server answers nothing that it was not asked.
            while !server.next().await.unwrap().unwrap().to_text().unwrap().contains("terminal.attach") {}
            let chunk = json!({ "_tag": "Chunk", "requestId": id, "values": [1] }).to_string();
            server.send(Message::text(chunk)).await.unwrap();
            while !matches!(client.events.recv().unwrap(), Event::Values(..)) {}
            let mut acks = async || loop {
                let Some(Ok(frame)) = server.next().await else { panic!("the client is gone") };
                if frame.to_text().unwrap().contains("Ack") {
                    return;
                }
            };
            let soon = Duration::from_millis(100);
            assert!(tokio::time::timeout(soon, acks()).await.is_err());
            client.heard(id);
            acks().await;
        });
    }
}
