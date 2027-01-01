//! Under the MCPs of the app: those that Claude brings itself, from claude.ai and from Claude Code. They are only
//! shown here, with a way to sign in (`rust/src/mcp_of_claude.rs`).

use crate::app::{App, Topic};
use crate::bar::icon_button;
use crate::signin::{Look, wide_button};
use crate::theme::{self, icons, sm, xs};
use eframe::egui::{self, Rect, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const ROW: f32 = 46.0;
const CONNECTORS: &str = "https://claude.ai/settings/connectors";

/// An account, and the name of an MCP.
type Key = (String, String);

#[derive(Default)]
pub struct ClaudeTools {
    /// The accounts of Claude with what each has.
    accounts: Option<Result<Vec<Value>, String>>,
    looking: bool,
    /// The project that it was asked for. Each can have others.
    of: Option<String>,
    /// Sign-ins that are open, with the page of each when it is known.
    signing: BTreeMap<Key, Option<String>>,
}

impl ClaudeTools {
    pub fn is_empty(&self) -> bool {
        let has = |it: &Value| it["servers"].as_array().is_some_and(|all| !all.is_empty()) || it["problem"].is_string();
        !matches!(&self.accounts, Some(Ok(accounts)) if accounts.iter().any(has))
    }
}

fn text<'a>(value: &'a Value, field: &str) -> &'a str {
    value[field].as_str().unwrap_or_default()
}

/// What stands at the end of a row that needs nothing.
fn state(server: &Value) -> &'static str {
    match text(server, "status") {
        "project" => "From the project",
        "pending" => "Starting…",
        "disabled" => "Off",
        _ => "No answer",
    }
}

impl App {
    fn load_claude_tools(&mut self) {
        let project = self.project_id().unwrap_or_default();
        self.claude_tools.looking = true;
        self.claude_tools.of = Some(project.clone());
        self.ask("mcp.ofClaude", json!({ "project": project }), Topic::ClaudeTools);
    }

    pub fn hear_claude_tools(&mut self, outcome: Result<Value, String>) {
        self.claude_tools.looking = false;
        self.claude_tools.accounts = Some(outcome.map(|mut answer| match answer["accounts"].take() {
            Value::Array(accounts) => accounts,
            _ => Vec::new(),
        }));
    }

    fn sign_in_to_tool(&mut self, key: Key) {
        let project = self.claude_tools.of.clone().unwrap_or_default();
        let payload = json!({ "account": key.0, "name": key.1, "project": project });
        self.claude_tools.signing.insert(key.clone(), None);
        self.ask("mcp.signIn", payload, Topic::ClaudeToolPage(key));
    }

    pub fn hear_tool_page(&mut self, key: Key, outcome: Result<Value, String>) {
        match outcome {
            Ok(answer) => {
                let page = text(&answer, "page").to_owned();
                let payload = json!({ "account": key.0, "name": key.1 });
                self.claude_tools.signing.insert(key.clone(), Some(page.clone()));
                self.ask("mcp.signedIn", payload, Topic::ClaudeToolSignedIn(key));
                self.ctx.open_url(egui::OpenUrl::new_tab(page));
            }
            Err(problem) => {
                self.claude_tools.signing.remove(&key);
                self.say(problem);
            }
        }
    }

    pub fn hear_tool_signed_in(&mut self, key: Key, outcome: Result<Value, String>) {
        self.claude_tools.signing.remove(&key);
        match outcome {
            Ok(_) => self.load_claude_tools(),
            Err(problem) => self.say(problem),
        }
    }

    /// Gives where it ends.
    pub fn claude_tools_part(&mut self, ui: &mut Ui, left: f32, width: f32, top: f32) -> f32 {
        let project = self.project_id().unwrap_or_default();
        if self.claude_tools.of.as_ref() != Some(&project) && !self.claude_tools.looking {
            self.load_claude_tools();
        }
        let right = left + width;
        let title = sm(theme::text()).weight(600.0).label(ui, pos2(left, top + 4.0), "From Claude");
        let words = if self.claude_tools.looking { "Looking…" } else { "Only Claude uses these." };
        sm(theme::muted()).label(ui, pos2(title.rect.right() + 10.0, top + 4.0), words);
        let again = Rect::from_min_size(pos2(right - 28.0, top), vec2(28.0, 28.0));
        let again = icon_button(ui, again, "Look again", icons::REFRESH_CW, 15.0, theme::muted());
        if again.clicked() && !self.claude_tools.looking {
            self.load_claude_tools();
        }
        if wide_button(ui, right - 34.0, top, "Connectors", "open the connectors on claude.ai", Look::Quiet, true).0 {
            ui.ctx().open_url(egui::OpenUrl::new_tab(CONNECTORS));
        }
        let mut y = top + 40.0;
        let accounts = match self.claude_tools.accounts.clone() {
            None => return y,
            Some(Err(problem)) => {
                sm(theme::error_text()).fit(ui, pos2(left, y), &problem, width);
                return y + 30.0;
            }
            Some(Ok(accounts)) => accounts,
        };
        let several = accounts.len() > 1;
        for account in &accounts {
            if several {
                xs(theme::muted()).weight(500.0).fit(ui, pos2(left, y), text(account, "name"), width);
                y += 24.0;
            }
            let servers = account["servers"].as_array().map(Vec::as_slice).unwrap_or_default();
            if let Some(problem) = account["problem"].as_str() {
                sm(theme::error_text()).fit(ui, pos2(left, y), problem, width);
                y += 30.0;
            } else if servers.is_empty() {
                sm(theme::muted()).label(ui, pos2(left, y), "None yet");
                y += 30.0;
            } else {
                let card = Rect::from_min_size(pos2(left, y), vec2(width, ROW * servers.len() as f32));
                theme::fill(ui.painter(), card, 12.0, theme::popup_card());
                for (place, server) in servers.iter().enumerate() {
                    let row = Rect::from_min_size(pos2(left, y + ROW * place as f32), vec2(width, ROW));
                    if place > 0 {
                        theme::rule(ui.painter(), row.left() + 16.0, row.right() - 16.0, row.top(), theme::border());
                    }
                    self.claude_tool_row(ui, row, text(account, "id"), server);
                }
                y = card.bottom() + 18.0;
            }
        }
        y
    }

    fn claude_tool_row(&mut self, ui: &mut Ui, row: Rect, account: &str, server: &Value) {
        let of_account = text(server, "scope") == "claudeai";
        let sign = if text(server, "host").is_empty() && !of_account { icons::TERMINAL } else { icons::GLOBE };
        sign.at(ui.painter(), row.min + vec2(17.0, 15.0), 16.0, theme::muted());
        let title = text(server, "title");
        let name = sm(theme::text()).weight(600.0);
        let name = name.fit(ui, row.min + vec2(46.0, 13.0), title, (row.width() - 200.0) * 0.5);
        let place = if of_account { "claude.ai" } else { text(server, "host") };
        let from = name.rect.right() + 12.0;
        xs(theme::muted()).fit(ui, pos2(from, row.top() + 15.0), place, (row.right() - 170.0 - from).max(20.0));

        let end = row.right() - 16.0;
        let status = text(server, "status");
        if status != "needs-auth" {
            let count = server["tools"].as_u64().unwrap_or_default();
            let words = match status {
                "connected" => format!("{count} tool{}", if count == 1 { "" } else { "s" }),
                _ => state(server).to_owned(),
            };
            let color = if status == "failed" { theme::error_text() } else { theme::muted() };
            let wide = xs(color).lay(ui.painter(), &words, 150.0).size().x;
            xs(color).label(ui, pos2(end - wide, row.top() + 15.0), &words);
            return;
        }
        let key = (account.to_owned(), text(server, "name").to_owned());
        let open = self.claude_tools.signing.get(&key).cloned();
        let (words, ready) = match &open {
            None => ("Sign in", true),
            Some(None) => ("Opening…", false),
            Some(Some(_)) => ("Open again", true),
        };
        let clicked =
            wide_button(ui, end, row.top() + 9.0, words, &format!("sign in to {title}"), Look::Outline, ready).0;
        if clicked && ready {
            match open.flatten() {
                _ if of_account => ui.ctx().open_url(egui::OpenUrl::new_tab(CONNECTORS)),
                Some(page) => ui.ctx().open_url(egui::OpenUrl::new_tab(page)),
                None => self.sign_in_to_tool(key),
            }
        }
    }
}

#[cfg(test)]
impl App {
    /// For the pictures.
    pub fn show_claude_tools(&mut self) {
        let one = |title: &str, scope: &str, host: &str, status: &str, tools: u32| json!({ "name": title, "title": title, "scope": scope, "host": host, "status": status, "tools": tools });
        let servers = [
            one("recipes", "local", "recipes.example.com", "needs-auth", 0),
            one("tests", "project", "", "project", 0),
            one("Calendar", "claudeai", "", "needs-auth", 0),
            one("Docs", "claudeai", "", "connected", 12),
            one("Drawings", "claudeai", "", "connected", 31),
        ];
        self.claude_tools.of = Some(self.project_id().unwrap_or_default());
        self.hear_claude_tools(Ok(
            json!({ "accounts": [{ "id": "claudeAgent", "name": "Claude", "servers": servers }] }),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;

    #[test]
    fn a_sign_in_opens_its_page_and_then_looks_again() {
        let (mut app, mut wire) = fake::window();
        assert!(app.claude_tools.is_empty());
        app.show_claude_tools();
        assert!(!app.claude_tools.is_empty());
        let key = ("claudeAgent".to_owned(), "recipes".to_owned());
        app.sign_in_to_tool(key.clone());
        let (id, asked) = wire.asked("mcp.signIn");
        assert_eq!((&asked["account"], &asked["name"]), (&json!("claudeAgent"), &json!("recipes")));
        app.finish(id, Ok(json!({ "page": "https://example.com/sign-in" })));
        assert_eq!(app.claude_tools.signing[&key].as_deref(), Some("https://example.com/sign-in"));
        app.finish(wire.asked("mcp.signedIn").0, Ok(json!({})));
        assert!(app.claude_tools.signing.is_empty() && app.claude_tools.looking);
        app.finish(wire.asked("mcp.ofClaude").0, Err("No.".into()));
        assert!(!app.claude_tools.looking && app.claude_tools.is_empty());

        // One that cannot begin gives its button back.
        app.sign_in_to_tool(key);
        app.finish(wire.asked("mcp.signIn").0, Err("It has no page to sign in on.".into()));
        assert!(app.claude_tools.signing.is_empty());
    }
}
