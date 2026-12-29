//! The owner's own log of what they use, on their own computer. It holds names and numbers only:
//! never what was typed, a whole address or what a page shows.
//!
//! It stays on this computer, with one exception: at most once a day, counts of the commands of the app go to
//! the owner's own Claude or Codex account, which suggests tips from them (`rust/src/tips.rs`). Nothing else does, and
//! not that either while tips are off.

use crate::app::{App, Page};
use crate::client;
use crate::clock;
use crate::viewers::View;
use serde_json::{Map, Value, json};
use std::sync::mpsc;
use std::time::Instant;

/// Without a key or a move of the mouse for this long, the person is away.
const AWAY: i64 = 5 * 60_000;
const SEND: i64 = 20_000;
const STRETCH: i64 = 300_000;

pub enum Answer {
    IdeaEdited(Result<Value, String>),
    Ideas(Result<Value, String>),
    Saved(Result<Value, String>),
    Events(Result<Value, String>),
    Cleared(Result<Value, String>),
    /// How often commands were used, for the tips.
    Tips(Result<Value, String>),
    /// What is known of the updates of T3 Code, and the same after a choice.
    Upstream(Result<Value, String>),
    UpstreamChosen(Result<Value, String>),
    /// A new pairing link.
    Link(Result<Value, String>),
    /// Rights that were taken back.
    Revoked(Result<Value, String>),
}

pub struct Log {
    queue: Vec<Value>,
    sent: i64,
    /// Where the person is, since when, and when they last did something.
    place: Map<String, Value>,
    since: i64,
    last: i64,
    away: bool,
    /// Requests go one after another, so that a page reads what was written just before.
    work: mpsc::Sender<Box<dyn FnOnce() + Send>>,
    send: mpsc::Sender<Answer>,
    pub receive: mpsc::Receiver<Answer>,
}

impl Default for Log {
    fn default() -> Self {
        let (send, receive) = mpsc::channel();
        let (work, todo) = mpsc::channel::<Box<dyn FnOnce() + Send>>();
        std::thread::spawn(move || todo.iter().for_each(|work| work()));
        let now = clock::now();
        Log { queue: Vec::new(), sent: now, place: Map::new(), since: now, last: now, away: false, work, send, receive }
    }
}

fn iso(at: i64) -> String {
    let time = chrono::DateTime::from_timestamp_millis(at).unwrap_or_default();
    time.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

impl Log {
    fn add(&mut self, at: i64, mut event: Value) {
        event["at"] = iso(at).into();
        self.queue.push(event);
        // A server that is away must not fill the memory.
        let extra = self.queue.len().saturating_sub(1_000);
        self.queue.drain(..extra);
    }

    fn close_stretch(&mut self, end: i64) {
        let seconds = (end - self.since + 500) / 1000;
        if seconds > 0 && !self.place.is_empty() {
            let mut event = Value::Object(self.place.clone());
            event["type"] = "time".into();
            event["seconds"] = seconds.into();
            self.add(end, event);
        }
        self.since = end;
    }

    /// Follows where the person is. `active` says that they did something just now.
    fn follow(&mut self, now: i64, place: Map<String, Value>, active: bool) {
        // A minimized window was not asked meanwhile, so this can be the first look after hours.
        if !self.away && now - self.last > AWAY {
            self.close_stretch(self.last);
            self.away = true;
        }
        if active {
            if self.away {
                self.add(now, json!({ "type": "idle", "seconds": (now - self.last) / 1000 }));
                self.away = false;
                self.since = now;
            }
            self.last = now;
        }
        if self.away {
            return;
        }
        if self.place != place {
            self.close_stretch(now);
            self.place = place;
        } else if now - self.since > STRETCH {
            self.close_stretch(now);
        }
    }
}

impl App {
    pub fn log_place(&self) -> Map<String, Value> {
        let mut place = Map::new();
        if let Some(page) = &self.sheet {
            place.insert("page".into(), page.name().to_lowercase().replace(' ', "-").into());
            return place;
        }
        if let Some(project) = self.project_id() {
            let name: String = self.project_name(&project).chars().take(200).collect();
            place.insert("project".into(), name.into());
        }
        if let Some(thread) = &self.open {
            place.insert("threadId".into(), thread.clone().into());
        }
        let panel = match (self.area, self.viewers.tabs.get(self.viewers.active)) {
            (Area::Browser, _) => "browser",
            (Area::Terminal, _) => "terminal",
            (Area::View, Some(View::Changes)) => "diff",
            (Area::View, Some(View::Repo)) => "repo",
            (Area::View, Some(_)) => "files",
            _ => "chat",
        };
        place.insert("panel".into(), panel.into());
        place
    }

    /// The project and thread, for something that happens in them.
    pub fn log(&mut self, mut event: Value) {
        let place = self.log_place();
        for name in ["project", "threadId"] {
            if let Some(value) = place.get(name)
                && event["type"] != "command"
                && event["type"] != "app"
            {
                event[name] = value.clone();
            }
        }
        self.log.add(self.now, event);
    }

    /// `keys` only when a shortcut started it. Every other way, such as a click or the palette, is logged without
    /// them, because the tips count what is done without its keys.
    pub fn log_command(&mut self, name: &str, keys: Option<&str>) {
        if keys.is_some() {
            self.count_for_tip(name);
        }
        let mut event = json!({ "type": "command", "name": name });
        if let Some(keys) = keys {
            event["keys"] = keys.into();
        }
        self.log(event);
    }

    pub fn keep_log(&mut self, active: bool) {
        if !matches!(self.page, Page::Main) {
            return;
        }
        let place = self.log_place();
        self.log.follow(self.now, place, active);
        if self.now - self.log.sent > SEND && self.connected {
            self.send_log();
        }
    }

    pub fn send_log(&mut self) {
        self.log.sent = self.now;
        let events: Vec<Value> = std::mem::take(&mut self.log.queue);
        for some in events.chunks(200) {
            let _ = self.post_activity(json!({ "op": "log", "events": some }), |_| None);
        }
    }

    /// The last events, sent while the window closes. Nobody waits for the answer here.
    pub fn close_log(&mut self) {
        self.log.close_stretch(clock::now());
        if !self.is_guest {
            self.log(json!({ "type": "app", "state": "closed" }));
        }
        let events: Vec<Value> = std::mem::take(&mut self.log.queue);
        for some in events.chunks(200) {
            let _ = self.post_activity(json!({ "op": "log", "events": some }), |_| None);
        }
    }

    /// Before the program ends the last events get a moment to arrive, but a server that does not answer
    /// holds nobody up.
    pub fn end_log(&self, end: Instant) {
        let (tell, done) = mpsc::channel();
        let told = self.log.work.send(Box::new(move || {
            let _ = tell.send(());
        }));
        if told.is_ok() {
            let _ = done.recv_timeout(end.saturating_duration_since(Instant::now()));
        }
    }

    pub fn post_activity(&self, body: Value, answer: fn(Result<Value, String>) -> Option<Answer>) -> Option<()> {
        self.post_to("/api/activity", body, answer)
    }

    /// Asks the server for something beside the connection of the window.
    pub fn post_to(
        &self,
        path: &'static str,
        body: Value,
        answer: fn(Result<Value, String>) -> Option<Answer>,
    ) -> Option<()> {
        let cookie = self.stored.sessions.get(&self.address)?.clone();
        let (address, send, wake) = (self.address.clone(), self.log.send.clone(), crate::windows::waker(&self.ctx));
        let work = move || {
            if let Some(answer) = answer(client::post(&address, &cookie, path, &body)) {
                let _ = send.send(answer);
                wake();
            }
        };
        self.log.work.send(Box::new(work)).ok()
    }
}

/// The part of the window the person works in.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Area {
    #[default]
    Chat,
    View,
    Browser,
    Terminal,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(panel: &str) -> Map<String, Value> {
        json!({ "panel": panel }).as_object().unwrap().clone()
    }

    #[test]
    fn time_is_counted_only_while_somebody_is_there() {
        let mut log = Log { since: 0, last: 0, ..Log::default() };
        log.follow(0, place("chat"), true);
        log.follow(30_000, place("files"), true);
        log.follow(400_000, place("files"), false);
        log.follow(500_000, place("files"), true);
        let kinds: Vec<_> =
            log.queue.iter().map(|event| (event["type"].as_str().unwrap(), event["seconds"].as_i64())).collect();
        assert_eq!(kinds, [("time", Some(30)), ("idle", Some(470))]);
        log.follow(9_500_000, place("files"), true);
        assert_eq!(log.queue.last().unwrap()["seconds"], 9_000);
    }
}
