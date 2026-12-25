//! What a measuring program may ask this window, with `--status-port`. Off unless that is given, and
//! only for programs on this computer. The session is given only to a program that knows the key from the
//! command line, because with it one can do everything the window can.

use eframe::egui;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The thread that every measured version opens.
const LONG_THREAD: &str = "bench-long";
/// More than this is no question for this port.
const MOST_BYTES: u64 = 16 * 1024;

#[derive(Default)]
struct Seen {
    list: bool,
    long: bool,
    cookie: Option<String>,
    /// Where the keys went in the last picture.
    keyboard: Option<&'static str>,
    /// The long thread was asked for and is not open yet.
    wanted: bool,
}

/// What the picture being drawn shows. It counts once the picture is on the screen.
#[derive(Default, Clone, Copy, PartialEq)]
pub struct Drawn {
    pub thread_rows: bool,
    pub messages: bool,
}

#[derive(Default)]
pub struct Status {
    seen: Option<Arc<Mutex<Seen>>>,
    pub drawn: Drawn,
    last: Drawn,
}

impl Status {
    pub fn listen(port: Option<u16>, key: Option<String>, ctx: &egui::Context) -> Result<Self, String> {
        let Some(port) = port else { return Ok(Status::default()) };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .map_err(|error| format!("The status port {port} cannot be used: {error}"))?;
        let port = listener.local_addr().map_err(|error| error.to_string())?.port();
        PORT.store(port, Ordering::Relaxed);
        let seen = Arc::new(Mutex::new(Seen::default()));
        let (shared, ctx) = (seen.clone(), ctx.clone());
        let answer_all = move || {
            for stream in listener.incoming().flatten() {
                // One program asks at a time, and one that hangs is left after two seconds.
                let _ = answer(stream, port, key.as_deref(), &shared, &ctx);
            }
        };
        std::thread::Builder::new().name("status".into()).spawn(answer_all).map_err(|error| error.to_string())?;
        Ok(Status { seen: Some(seen), ..Status::default() })
    }

    /// Called when a new picture begins, so the last one is on the screen. Gives the thread to open.
    pub fn begin(&mut self, ctx: &egui::Context, open: Option<&str>, cookie: Option<&String>) -> Option<&'static str> {
        let seen = self.seen.as_ref()?;
        let shown = std::mem::take(&mut self.drawn);
        let mut seen = seen.lock().ok()?;
        seen.list = shown.thread_rows;
        seen.long = shown.messages && open == Some(LONG_THREAD);
        if seen.cookie.as_ref() != cookie {
            seen.cookie = cookie.cloned();
        }
        if open == Some(LONG_THREAD) {
            seen.wanted = false;
        }
        if std::mem::replace(&mut self.last, shown) != shown {
            ctx.request_repaint();
        }
        seen.wanted.then_some(LONG_THREAD)
    }

    /// Where the keys go, while there are web pages.
    pub fn keyboard(&self, holder: &'static str) {
        if let Some(mut seen) = self.seen.as_ref().and_then(|seen| seen.lock().ok()) {
            seen.keyboard = Some(holder);
        }
    }

    /// Something new was drawn, so the next picture must come soon to say so.
    pub fn end(&self, ctx: &egui::Context) {
        if self.seen.is_some() && self.drawn != self.last {
            ctx.request_repaint();
        }
    }
}

/// The port of the status, which web pages must not reach.
pub fn port() -> Option<u16> {
    Some(PORT.load(Ordering::Relaxed)).filter(|port| *port != 0)
}

static PORT: AtomicU16 = AtomicU16::new(0);

fn answer(
    stream: TcpStream,
    port: u16,
    key: Option<&str>,
    seen: &Mutex<Seen>,
    ctx: &egui::Context,
) -> std::io::Result<()> {
    let limit = Some(Duration::from_secs(2));
    stream.set_read_timeout(limit)?;
    stream.set_write_timeout(limit)?;
    let mut lines = BufReader::new((&stream).take(MOST_BYTES)).lines();
    let first = lines.next().transpose()?.unwrap_or_default();
    let mut host = String::new();
    for line in lines {
        let line = line?;
        if line.is_empty() {
            break;
        }
        if let Some((_, value)) = line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("host")) {
            host = value.trim().to_owned();
        }
    }
    let (status, body) = match seen.lock() {
        // A page in a browser could reach this port under a name of its own.
        Ok(_) if host != format!("127.0.0.1:{port}") => ("403 Forbidden", json!({ "error": "wrong host" })),
        Ok(mut seen) => reply(&first, key, &mut seen),
        Err(_) => ("500 Internal Server Error", json!({ "error": "the window failed" })),
    };
    if first.starts_with("POST ") || first.starts_with("GET /keyboard ") {
        ctx.request_repaint();
    }
    let body = body.to_string();
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    (&stream).write_all((head + &body).as_bytes())
}

fn reply(first: &str, key: Option<&str>, seen: &mut Seen) -> (&'static str, Value) {
    let mut words = first.split(' ');
    let (method, address) = (words.next(), words.next().unwrap_or_default());
    let (path, question) = address.split_once('?').unwrap_or((address, ""));
    let given = question.split('&').find_map(|part| part.strip_prefix("key=")).and_then(crate::shortcuts::decoded);
    match (method, Some(path)) {
        (Some("GET"), Some("/list-visible")) => ("200 OK", json!({ "visible": seen.list })),
        (Some("GET"), Some("/keyboard")) => ("200 OK", json!({ "keyboard": seen.keyboard })),
        (Some("GET"), Some("/long-visible")) => ("200 OK", json!({ "visible": seen.long })),
        // Measuring goes on without a session when no key was agreed on.
        (Some("GET"), Some("/session")) if key.is_none_or(str::is_empty) => ("200 OK", json!({ "cookie": null })),
        (Some("GET"), Some("/session")) if given.as_deref() == key => ("200 OK", json!({ "cookie": seen.cookie })),
        (Some("GET"), Some("/session")) => ("403 Forbidden", json!({ "error": "wrong key" })),
        (Some("POST"), Some("/open-long")) => {
            seen.wanted = true;
            ("200 OK", json!({ "opening": LONG_THREAD }))
        }
        _ => ("404 Not Found", json!({ "error": "not known" })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_port_answers_only_this_computer() {
        let probe = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);
        let ctx = egui::Context::default();
        let mut status = Status::listen(Some(port), Some("k y".into()), &ctx).unwrap();
        let ask = |what: &str, host: &str| {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            write!(stream, "{what} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
            let mut all = String::new();
            stream.read_to_string(&mut all).unwrap();
            all
        };
        let own = format!("127.0.0.1:{port}");
        assert!(ask("GET /list-visible", &own).ends_with(r#"{"visible":false}"#));
        assert!(ask("GET /session", "evil.example").starts_with("HTTP/1.1 403"));
        assert!(ask("POST /open-long", &own).starts_with("HTTP/1.1 200"));

        let cookie = "t3_session=x".to_owned();
        assert_eq!(status.begin(&ctx, None, Some(&cookie)), Some("bench-long"));
        status.drawn = Drawn { thread_rows: true, messages: true };
        assert_eq!(status.begin(&ctx, Some("bench-long"), Some(&cookie)), None);
        assert!(ask("GET /list-visible", &own).ends_with(r#"{"visible":true}"#));
        assert!(ask("GET /long-visible", &own).ends_with(r#"{"visible":true}"#));
        assert!(ask("GET /session?key=k%20y", &own).ends_with(r#"{"cookie":"t3_session=x"}"#));
        for wrong in ["/session", "/session?key=", "/session?key=k"] {
            assert!(ask(&format!("GET {wrong}"), &own).starts_with("HTTP/1.1 403"), "{wrong}");
        }
        let mut seen = Seen { cookie: Some(cookie.clone()), ..Seen::default() };
        assert_eq!(reply("GET /session?key= HTTP/1.1", None, &mut seen).1, json!({ "cookie": null }));
        // The next picture shows another thread, without messages.
        status.begin(&ctx, Some("other"), Some(&cookie));
        assert!(ask("GET /long-visible", &own).ends_with(r#"{"visible":false}"#));
    }
}
