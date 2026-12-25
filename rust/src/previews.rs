//! The tabs of the in-app browser, as `apps/server/src/preview/Manager.ts` keeps them. The page of a
//! tab lives in the window that shows it; this only remembers the tabs and tells every window about
//! them. They are gone after a restart, as in the original.

use crate::App;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::{defect, failed};
use crate::time;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

// The limits of `packages/contracts/src/preview.ts`.
const MAX_URL: usize = 2048;
const MAX_TITLE: usize = 512;
const ZOOMS: [f64; 17] = [
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0,
];

struct Tabs {
    epoch: String,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    revision: u64,
    sessions: Vec<Value>,
    /// One for each window that listens. Nothing is left out for a slow one, as in the original.
    followers: Vec<mpsc::UnboundedSender<Arc<str>>>,
}

impl State {
    fn find(&mut self, thread: &str, tab: &str) -> Option<&mut Value> {
        self.sessions
            .iter_mut()
            .find(|session| session["threadId"] == thread && session["tabId"] == tab)
    }
}

impl Tabs {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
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
        let event: Arc<str> = event.to_string().into();
        state
            .followers
            .retain(|follower| follower.send(event.clone()).is_ok());
    }

    fn follow(&self) -> mpsc::UnboundedReceiver<Arc<str>> {
        let (follower, events) = mpsc::unbounded_channel();
        self.state().followers.push(follower);
        events
    }

    fn open(&self, payload: &Value) -> Result<Value, Value> {
        let optional = [
            "viewport",
            "profileId",
            "colorScheme",
            "zoomFactor",
            "reveal",
        ];
        check(payload, &["threadId"], &optional)?;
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
        for name in optional {
            if !payload[name].is_null() {
                session[name] = payload[name].clone();
            }
        }
        let mut state = self.state();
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
        check(payload, &["navStatus", "canGoBack", "canGoForward"], &[])?;
        self.change(payload, |session| {
            for name in ["navStatus", "canGoBack", "canGoForward"] {
                session[name] = payload[name].clone();
            }
            let status = &payload["navStatus"];
            if status["_tag"] != "LoadFailed" {
                return ("navigated", json!({}));
            }
            let mut more = json!({
                "url": status["url"],
                "title": status["title"],
                "code": status["code"],
                "description": status["description"],
                "canGoBack": payload["canGoBack"],
                "canGoForward": payload["canGoForward"],
            });
            if !status["download"].is_null() {
                more["download"] = status["download"].clone();
            }
            ("failed", more)
        })
    }

    fn resize(&self, payload: &Value) -> Result<Value, Value> {
        check(payload, &["viewport"], &[])?;
        self.change(payload, |session| {
            session["viewport"] = payload["viewport"].clone();
            ("resized", json!({}))
        })
    }

    fn adjust(&self, payload: &Value) -> Result<Value, Value> {
        let optional = ["colorScheme", "zoomFactor", "hardReload", "clear"];
        check(payload, &[], &optional)?;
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
            self.tell(&mut state, "closed", session, json!({}));
        }
    }

    fn list(&self, thread: &str) -> Value {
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

/// Every window reads what one of them sent, so nothing gets in that they cannot read.
fn check(payload: &Value, needed: &[&str], optional: &[&str]) -> Result<(), Value> {
    let wrong = |name: &&&str| !fits(name, &payload[**name]);
    let there = |name: &&&str| !payload[**name].is_null();
    let missing = needed.iter().find(wrong);
    match missing.or_else(|| optional.iter().filter(there).find(wrong)) {
        Some(name) => Err(defect(&format!("{name} is not valid"))),
        None => Ok(()),
    }
}

fn fits(name: &str, value: &Value) -> bool {
    let one_of = |words: &[&str]| value.as_str().is_some_and(|word| words.contains(&word));
    match name {
        "threadId" => is_text(value, 1, usize::MAX),
        "navStatus" => is_status(value),
        "viewport" => is_viewport(value),
        "profileId" => {
            let plain = |id: &str| !id.contains(char::is_control);
            is_text(value, 1, 64) && value.as_str().is_some_and(plain)
        }
        "colorScheme" => one_of(&["system", "light", "dark"]),
        "clear" => one_of(&["cookies", "cache"]),
        "zoomFactor" => value.as_f64().is_some_and(|zoom| ZOOMS.contains(&zoom)),
        _ => value.is_boolean(),
    }
}

/// As JavaScript counts signs. A text that has to be there is not only spaces.
fn is_text(value: &Value, least: usize, most: usize) -> bool {
    value.as_str().is_some_and(|text| {
        (least == 0 || !text.trim().is_empty()) && text.encode_utf16().count() <= most
    })
}

fn is_status(status: &Value) -> bool {
    let page = is_text(&status["url"], 1, MAX_URL) && is_text(&status["title"], 0, MAX_TITLE);
    let download = &status["download"];
    match status["_tag"].as_str() {
        Some("Idle") => true,
        Some("Loading" | "Success") => page,
        Some("LoadFailed") => {
            page && status["code"].is_i64()
                && status["description"].is_string()
                && (download.is_null()
                    || download["id"].is_string() && download["fileName"].is_string())
        }
        _ => false,
    }
}

fn is_viewport(viewport: &Value) -> bool {
    let side = |name: &str| {
        let side = viewport[name].as_i64();
        side.filter(|side| (240..=3840).contains(side))
    };
    let sized = side("width")
        .zip(side("height"))
        .is_some_and(|(width, height)| width * height <= 3840 * 2160);
    match viewport["_tag"].as_str() {
        Some("fill") => true,
        Some("freeform") => sized,
        Some("preset") => sized && is_text(&viewport["presetId"], 1, 64),
        _ => false,
    }
}

/// The thread is deleted, and its pages go in every window.
pub fn close_thread(app: &App, thread: &str) {
    app.shared::<Tabs>().close(&json!({ "threadId": thread }));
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
    let mut events = call.app.shared::<Tabs>().follow();
    while let Some(event) = events.recv().await {
        if !call.reply.chunk(&event).await {
            break;
        }
    }
    Ok(Ok("null".to_owned()))
}

pub fn register(registry: &mut Registry) {
    let (read, operate) = ("orchestration:read", "preview:operate");
    registry.share(Arc::new(Tabs {
        epoch: time::uuid(),
        state: Mutex::default(),
    }));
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
        answer(call.app.shared::<Tabs>().resize(&call.payload))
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
        let tabs = Tabs {
            epoch: "e".into(),
            state: Mutex::default(),
        };
        let mut heard = tabs.follow();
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

    #[test]
    fn nothing_gets_in_that_a_window_cannot_read() {
        let tabs = Tabs {
            epoch: "e".into(),
            state: Mutex::default(),
        };
        let opened = tabs.open(&json!({ "threadId": "t" })).unwrap();
        let send = |more: Value| {
            let mut payload = json!({
                "threadId": "t", "tabId": opened["tabId"], "canGoBack": true, "canGoForward": false,
            });
            payload
                .as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            payload
        };
        let mut heard = tabs.follow();
        let page = |url: &str| json!({ "_tag": "Success", "url": url, "title": "" });
        for wrong in [
            json!({ "navStatus": null }),
            json!({}),
            json!({ "navStatus": page(" ") }),
            json!({ "navStatus": page(&"x".repeat(MAX_URL + 1)) }),
            json!({ "navStatus": page("u"), "canGoBack": null }),
            json!({ "navStatus": { "_tag": "LoadFailed", "url": "u", "title": "" } }),
        ] {
            assert!(tabs.report(&send(wrong.clone())).is_err(), "{wrong}");
        }
        for wrong in [
            json!(null),
            json!({ "_tag": "freeform", "width": 100, "height": 800 }),
            json!({ "_tag": "freeform", "width": 3840, "height": 3840 }),
        ] {
            assert!(tabs.resize(&send(json!({ "viewport": wrong }))).is_err());
        }
        assert!(tabs.adjust(&send(json!({ "zoomFactor": 1.05 }))).is_err());
        assert!(
            tabs.open(&json!({ "threadId": "t", "profileId": "" }))
                .is_err()
        );
        assert_eq!(tabs.list("t")["sessions"], json!([opened]));
        assert!(heard.try_recv().is_err());

        let download = json!({ "id": "1", "fileName": "a.zip" });
        let failed = json!({
            "_tag": "LoadFailed", "url": "u", "title": "", "code": -3, "description": "", "download": download,
        });
        tabs.report(&send(json!({ "navStatus": failed }))).unwrap();
        let event: Value = serde_json::from_str(&heard.try_recv().unwrap()).unwrap();
        assert_eq!(event["download"], download);
    }
}
