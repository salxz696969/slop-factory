//! The tabs of the in-app browser, as `apps/server/src/preview/Manager.ts` keeps them. The page of a
//! tab lives in the window that shows it; this only remembers the tabs and tells every window about
//! them. They are gone after a restart, as in the original.

use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use crate::time;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

const MAX_URL: usize = 2048;

struct Tabs {
    epoch: String,
    state: Mutex<State>,
    events: broadcast::Sender<String>,
}

#[derive(Default)]
struct State {
    revision: u64,
    sessions: Vec<Value>,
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
    // A window that is too far behind asks for the list again when it sees the later revision.
    while let Ok(event) = events.recv().await {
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
        events: broadcast::channel(256).0,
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
}
