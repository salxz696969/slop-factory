//! The tabs of the in-app browser, as `apps/server/src/preview/Manager.ts` keeps them. The page of a
//! tab lives in the window that shows it; this only remembers the tabs and tells every window about
//! them. They are gone after a restart, as in the original.

use crate::App;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use crate::time;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, oneshot};

const MAX_URL: usize = 2048;

fn next_id() -> u64 {
    static COUNT: AtomicU64 = AtomicU64::new(1);
    COUNT.fetch_add(1, Ordering::Relaxed)
}

pub struct Tabs {
    epoch: String,
    state: Mutex<State>,
    events: broadcast::Sender<String>,
    /// The windows that show pages, the last one at the end.
    hosts: Mutex<Vec<Host>>,
    /// Questions to a window that have no answer yet.
    waiting: Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>,
    /// Those of them that every window shows, also one that opens later.
    standing: Mutex<HashMap<u64, String>>,
}

/// A window that can show pages, by the name it gave itself.
struct Host {
    id: String,
    questions: mpsc::UnboundedSender<String>,
}

/// Takes the window off the list when its connection ends.
struct Leaving(Arc<Tabs>, mpsc::UnboundedSender<String>);

impl Drop for Leaving {
    fn drop(&mut self) {
        self.0
            .hosts()
            .retain(|host| !host.questions.same_channel(&self.1));
    }
}

#[derive(Default)]
struct State {
    revision: u64,
    sessions: Vec<Value>,
    /// The window that has the page of a tab.
    hosts: HashMap<String, String>,
    /// The tab that the agents of a thread used last.
    used: HashMap<String, String>,
}

impl State {
    fn find(&mut self, thread: &str, tab: &str) -> Option<&mut Value> {
        self.sessions
            .iter_mut()
            .find(|session| session["threadId"] == thread && session["tabId"] == tab)
    }
}

impl Tabs {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn hosts(&self) -> MutexGuard<'_, Vec<Host>> {
        self.hosts.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn waiting(&self) -> MutexGuard<'_, HashMap<u64, oneshot::Sender<Result<Value, String>>>> {
        self.waiting
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// Asks one window to do something with a page.
    async fn ask_host(
        &self,
        host: &mpsc::UnboundedSender<String>,
        mut question: Value,
        limit: Duration,
    ) -> Result<Value, String> {
        let id = next_id();
        question["id"] = id.into();
        let (send, answer) = oneshot::channel();
        self.waiting().insert(id, send);
        let gone = || Err("The window with this page was closed.".to_owned());
        let outcome = match host.send(question.to_string()) {
            Ok(()) => match tokio::time::timeout(limit, answer).await {
                Ok(answer) => answer.unwrap_or_else(|_| gone()),
                Err(_) => Err("The page did not answer in time.".to_owned()),
            },
            Err(_) => gone(),
        };
        self.waiting().remove(&id);
        outcome
    }

    fn standing(&self) -> MutexGuard<'_, HashMap<u64, String>> {
        self.standing
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// Tells every window something that needs no answer.
    pub fn tell_windows(&self, news: &Value) {
        let news = news.to_string();
        self.hosts().iter().for_each(|host| {
            let _ = host.questions.send(news.clone());
        });
    }

    /// Asks in every window at once. The first answer counts, and then the question goes away in all of them.
    pub async fn ask_windows(&self, mut question: Value, limit: Duration) -> Result<Value, String> {
        if !self.has_host() {
            return Err("No window of Slop Factory is open.".to_owned());
        }
        let id = next_id();
        question["id"] = id.into();
        let (send, answer) = oneshot::channel();
        self.waiting().insert(id, send);
        self.standing().insert(id, question.to_string());
        self.tell_windows(&question);
        let outcome = match tokio::time::timeout(limit, answer).await {
            Ok(Ok(answer)) => answer,
            _ => Err("Nobody answered in time.".to_owned()),
        };
        self.waiting().remove(&id);
        self.standing().remove(&id);
        self.tell_windows(&json!({ "do": "asked", "over": id }));
        outcome
    }

    /// Asks the window that has this tab.
    pub async fn ask_page(
        &self,
        tab: &str,
        mut question: Value,
        limit: Duration,
    ) -> Result<Value, String> {
        let host = self.state().hosts.get(tab).cloned();
        let questions = host.and_then(|id| {
            let hosts = self.hosts();
            let host = hosts.iter().rev().find(|host| host.id == id);
            host.map(|host| host.questions.clone())
        });
        let Some(questions) = questions else {
            return Err("No window shows this tab any more.".to_owned());
        };
        question["tabId"] = tab.into();
        self.ask_host(&questions, question, limit).await
    }

    /// Opens a tab in the window that has the thread on the screen, or else in the one that came last.
    pub async fn open_page(&self, thread: &str, mut question: Value) -> Result<Value, String> {
        let hosts: Vec<_> = self
            .hosts()
            .iter()
            .rev()
            .map(|host| host.questions.clone())
            .collect();
        question["do"] = "open".into();
        question["threadId"] = thread.into();
        let limit = Duration::from_secs(10);
        for (anywhere, hosts) in [(false, &hosts[..]), (true, &hosts[..hosts.len().min(1)])] {
            question["anywhere"] = anywhere.into();
            for host in hosts {
                let answer = self.ask_host(host, question.clone(), limit).await?;
                if answer["tabId"].is_string() {
                    return Ok(answer);
                }
            }
        }
        Err("No window of Slop Factory can show pages now.".to_owned())
    }

    pub fn used(&self, thread: &str) -> Option<String> {
        self.state().used.get(thread).cloned()
    }

    pub fn use_tab(&self, thread: &str, tab: &str) {
        self.state().used.insert(thread.to_owned(), tab.to_owned());
    }

    /// Whether a window is there that shows pages.
    pub fn has_host(&self) -> bool {
        !self.hosts().is_empty()
    }

    pub fn of_thread(&self, thread: &str) -> Vec<Value> {
        let sessions = self.state().sessions.clone();
        sessions
            .into_iter()
            .filter(|session| session["threadId"] == thread)
            .collect()
    }

    /// Nothing of a deleted thread stays, in no window.
    pub fn close_thread(&self, thread: &str) {
        self.close(&json!({ "threadId": thread }));
        self.state().used.remove(thread);
    }

    /// Sent while the state is locked, so that windows hear the changes in their order.
    fn tell(&self, state: &mut State, kind: &str, session: &Value, more: Value) {
        state.revision += 1;
        let mut event = json!({
            "type": kind,
            "threadId": session["threadId"],
            "tabId": session["tabId"],
            "createdAt": time::now(),
            "serverEpoch": self.epoch,
            "revision": state.revision,
        });
        if let (Some(event), Value::Object(more)) = (event.as_object_mut(), more) {
            event.extend(more);
        }
        let _ = self.events.send(event.to_string());
    }

    fn open(&self, payload: &Value) -> Result<Value, Value> {
        let mut session = json!({
            "threadId": payload["threadId"],
            "tabId": format!("tab_{}", time::uuid()),
            "navStatus": { "_tag": "Idle" },
            "canGoBack": false,
            "canGoForward": false,
            "viewport": { "_tag": "fill" },
            "updatedAt": time::now(),
        });
        if let Some(url) = payload["url"].as_str() {
            let url = web_address(url)?;
            session["navStatus"] = json!({ "_tag": "Loading", "url": url, "title": "" });
        }
        for name in [
            "viewport",
            "profileId",
            "colorScheme",
            "zoomFactor",
            "reveal",
        ] {
            if !payload[name].is_null() {
                session[name] = payload[name].clone();
            }
        }
        let mut state = self.state();
        if let Some(host) = payload["hostId"].as_str() {
            let tab = text(&session, "tabId").to_owned();
            state.hosts.insert(tab, host.to_owned());
        }
        state.sessions.push(session.clone());
        self.tell(
            &mut state,
            "opened",
            &session,
            json!({ "snapshot": session }),
        );
        Ok(session)
    }

    /// Changes a tab that exists and tells about it.
    fn change(
        &self,
        payload: &Value,
        change: impl FnOnce(&mut Value) -> (&'static str, Value),
    ) -> Result<Value, Value> {
        let thread = payload["threadId"].as_str().unwrap_or_default();
        let tab = payload["tabId"].as_str().unwrap_or_default();
        let mut state = self.state();
        let Some(session) = state.find(thread, tab) else {
            return Err(failed(json!({
                "_tag": "PreviewSessionLookupError", "threadId": thread, "tabId": tab,
            })));
        };
        let (kind, mut more) = change(session);
        session["updatedAt"] = time::now().into();
        let session = session.clone();
        if kind != "failed" {
            more["snapshot"] = session.clone();
        }
        self.tell(&mut state, kind, &session, more);
        Ok(session)
    }

    fn report(&self, payload: &Value) -> Result<Value, Value> {
        if !is_status(&payload["navStatus"]) || !payload["canGoBack"].is_boolean() {
            return Err(crate::rpc::defect("This is not the state of a page."));
        }
        self.change(payload, |session| {
            for name in ["navStatus", "canGoBack", "canGoForward"] {
                session[name] = payload[name].clone();
            }
            let status = &payload["navStatus"];
            if status["_tag"] != "LoadFailed" {
                return ("navigated", json!({}));
            }
            let more = json!({
                "url": status["url"],
                "title": status["title"],
                "code": status["code"],
                "description": status["description"],
                "canGoBack": payload["canGoBack"],
                "canGoForward": payload["canGoForward"],
            });
            ("failed", more)
        })
    }

    fn adjust(&self, payload: &Value) -> Result<Value, Value> {
        self.change(payload, |session| {
            for name in ["colorScheme", "zoomFactor"] {
                if !payload[name].is_null() {
                    session[name] = payload[name].clone();
                }
            }
            let mut request = json!({});
            for name in ["hardReload", "clear"] {
                if !payload[name].is_null() {
                    request[name] = payload[name].clone();
                }
            }
            let empty = request.as_object().is_none_or(serde_json::Map::is_empty);
            (
                "resized",
                if empty {
                    json!({})
                } else {
                    json!({ "request": request })
                },
            )
        })
    }

    /// One tab, or every tab of the thread when none is named.
    fn close(&self, payload: &Value) {
        let mut state = self.state();
        let gone: Vec<Value> = state
            .sessions
            .extract_if(.., |session| {
                session["threadId"] == payload["threadId"]
                    && (payload["tabId"].is_null() || session["tabId"] == payload["tabId"])
            })
            .collect();
        for session in &gone {
            state.hosts.remove(text(session, "tabId"));
            self.tell(&mut state, "closed", session, json!({}));
        }
    }

    pub fn list(&self, thread: &str) -> Value {
        let state = self.state();
        let mut sessions: Vec<&Value> = state
            .sessions
            .iter()
            .filter(|session| session["threadId"] == thread)
            .collect();
        sessions.sort_by_key(|session| session["updatedAt"].as_str());
        json!({ "sessions": sessions, "serverEpoch": self.epoch, "revision": state.revision })
    }
}

fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name].as_str().unwrap_or_default()
}

/// Every window has to be able to read what one of them reports.
fn is_status(status: &Value) -> bool {
    let address = || status["url"].is_string() && status["title"].is_string();
    match status["_tag"].as_str() {
        Some("Idle") => true,
        Some("Loading" | "Success") => address(),
        Some("LoadFailed") => {
            address() && status["code"].is_i64() && status["description"].is_string()
        }
        _ => false,
    }
}

/// The app sends whole addresses. This keeps every other kind, such as `file:`, out of the tabs.
fn web_address(url: &str) -> Result<String, Value> {
    let url = url.trim();
    let lower = url
        .get(..8.min(url.len()))
        .unwrap_or(url)
        .to_ascii_lowercase();
    if url.len() <= MAX_URL && (lower.starts_with("http://") || lower.starts_with("https://")) {
        return Ok(url.to_owned());
    }
    Err(failed(json!({
        "_tag": "PreviewInvalidUrlError",
        "inputLength": url.len(),
        "reason": if url.is_empty() { "empty" } else { "unsupported-protocol" },
        "cause": "not a web address",
    })))
}

fn answer(result: Result<Value, Value>) -> Outcome {
    Ok(result.map(|value| value.to_string()))
}

async fn follow(call: Call) -> Outcome {
    let tabs = call.app.shared::<Tabs>();
    let mut events = tabs.events.subscribe();
    loop {
        match events.recv().await {
            Ok(event) if call.reply.chunk(&event).await => {}
            // The stream goes on. The gap in the revisions tells the window to ask for the list again.
            Err(broadcast::error::RecvError::Lagged(_)) => {}
            _ => return Ok(Ok("null".to_owned())),
        }
    }
}

/// A window that shows pages hears here what agents want from them.
async fn host(call: Call) -> Outcome {
    let tabs = call.app.shared::<Tabs>();
    let (questions, mut asked) = mpsc::unbounded_channel();
    let id = call.text("hostId");
    let _leaving = Leaving(tabs.clone(), questions.clone());
    for question in tabs.standing().values() {
        let _ = questions.send(question.clone());
    }
    tabs.hosts().push(Host { id, questions });
    while let Some(question) = asked.recv().await {
        if !call.reply.chunk(&question).await {
            break;
        }
    }
    Ok(Ok("null".to_owned()))
}

/// Whether agents may use the browser: there is a window for it, and the settings say so, those of the
/// project before the others.
pub fn is_allowed(app: &App, project: &str) -> bool {
    if !app.shared::<Tabs>().has_host() {
        return false;
    }
    let settings = app.settings.get();
    let own = &settings["projectAgentBrowserAccessOverrides"][project];
    own.as_bool()
        .or(settings["enableAgentBrowserAccess"].as_bool())
        .unwrap_or(true)
}

/// Whether the agents of this thread use a browser outside the app: the person's own Chrome through Claude in
/// Chrome, and later their screen. The thread's own choice wins over the one in the settings.
pub fn outside(app: &App, thread: &str) -> bool {
    let settings = app.settings.get();
    let own = settings["threadAgentBrowserPlace"][thread].as_str();
    own.or(settings["agentBrowserPlace"].as_str()) == Some("outside")
}

pub fn register(registry: &mut Registry) {
    let (read, operate) = ("orchestration:read", "preview:operate");
    registry.share(Arc::new(Tabs {
        epoch: time::uuid(),
        state: Mutex::default(),
        events: broadcast::channel(256).0,
        hosts: Mutex::default(),
        waiting: Mutex::default(),
        standing: Mutex::default(),
    }));
    registry.method("previewHost.follow", operate, host);
    registry.method("previewHost.answer", operate, |call| async move {
        let tabs = call.app.shared::<Tabs>();
        let waiting = call.payload["id"].as_u64();
        let waiting = waiting.and_then(|id| tabs.waiting().remove(&id));
        if let Some(waiting) = waiting {
            let answer = match call.payload["error"].as_str() {
                Some(error) => Err(error.to_owned()),
                None => Ok(call.payload["value"].clone()),
            };
            let _ = waiting.send(answer);
        }
        Ok(Ok("null".to_owned()))
    });
    registry.method("preview.list", read, |call| async move {
        answer(Ok(call.app.shared::<Tabs>().list(&call.text("threadId"))))
    });
    registry.method("subscribePreviewEvents", read, follow);
    registry.method("preview.open", operate, |call| async move {
        answer(call.app.shared::<Tabs>().open(&call.payload))
    });
    registry.method("preview.reportStatus", operate, |call| async move {
        let reported = call.app.shared::<Tabs>().report(&call.payload);
        answer(reported.map(|_| Value::Null))
    });
    registry.method("preview.resize", operate, |call| async move {
        let tabs = call.app.shared::<Tabs>();
        answer(tabs.change(&call.payload, |session| {
            session["viewport"] = call.payload["viewport"].clone();
            ("resized", json!({}))
        }))
    });
    registry.method("preview.adjust", operate, |call| async move {
        answer(call.app.shared::<Tabs>().adjust(&call.payload))
    });
    registry.method("preview.close", operate, |call| async move {
        call.app.shared::<Tabs>().close(&call.payload);
        Ok(Ok("null".to_owned()))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_is_opened_followed_and_closed() {
        let (events, mut heard) = broadcast::channel(8);
        let tabs = Tabs {
            epoch: "e".into(),
            state: Mutex::default(),
            events,
            hosts: Mutex::default(),
            waiting: Mutex::default(),
            standing: Mutex::default(),
        };
        let opened = tabs
            .open(&json!({ "threadId": "t", "url": "http://localhost:5173/" }))
            .unwrap();
        assert!(
            tabs.open(&json!({ "threadId": "t", "url": "file:///c:/secret" }))
                .is_err()
        );
        let status = json!({ "_tag": "Success", "url": "http://localhost:5173/", "title": "A" });
        let mut report = json!({
            "threadId": "t", "tabId": opened["tabId"], "navStatus": status,
            "canGoBack": true, "canGoForward": false,
        });
        tabs.report(&report).unwrap();
        assert_eq!(tabs.list("t")["sessions"][0]["navStatus"], status);
        assert_eq!(tabs.list("other")["sessions"], json!([]));
        report["navStatus"] = Value::Null;
        assert!(tabs.report(&report).is_err());
        assert_eq!(tabs.list("t")["sessions"][0]["navStatus"], status);
        report["navStatus"] = status;
        report["tabId"] = "gone".into();
        assert!(tabs.report(&report).is_err());
        tabs.close(&json!({ "threadId": "t" }));
        assert_eq!(tabs.list("t")["sessions"], json!([]));
        let kinds: Vec<Value> = std::iter::from_fn(|| heard.try_recv().ok())
            .map(|event| serde_json::from_str(&event).unwrap())
            .collect();
        let told: Vec<_> = kinds
            .iter()
            .map(|event| {
                (
                    event["type"].as_str().unwrap(),
                    event["revision"].as_u64().unwrap(),
                )
            })
            .collect();
        assert_eq!(told, [("opened", 1), ("navigated", 2), ("closed", 3)]);
    }

    #[tokio::test]
    async fn every_window_shows_a_question_until_one_answers() {
        let tabs = Arc::new(Tabs {
            epoch: "e".into(),
            state: Mutex::default(),
            events: broadcast::channel(8).0,
            hosts: Mutex::default(),
            waiting: Mutex::default(),
            standing: Mutex::default(),
        });
        let limit = Duration::from_secs(5);
        assert!(tabs.ask_windows(json!({}), limit).await.is_err());
        let mut windows = Vec::new();
        for id in ["one", "two"] {
            let (questions, asked) = mpsc::unbounded_channel();
            tabs.hosts().push(Host {
                id: id.into(),
                questions,
            });
            windows.push(asked);
        }
        let all = tabs.clone();
        let asking =
            tokio::spawn(async move { all.ask_windows(json!({ "do": "x" }), limit).await });
        let mut ids = Vec::new();
        for window in &mut windows {
            let question: Value = serde_json::from_str(&window.recv().await.unwrap()).unwrap();
            ids.push(question["id"].as_u64().unwrap());
        }
        assert_eq!(ids[0], ids[1]);
        assert_eq!(tabs.standing().len(), 1);
        let waiting = tabs.waiting().remove(&ids[0]).unwrap();
        waiting.send(Ok(json!("yes"))).unwrap();
        assert_eq!(asking.await.unwrap(), Ok(json!("yes")));
        assert!(tabs.standing().is_empty());
        for window in &mut windows {
            let news: Value = serde_json::from_str(&window.recv().await.unwrap()).unwrap();
            assert_eq!(news, json!({ "do": "asked", "over": ids[0] }));
        }
    }

    #[tokio::test]
    async fn a_question_goes_to_the_window_of_the_tab_and_back() {
        let tabs = Arc::new(Tabs {
            epoch: "e".into(),
            state: Mutex::default(),
            events: broadcast::channel(8).0,
            hosts: Mutex::default(),
            waiting: Mutex::default(),
            standing: Mutex::default(),
        });
        let limit = Duration::from_secs(5);
        assert!(tabs.open_page("t", json!({})).await.is_err());
        let mut windows = Vec::new();
        for id in ["first", "second"] {
            let (questions, asked) = mpsc::unbounded_channel();
            tabs.hosts().push(Host {
                id: id.into(),
                questions,
            });
            windows.push((id, asked));
        }
        for (id, mut asked) in windows {
            let tabs = tabs.clone();
            tokio::spawn(async move {
                while let Some(question) = asked.recv().await {
                    let question: Value = serde_json::from_str(&question).unwrap();
                    // Only the first window has the thread on the screen.
                    let answer = match question["do"].as_str() {
                        Some("open") if id == "first" => json!({ "tabId": "x" }),
                        Some("open") => Value::Null,
                        _ => id.into(),
                    };
                    let waiting = tabs.waiting().remove(&question["id"].as_u64().unwrap());
                    waiting.unwrap().send(Ok(answer)).unwrap();
                }
            });
        }
        assert_eq!(tabs.open_page("t", json!({})).await.unwrap()["tabId"], "x");
        let opened = tabs.open(&json!({ "threadId": "t", "hostId": "first" }));
        let tab = opened.unwrap()["tabId"].as_str().unwrap().to_owned();
        let asked = tabs.ask_page(&tab, json!({ "do": "state" }), limit).await;
        assert_eq!(asked, Ok("first".into()));
        tabs.close_thread("t");
        let asked = tabs.ask_page(&tab, json!({ "do": "state" }), limit).await;
        assert!(asked.is_err());
        assert!(tabs.waiting().is_empty());
    }
}
