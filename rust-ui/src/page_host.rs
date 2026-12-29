//! What the server knows of the tabs of the browser, and what agents do with their pages. The server
//! decides the steps (`rust/src/extra/agent_tools/browser.rs`), and this window passes them on.

use crate::addresses;
use crate::app::{App, Topic};
use crate::browser::{AGENT_HOLDS, DEFAULT};
use crate::webview::{self, Action};
use eframe::egui;
use serde_json::{Value, json};
use std::sync::LazyLock;

/// The name of this program for the server, so that it knows whose tabs are whose. Each window adds its own.
static PROGRAM: LazyLock<String> = LazyLock::new(crate::app::new_id);
/// The server takes no longer addresses and titles.
const MOST_ADDRESS: usize = 2048;
const MOST_TITLE: usize = 512;

/// An answer of WebView2 is JSON already.
pub fn json_of(text: String) -> Value {
    serde_json::from_str(&text).unwrap_or(Value::Null)
}

impl App {
    fn host_id(&self) -> String {
        format!("{}-{}", *PROGRAM, self.browser.number)
    }

    pub fn follow_page_questions(&mut self) {
        if self.is_nested() {
            return;
        }
        self.ask("subscribePreviewEvents", json!({}), Topic::PageEvents);
        // The TypeScript server does not know this and refuses it, and its agents have a browser of their own.
        self.ask("previewHost.follow", json!({ "hostId": self.host_id() }), Topic::PageQuestions);
        // A server that started again knows none of the tabs.
        for id in self.browser.tabs.keys().cloned().collect::<Vec<_>>() {
            self.report_tab(&id);
        }
    }

    /// Tells the server about tabs that it does not know, as soon as they are in a thread.
    pub fn offer_tabs(&mut self) {
        if !self.connected || self.is_nested() {
            return;
        }
        let new = self.browser.tabs.iter().filter(|(_, tab)| tab.server.is_none() && !tab.offered);
        let new: Vec<String> = new.map(|(id, _)| id.clone()).collect();
        for id in new {
            let Some(thread) = self.thread_of_page(&id) else { continue };
            let host = self.host_id();
            let Some(tab) = self.browser.tabs.get_mut(&id) else { continue };
            tab.offered = true;
            let mut payload =
                json!({ "threadId": thread, "profileId": tab.profile, "viewport": { "_tag": "fill" }, "hostId": host });
            if tab.url.starts_with("http") && tab.url.len() <= MOST_ADDRESS {
                payload["url"] = tab.url.clone().into();
            }
            self.ask("preview.open", payload, Topic::PageOffered(id));
        }
    }

    pub fn tab_taken_on(&mut self, id: &str, outcome: Result<Value, String>) {
        let server = outcome.as_ref().ok().and_then(|answer| answer["tabId"].as_str()).map(str::to_owned);
        let Some(tab) = self.browser.tabs.get_mut(id) else {
            // Closed while the answer was on its way.
            if let Ok(answer) = outcome {
                let gone = json!({ "threadId": answer["threadId"], "tabId": answer["tabId"] });
                self.ask("preview.close", gone, Topic::Quiet);
            }
            return;
        };
        tab.server.clone_from(&server);
        if let (Some(server), Ok(answer)) = (&server, &outcome) {
            let thread = answer["threadId"].as_str().unwrap_or_default();
            self.browser.threads.insert(server.clone(), thread.to_owned());
        }
        if let Some(question) = tab.opened_for.take() {
            let answer = match server {
                Some(server) => Ok(json!({ "tabId": server })),
                None => Err(outcome.err().unwrap_or_else(|| "The tab could not be opened.".into())),
            };
            self.answer_question(question, answer);
        }
        self.report_tab(id);
    }

    /// The server lost this tab, so it hears of it again.
    pub fn tab_forgotten(&mut self, id: &str) {
        if let Some(tab) = self.browser.tabs.get_mut(id) {
            (tab.server, tab.offered) = (None, false);
        }
    }

    pub fn report_tab(&mut self, id: &str) {
        let Some(thread) = self.thread_of_page(id) else { return };
        let Some(tab) = self.browser.tabs.get(id) else { return };
        let Some(server) = tab.server.clone().filter(|_| self.connected) else { return };
        let title: String = tab.title.chars().take(MOST_TITLE).collect();
        let (url, is_web) = (&tab.url, tab.url.starts_with("http") && tab.url.len() <= MOST_ADDRESS);
        let status = match &tab.failed {
            _ if !is_web => json!({ "_tag": "Idle" }),
            Some(reason) => {
                json!({ "_tag": "LoadFailed", "url": url, "title": title, "code": -2, "description": reason })
            }
            None if tab.loading => json!({ "_tag": "Loading", "url": url, "title": title }),
            None => json!({ "_tag": "Success", "url": url, "title": title }),
        };
        let report = json!({
            "threadId": thread, "tabId": server, "navStatus": status,
            "canGoBack": tab.can_go_back, "canGoForward": tab.can_go_forward,
        });
        self.ask("preview.reportStatus", report, Topic::PageReported(id.to_owned()));
    }

    /// A tab closes, and the server hears of it.
    pub fn withdraw_tab(&mut self, id: &str) {
        let Some(server) = self.browser.tabs.get(id).and_then(|tab| tab.server.clone()) else { return };
        // No thread has the tab any more, so the one it was in is remembered.
        if let Some(thread) = self.browser.threads.remove(&server).filter(|_| self.connected) {
            self.ask("preview.close", json!({ "threadId": thread, "tabId": server }), Topic::Quiet);
        }
    }

    pub fn hear_page_event(&mut self, event: &Value) {
        let server = event["tabId"].as_str().unwrap_or_default();
        let Some(id) = self.browser.of_server(server) else { return };
        if event["type"] == "closed" {
            if let Some(tab) = self.browser.tabs.get_mut(&id) {
                tab.server = None;
            }
            if let Some(place) = self.browser.order.iter().position(|known| known == &id) {
                self.close_browser_tab(place);
            }
        }
    }

    pub fn answer_question(&mut self, question: u64, outcome: Result<Value, String>) {
        let answer = match outcome {
            Ok(value) => json!({ "id": question, "value": value }),
            Err(problem) => json!({ "id": question, "error": problem }),
        };
        self.ask("previewHost.answer", answer, Topic::Quiet);
    }

    pub fn hear_page_question(&mut self, question: &Value) {
        let Some(number) = question["id"].as_u64() else { return };
        // `None` is answered later.
        if let Some(outcome) = self.hear_screen_question(number, question) {
            if let Some(outcome) = outcome {
                self.answer_question(number, outcome);
            }
            return;
        }
        let outcome = match question["do"].as_str() {
            Some("open") => self.open_for_agent(number, question).transpose(),
            _ => self.serve_page(number, question).transpose(),
        };
        if let Some(outcome) = outcome {
            self.answer_question(number, outcome);
        }
    }

    /// The address that an agent named, if the browser may go there.
    fn address_for_agent(&self, url: &str) -> Result<String, String> {
        let url = addresses::whole(url).ok_or(addresses::ONLY_WEB)?;
        if self.is_own_server(&url) {
            return Err("This is the address of Slop Factory itself, which the browser does not open.".into());
        }
        Ok(url)
    }

    /// Opens a tab beside the thread of the agent. `null` says that another window has that thread.
    fn open_for_agent(&mut self, number: u64, question: &Value) -> Result<Option<Value>, String> {
        let thread = question["threadId"].as_str().unwrap_or_default().to_owned();
        if !self.has_viewers_of(&thread) && question["anywhere"] != true {
            return Ok(Some(Value::Null));
        }
        let url = question["url"].as_str().map(|url| self.address_for_agent(url)).transpose()?.unwrap_or_default();
        let own = self.account_profile(&question["account"]);
        let named = question["profileId"].as_str().or(own.as_deref()).unwrap_or(DEFAULT);
        let profiles = self.browser_profiles();
        let profile = profiles.iter().find(|(id, name)| id == named || name.eq_ignore_ascii_case(named));
        let Some((profile, _)) = profile.cloned() else {
            return Err(format!("There is no browser profile {named:?}."));
        };
        let id = self.new_page_tab(&url, &profile);
        self.note_agent(&id, question);
        if let Some(tab) = self.browser.tabs.get_mut(&id) {
            (tab.by_agent, tab.opened_for, tab.agent_at) = (true, Some(number), self.now);
            tab.thread = Some(thread.clone());
        }
        let shows = question["show"] == true;
        self.browser.order.push(id);
        // It comes to the front without taking the keyboard from the person, when its thread is open.
        if shows && self.open.as_deref() == Some(thread.as_str()) {
            self.browser.active_tab = self.browser.order.len() - 1;
            self.browser.open = true;
            self.viewers.full = false;
        }
        self.offer_tabs();
        self.make_agent_pages();
        Ok(None)
    }

    fn serve_page(&mut self, number: u64, question: &Value) -> Result<Option<Value>, String> {
        let server = question["tabId"].as_str().unwrap_or_default();
        let id = self.browser.of_server(server).ok_or("This tab is closed.")?;
        self.note_agent(&id, question);
        match question["do"].as_str() {
            Some("state") => Ok(Some(self.state_for_agent(&id))),
            Some("navigate") => {
                let url = self.address_for_agent(question["url"].as_str().unwrap_or_default())?;
                self.by_agent(&id);
                self.show_agent_tab(&id);
                if let Some(tab) = self.browser.tabs.get_mut(&id) {
                    // It counts as loading from now on, also before the page says so.
                    (tab.failed, tab.gone, tab.loading) = (None, None, true);
                    tab.url.clone_from(&url);
                    if let Some(page) = tab.page {
                        webview::act(page, Action::Navigate(url));
                    }
                }
                self.make_agent_pages();
                Ok(Some(Value::Null))
            }
            Some("show") => {
                let place = self.browser.order.iter().position(|known| known == &id).ok_or("This tab is closed.")?;
                self.browser.active_tab = place;
                self.browser.open = true;
                self.viewers.full = false;
                Ok(Some(Value::Null))
            }
            Some("protocol") => {
                self.by_agent(&id);
                self.make_agent_pages();
                let method = question["method"].as_str().unwrap_or_default().to_owned();
                let parameters = question["parameters"].to_string();
                let page = self.browser.page(&id).ok_or("This tab shows no page yet. Navigate it first.")?;
                webview::act(page, Action::Protocol { number, method, parameters });
                Ok(None)
            }
            _ => Err("This window does not know how to do that.".into()),
        }
    }

    /// Which account asks, so that the page can say who uses it.
    fn note_agent(&mut self, id: &str, question: &Value) {
        let name = question["account"]["name"].as_str().filter(|name| !name.is_empty());
        if let (Some(name), Some(tab)) = (name, self.browser.tabs.get_mut(id)) {
            tab.agent_name = Some(name.to_owned());
        }
    }

    fn by_agent(&mut self, id: &str) {
        let now = self.now;
        if let Some(tab) = self.browser.tabs.get_mut(id) {
            (tab.by_agent, tab.agent_at) = (true, now);
        }
    }

    fn state_for_agent(&self, id: &str) -> Value {
        let Some(tab) = self.browser.tabs.get(id) else { return Value::Null };
        let profiles = self.browser_profiles().into_iter();
        let profiles: Vec<Value> = profiles.map(|(id, name)| json!({ "id": id, "name": name })).collect();
        let person = tab.page.is_some_and(webview::has_person) && self.now - tab.agent_at >= AGENT_HOLDS;
        json!({
            "url": (!tab.url.is_empty()).then_some(&tab.url),
            "title": tab.title,
            "loading": tab.loading,
            "failed": tab.failed.as_ref().or(tab.gone.as_ref()),
            "visible": self.front_page() == Some(id),
            "zoom": tab.zoom,
            "person": person,
            "profiles": profiles,
        })
    }

    /// What a picture does for the pages, for a window that draws none.
    pub fn serve_agents(&mut self, ctx: &egui::Context) {
        self.hear_pages(ctx);
        self.offer_tabs();
        self.make_agent_pages();
    }
}

// The pages of these tests are those of the stand-in, which takes the place of WebView2 elsewhere.
#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;
    use crate::app::fake;
    use crate::webview::{Event, count, page, say};

    fn ask(app: &mut App, wire: &mut fake::Wire, question: Value) -> Value {
        app.hear_page_question(&question);
        app.hear_pages(&app.ctx.clone());
        let (_, answer) = wire.asked("previewHost.answer");
        assert_eq!(answer["id"], question["id"]);
        answer
    }

    /// A window with a tab that an agent opened in thread `b`, while `a` is on the screen.
    fn with_tab() -> (App, fake::Wire) {
        webview::pretend();
        let (mut app, mut wire) = fake::window();
        app.browser.window.store(1, std::sync::atomic::Ordering::Relaxed);
        let open = json!({ "id": 1, "do": "open", "threadId": "b", "url": "localhost:5173", "show": true });
        assert_eq!(ask(&mut app, &mut wire, open.clone())["value"], Value::Null, "another window may have it");
        let mut anywhere = open;
        (anywhere["id"], anywhere["anywhere"]) = (2.into(), true.into());
        app.hear_page_question(&anywhere);
        let (id, offer) = wire.asked("preview.open");
        assert_eq!((offer["threadId"].as_str(), offer["url"].as_str()), (Some("b"), Some("http://localhost:5173/")));
        app.finish(id, Ok(json!({ "tabId": "tab_1", "threadId": "b" })));
        let (_, answer) = wire.asked("previewHost.answer");
        assert_eq!(answer, json!({ "id": 2, "value": { "tabId": "tab_1" } }));
        (app, wire)
    }

    #[test]
    fn an_agent_uses_a_page_that_nobody_sees() {
        let (mut app, mut wire) = with_tab();
        assert_eq!((app.open.as_deref(), app.browser_shown()), (Some("a"), false), "nothing changes on the screen");
        assert_eq!(count(), 1);
        app.hear_pages(&app.ctx.clone());
        let state = ask(&mut app, &mut wire, json!({ "id": 3, "do": "state", "tabId": "tab_1" }));
        let state = &state["value"];
        assert_eq!((&state["loading"], &state["visible"]), (&false.into(), &false.into()));
        let protocol = json!({ "id": 4, "do": "protocol", "tabId": "tab_1", "method": "X.y", "parameters": {} });
        assert_eq!(ask(&mut app, &mut wire, protocol)["value"]["stand-in for"], "X.y");
        let show = json!({ "id": 5, "do": "show", "tabId": "tab_1" });
        assert_eq!(ask(&mut app, &mut wire, show)["value"], Value::Null);
        let state = ask(&mut app, &mut wire, json!({ "id": 6, "do": "state", "tabId": "tab_1" }));
        assert_eq!(state["value"]["visible"], true);
    }

    #[test]
    fn a_person_in_the_page_is_seen_and_a_click_of_the_agent_is_none() {
        let (mut app, mut wire) = with_tab();
        let id = app.browser.of_server("tab_1").unwrap();
        let shown = app.browser.page(&id).unwrap();
        let state = json!({ "id": 3, "do": "state", "tabId": "tab_1" });
        say(shown, Event::Focus);
        assert_eq!(ask(&mut app, &mut wire, state.clone())["value"]["person"], false);
        assert!(!webview::has_keyboard(shown), "the person keeps the keyboard");
        app.now += 60_000;
        // A person can only be in a page that they see.
        webview::place(shown, webview::Window(1), webview::Place { shown: true, ..Default::default() });
        say(shown, Event::Focus);
        app.hear_pages(&app.ctx.clone());
        assert_eq!(ask(&mut app, &mut wire, state)["value"]["person"], true);
    }

    #[test]
    fn agents_do_not_get_to_the_app_or_to_files() {
        let (mut app, mut wire) = with_tab();
        app.address = "http://127.0.0.1:14073".into();
        for url in ["http://localhost:14073/", "file:///etc/passwd", "javascript:1"] {
            let go = json!({ "id": 9, "do": "navigate", "tabId": "tab_1", "url": url });
            assert!(ask(&mut app, &mut wire, go)["error"].is_string(), "{url}");
        }
        let id = app.browser.of_server("tab_1").unwrap();
        assert_eq!(page(app.browser.page(&id).unwrap()).unwrap().state.url, "http://localhost:5173/");
    }

    #[test]
    fn a_tab_that_is_closed_elsewhere_closes_here() {
        let (mut app, _wire) = with_tab();
        app.hear_page_event(&json!({ "type": "closed", "threadId": "b", "tabId": "tab_1" }));
        assert_eq!((count(), app.browser.tabs.len(), app.browser.order.len()), (0, 0, 0));
    }

    #[test]
    fn a_server_that_started_again_hears_of_the_tabs() {
        let (mut app, mut wire) = with_tab();
        let id = app.browser.of_server("tab_1").unwrap();
        app.report_tab(&id);
        let (number, _) = wire.asked("preview.reportStatus");
        app.finish(number, Err("unknown".into()));
        app.offer_tabs();
        assert_eq!(wire.asked("preview.open").1["url"], "http://localhost:5173/");
    }

    #[test]
    fn each_account_of_an_agent_has_its_own_profile() {
        webview::pretend();
        let (mut app, mut wire) = fake::window();
        app.browser.window.store(1, std::sync::atomic::Ordering::Relaxed);
        for (number, account) in [(1, "claude-work"), (2, "codex-home"), (3, "claude-work")] {
            let open = json!({
                "id": number, "do": "open", "threadId": "b", "url": "example.com", "anywhere": true,
                "account": { "id": account, "name": format!("{account} name") },
            });
            app.hear_page_question(&open);
            let (id, offer) = wire.asked("preview.open");
            assert_eq!(offer["profileId"], format!("account-{account}"));
            app.finish(id, Ok(json!({ "tabId": format!("tab_{number}"), "threadId": "b" })));
            wire.asked("previewHost.answer");
        }
        let profiles = app.browser_profiles();
        let own: Vec<_> = profiles.iter().filter(|(id, _)| id.starts_with("account-")).collect();
        assert_eq!(own.len(), 2, "one profile per account, made once");
        // A profile that the agent names still wins.
        let open = json!({ "id": 4, "do": "open", "threadId": "b", "anywhere": true, "profileId": "default",
            "account": { "id": "claude-work", "name": "Work" } });
        app.hear_page_question(&open);
        assert_eq!(wire.asked("preview.open").1["profileId"], "default");
    }

    #[test]
    fn a_page_stays_when_a_new_thread_begins() {
        webview::pretend();
        let (mut app, _wire) = fake::window();
        app.show_draft();
        let id = app.open_page_tab("https://example.com/", DEFAULT);
        app.go_on_as("b");
        assert_eq!(app.front_page(), Some(&*id));
    }
}
