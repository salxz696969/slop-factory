//! Where agents use a browser: the browser of the app, where the person can watch them, or outside the app, in the
//! person's own Chrome through Claude in Chrome. A choice in the settings, which each thread can change for itself.
//! The server reads both when an agent starts (`rust/src/previews.rs`), and Claude starts again by itself when it changes.

use crate::app::App;
use crate::theme::{self, MUTED, TEXT, icons, sm, xs};
use crate::webview::Action;
use eframe::egui::{self, Rect, Sense, Ui, pos2, vec2};
use serde_json::json;

/// How long after its last step an agent still counts as using a tab, in milliseconds.
const USING: i64 = 8_000;

const ABOUT: &str = "In the app, agents use the browser tab here, each account with its own sign-ins, and you can watch \
                     them. Outside the app, Claude uses your own Chrome through Claude in Chrome, which has to be signed \
                     in to the same Claude account. Other agents have no browser outside the app yet. A thread can \
                     change this for itself from the bar above a page that an agent uses.";

const SCREEN: &str = "On Windows, any agent can see your screen, click and type, for desktop programs and for your own \
                      browser. Each thread asks you first, only one thread holds the screen at a time, and Esc on the \
                      keyboard stops it.";

impl App {
    /// Whether agents use a browser outside the app when a thread chose nothing of its own.
    pub fn agents_browse_outside(&self) -> bool {
        self.config.settings["agentBrowserPlace"] == "outside"
    }

    /// Whether the agents of this thread use a browser outside the app.
    pub fn thread_browses_outside(&self, thread: &str) -> bool {
        match self.config.settings["threadAgentBrowserPlace"][thread].as_str() {
            Some(place) => place == "outside",
            None => self.agents_browse_outside(),
        }
    }

    /// The thread's own choice. The choice of the settings stays for the other threads.
    pub fn set_thread_browser_place(&mut self, thread: &str, outside: bool) {
        let place = if outside == self.agents_browse_outside() {
            serde_json::Value::Null
        } else {
            json!(if outside { "outside" } else { "app" })
        };
        self.change_settings(json!({ "threadAgentBrowserPlace": { thread: place } }));
        self.say(if outside {
            "From the next message, agents in this thread use your own browser"
        } else {
            "From the next message, agents in this thread use the browser of the app"
        });
    }

    /// The card in the settings. Gives where it ends.
    pub fn browser_card(&mut self, ui: &mut Ui, left: f32, width: f32, top: f32) -> f32 {
        let painter = ui.painter().clone();
        icons::GLOBE.at(&painter, pos2(left + 16.0, top + 4.0), 16.0, TEXT);
        sm(TEXT).size(16.0, 24.0).weight(600.0).label(ui, pos2(left + 40.0, top), "Browser");
        let card = Rect::from_min_size(pos2(left, top + 36.0), vec2(width, 0.0));
        let frame = painter.add(egui::Shape::Noop);
        sm(TEXT).weight(500.0).label(ui, pos2(card.left() + 17.0, card.top() + 12.0), "Where agents browse");
        let words = xs(MUTED).size(12.0, 18.0).wrap(&painter, ABOUT, card.width() - 290.0);
        let bottom = card.top() + 48.0 + words.size().y;
        theme::label(ui, pos2(card.left() + 17.0, card.top() + 35.0), words, MUTED);
        let mut outside = self.agents_browse_outside();
        if crate::pages::pair(
            ui,
            card.right() - 16.0,
            card.top() + 12.0,
            ["In the app", "Outside the app"],
            &mut outside,
        ) {
            let place = if outside { "outside" } else { "app" };
            self.change_settings(json!({ "agentBrowserPlace": place }));
        }
        theme::rule(&painter, card.left(), card.right(), bottom, theme::BORDER);
        let top = bottom;
        sm(TEXT).weight(500.0).label(ui, pos2(card.left() + 17.0, top + 12.0), "Agents may use your screen");
        let words = xs(MUTED).size(12.0, 18.0).wrap(&painter, SCREEN, card.width() - 290.0);
        let bottom = top + 48.0 + words.size().y;
        theme::label(ui, pos2(card.left() + 17.0, top + 35.0), words, MUTED);
        let on = self.config.settings["agentScreenControl"] != "off";
        if crate::pages::switch(ui, pos2(card.right() - 46.0, top + 14.0), "Agents may use your screen", on).clicked() {
            self.change_settings(json!({ "agentScreenControl": if on { "off" } else { "ask" } }));
        }
        painter.set(frame, egui::epaint::RectShape::filled(card.with_max_y(bottom), 12.0, theme::POPUP_CARD));
        bottom
    }

    /// Whether an agent uses this tab now, and by which name: its account, or "An agent".
    pub fn agent_using(&self, id: &str) -> Option<String> {
        let tab = self.browser.tabs.get(id).filter(|tab| tab.by_agent && self.now - tab.agent_at < USING)?;
        let profiles = self.browser_profiles();
        let account =
            profiles.into_iter().find(|(profile, _)| *profile == tab.profile && profile.starts_with("account-"));
        Some(account.map_or_else(|| "An agent".to_owned(), |(_, name)| name))
    }

    /// The bar above a page that an agent uses: who it is, and the ways to take the page over.
    pub fn agent_bar(&mut self, ui: &mut Ui, area: Rect, id: &str) {
        let Some(name) = self.agent_using(id) else { return };
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        let painter = ui.painter().clone();
        let bar = Rect::from_min_max(area.min + vec2(8.0, 0.0), area.max - vec2(8.0, 8.0));
        theme::fill(&painter, bar, 8.0, theme::PANEL);
        icons::BOT.at(&painter, bar.min + vec2(10.0, 10.0), 16.0, MUTED);
        let thread = self.browser.tabs.get(id).and_then(|tab| tab.thread.clone());
        let words = format!("{name} is using this tab");
        sm(TEXT).within(&painter, bar.min + vec2(34.0, 8.0), &words, bar.width() - 360.0);
        let at = |from_right: f32, wide: f32| {
            Rect::from_min_size(pos2(bar.right() - from_right, bar.top() + 4.0), vec2(wide, 28.0))
        };
        if crate::composer::button(ui, at(338.0, 104.0), "Take control", "take control of the page", false).clicked() {
            // A page that the person uses is theirs: the agent waits until they leave it.
            self.act_on_page(id, Action::Focus);
            if let Some(tab) = self.browser.tabs.get_mut(id) {
                tab.agent_at = 0;
            }
        }
        if crate::composer::button(ui, at(228.0, 104.0), "Open outside", "open the page in my browser", false)
            .on_hover_text("Open this page in your own browser")
            .clicked()
        {
            let ctx = ui.ctx().clone();
            self.open_page_outside(&ctx, id);
        }
        if let Some(thread) = thread {
            let outside = self.thread_browses_outside(&thread);
            let (text, hint) = if outside {
                ("Use this app", "Agents in this thread use the browser of the app from the next message")
            } else {
                ("Use my browser", "Agents in this thread use your own Chrome from the next message")
            };
            if crate::composer::button(ui, at(118.0, 110.0), text, "where agents browse", true)
                .on_hover_text(hint)
                .clicked()
            {
                self.set_thread_browser_place(&thread, !outside);
            }
        }
        let _ = ui.interact(bar, ui.scope_id().with(("agent bar", id)), Sense::hover());
    }

    /// The tab of an agent comes to the front when its thread is on the screen, so that the person sees what it does.
    pub fn show_agent_tab(&mut self, id: &str) {
        let Some(tab) = self.browser.tabs.get(id) else { return };
        if tab.thread.is_none() || tab.thread != self.open {
            return;
        }
        if let Some(place) = self.browser.order.iter().position(|known| known == id) {
            self.browser.active_tab = place;
            self.browser.open = true;
            self.viewers.full = false;
        }
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use crate::app::fake;
    use crate::webview;
    use serde_json::json;

    #[test]
    fn a_thread_can_browse_elsewhere_than_the_settings_say() {
        let (mut app, mut wire) = fake::window();
        app.config.settings = json!({ "agentBrowserPlace": "app", "threadAgentBrowserPlace": { "b": "outside" } });
        assert!(!app.thread_browses_outside("a"));
        assert!(app.thread_browses_outside("b"));
        app.set_thread_browser_place("a", true);
        let (_, asked) = wire.asked("server.updateSettings");
        assert_eq!(asked["patch"], json!({ "threadAgentBrowserPlace": { "a": "outside" } }));
        // Back to what the settings say: the thread keeps no choice of its own.
        app.set_thread_browser_place("b", false);
        let (_, asked) = wire.asked("server.updateSettings");
        assert_eq!(asked["patch"], json!({ "threadAgentBrowserPlace": { "b": null } }));
    }

    #[test]
    fn the_tab_of_an_agent_comes_forward_and_says_who_uses_it() {
        webview::pretend();
        let (mut app, mut wire) = fake::window();
        app.browser.window.store(1, std::sync::atomic::Ordering::Relaxed);
        app.open = Some("b".into());
        let open = json!({ "id": 1, "do": "open", "threadId": "b", "url": "example.com", "show": true,
            "account": { "id": "claude-work", "name": "Claude Work" } });
        app.hear_page_question(&open);
        let (id, _) = wire.asked("preview.open");
        app.finish(id, Ok(json!({ "tabId": "tab_1", "threadId": "b" })));
        wire.asked("previewHost.answer");
        app.browser.open = false;
        let tab = app.browser.of_server("tab_1").unwrap();
        app.hear_page_question(&json!({ "id": 2, "do": "navigate", "tabId": "tab_1", "url": "example.org" }));
        assert!(app.browser.open, "the browser opens for the person to watch");
        assert_eq!(app.agent_using(&tab).as_deref(), Some("Claude Work"));
        app.now += 60_000;
        assert_eq!(app.agent_using(&tab), None, "the bar goes once the agent is done");
    }
}
