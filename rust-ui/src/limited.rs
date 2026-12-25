//! What the window says when an agent cannot go on: a reached limit above the message box, with a way to go on,
//! and an agent that broke at the top of the conversation.

use crate::app::{App, Topic, new_id};
use crate::bar::{icon_button, square};
use crate::clock;
use crate::composer::{Held, Kind};
use crate::drafts::Unsent;
use crate::model::{Conversation, Item, ModelSelection};
use crate::theme::{self, ERROR_TEXT, MUTED, TEXT, icons, rgb, sm, tint, xs};
use eframe::egui::{self, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};

/// How much of the bar is above the message box.
const BAR: f32 = 33.0;

fn failure<'a>(item: &'a Item, part: &str) -> &'a str {
    item.more.get("failure").and_then(|failure| failure[part].as_str()).unwrap_or_default()
}

pub fn is_limit(item: &Item) -> bool {
    item.kind == "error" && failure(item, "class") == "usage_limit"
}

/// The agent says in its own words that a limit is reached. The bar says the same.
fn is_notice(text: &str) -> bool {
    let text = text.trim().replace('’', "'");
    let known = ["You've hit your ", "You're out of extra usage", "Claude AI usage limit reached"];
    let starts = known.iter().any(|start| text.starts_with(start));
    starts && text.len() < 120 && !text.contains(['\n', '|']) && (text.contains("limit") || text.contains("usage"))
}

impl Conversation {
    /// The entry that says that the last reply ended at a limit.
    pub fn limit(&self) -> Option<&Item> {
        let started = self.runs.values().filter(|run| run.status != "queued");
        let run = started.max_by_key(|run| run.ordinal).filter(|run| run.status == "failed")?;
        self.items.iter().rev().find(|item| item.run_id.as_ref() == Some(&run.id) && is_limit(item))
    }

    /// Entries that only repeat what the bar above the message box says, as long as it is there.
    pub fn repeats_limit(&self, limit: &Item, item: &Item) -> bool {
        let last = |item: &Item| {
            let later = |other: &&Item| other.run_id == item.run_id && other.kind == "assistant_message";
            self.items.iter().rev().find(later).is_some_and(|last| last.id == item.id)
        };
        let same = item.run_id == limit.run_id;
        same && (is_limit(item) || (item.kind == "assistant_message" && is_notice(&item.text) && last(item)))
    }
}

/// The words of an error, also when they are inside of JSON.
fn words_of(error: &str) -> String {
    let inner = serde_json::from_str::<Value>(error).ok();
    let inner = inner.as_ref().and_then(|value| value["error"]["message"].as_str());
    inner.filter(|text| !text.trim().is_empty()).unwrap_or(error).to_owned()
}

impl App {
    /// Goes on with the reply that ended at a limit.
    pub fn go_on(&mut self) {
        let run = self.conversation.limit().and_then(|item| item.run_id.clone());
        let (Some(run), Some(thread)) = (run, self.open.clone()) else { return };
        let (unsent, files, model) = (Unsent::default(), Vec::new(), self.chosen_model());
        // The reply must not go on with the access that is being taken away.
        let held = Held { unsent, files, model, queued: false, kind: Kind::GoOn(run.clone()) };
        if let Some(Held { model, .. }) = self.composer.hold(&thread, held) {
            self.ask_to_go_on(&thread, &run, &model);
        }
    }

    pub fn ask_to_go_on(&mut self, thread: &str, run: &str, model: &ModelSelection) {
        let mut command = json!({
            "type": "message.dispatch", "threadId": thread, "createdBy": "user", "creationSource": "web",
            "messageId": new_id(), "text": "", "attachments": [], "modelSelection": model,
            "commandId": new_id(), "manualContinuationOfRunId": run,
        });
        command["dispatchMode"] = json!({ "type": "start_immediately" });
        command["deliveryIntent"] = "auto".into();
        let topic = Topic::Sent { draft: thread.to_owned(), unsent: Unsent::default(), launch: false, stays: true };
        self.ask("orchestration.dispatchCommand", command, topic);
    }

    /// The bar above the message box for a reached limit. Gives its height.
    pub fn limit_bar(&mut self, ui: &mut Ui, frame: Rect) -> f32 {
        let Some(limit) = self.conversation.limit() else { return 0.0 };
        let run = limit.run_id.clone().unwrap_or_default();
        let reset = limit.more.get("failure").and_then(|failure| failure["resetAt"].as_str()).map(str::to_owned);
        let ended = limit.completed_at.unwrap_or(self.now);
        let at = reset.as_deref().and_then(clock::parse);
        let bar = Rect::from_min_max(frame.min + vec2(23.0, -BAR), pos2(frame.right() - 23.0, frame.top() + 14.0));
        let painter = ui.painter().clone();
        theme::fill(&painter, bar, 16.0, rgb(0x36322d));
        theme::outline(&painter, bar, 16.0, tint(theme::WARNING_TEXT, 0.18));
        let middle = bar.top() + 16.0;
        icons::GAUGE.draw(&painter, pos2(bar.left() + 16.0, middle), 12.0, MUTED);
        let mut left = bar.left() + 32.0;
        left += xs(TEXT).weight(500.0).at(&painter, pos2(left, middle - 8.0), "Usage limit reached") + 4.0;
        let known = self.open_thread().map(|thread| thread.limit_recovery.clone()).unwrap_or_default();
        let resumes = known["autoResume"] == true && known["runId"] == run.as_str() && known["resetAt"] == json!(reset);
        let passed = at.is_some_and(|at| at <= self.now);
        let about = match at.map(|at| clock::upcoming(at, self.now)) {
            Some(time) if resumes && !passed => format!("Resumes {time}"),
            Some(time) if passed => format!("Reset {time}"),
            Some(time) => format!("Resets {time}"),
            None => "Reset time unavailable; retry manually".to_owned(),
        };
        let mut right = bar.right() - 12.0;
        let settled = self.open_thread().is_none_or(|thread| thread.settled_at.is_some());
        if at.is_some_and(|at| at > ended) && !settled && self.conversation.open_request().is_none() {
            let words = match (resumes, passed) {
                (true, _) => "Cancel auto-resume",
                (_, true) => "Resume now",
                _ => "Resume at reset",
            };
            let words = xs(TEXT).weight(500.0).lay(&painter, words, 200.0);
            let spot = Rect::from_min_size(pos2(right - words.size().x, middle - 8.0), words.size());
            right = spot.left() - 8.0;
            painter.galley(spot.min, words, TEXT);
            let response = ui.interact(spot, ui.scope_id().with("resume"), Sense::click());
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                let recovery = json!({ "runId": run, "resetAt": reset, "autoResume": !resumes });
                let command =
                    json!({ "type": "thread.metadata.update", "threadId": self.open, "limitRecovery": recovery });
                self.command("Could not change auto-resume", command);
            }
        }
        xs(MUTED).within(&painter, pos2(left, middle - 8.0), &about, (right - left).max(20.0));
        BAR
    }

    /// Why the agent of the open thread broke, over the top of the conversation, until the cross is used.
    pub fn broken_bar(&mut self, ui: &mut Ui, area: Rect) {
        let Some(thread) = self.open_thread().filter(|thread| thread.status == "failed") else { return };
        let Some(error) = thread.last_error.clone().filter(|error| !error.trim().is_empty()) else { return };
        let key = format!("{}\n{}\n{error}", thread.id, thread.latest_run_id.as_deref().unwrap_or_default());
        if thread.last_error_class.as_deref() == Some("usage_limit") || self.seen_errors.contains(&key) {
            return;
        }
        let layer = egui::Area::new(egui::Id::unique("broken")).order(egui::Order::Middle);
        let most = (area.width() - 32.0).min(768.0);
        let words = sm(tint(ERROR_TEXT, 0.85)).wrap(ui.painter(), &words_of(&error), most - 86.0);
        let size = vec2(words.size().x + 86.0, words.size().y + 30.0);
        let place = pos2(area.center().x - size.x / 2.0, area.top() + 12.0);
        layer.fixed_pos(place).constrain(false).show(ui.ctx(), |ui| {
            let (bar, _) = ui.allocate_exact_size(size, Sense::click());
            let painter = ui.painter().clone();
            theme::fill(&painter, bar, 12.0, tint(rgb(0x0a0a0d), 0.94));
            theme::outline(&painter, bar, 12.0, tint(theme::ERROR, 0.32));
            icons::CIRCLE_ALERT.at(&painter, bar.min + vec2(15.0, 17.0), 16.0, theme::ERROR);
            painter.galley(bar.min + vec2(39.0, 15.0), words, ERROR_TEXT);
            let cross = square(bar.right() - 39.0, bar.top() + 13.0, 24.0);
            if icon_button(ui, cross, "Dismiss error", icons::X, 14.0, MUTED).clicked() {
                self.seen_errors.insert(key);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reached_limit_is_said_once() {
        let failure = json!({ "class": "usage_limit", "message": "Later." });
        let entry = |id: &str, kind: &str, text: &str| json!({ "id": id, "runId": "r1", "type": kind, "text": text, "status": "failed", "failure": failure });
        let run = |id: &str, ordinal: u8, status: &str| json!({ "id": id, "ordinal": ordinal, "status": status });
        let mut open = Conversation::default();
        for text in ["Working on it", "You’ve hit your 5-hour limit · resets 7:10am"] {
            let item = entry(text, "assistant_message", text);
            open.items.push(serde_json::from_value(item).unwrap());
        }
        open.items.push(serde_json::from_value(entry("e", "error", "")).unwrap());
        open.runs.insert("r1".into(), serde_json::from_value(run("r1", 1, "failed")).unwrap());
        let hidden = |open: &Conversation| {
            let repeats = |item: &Item| open.limit().is_some_and(|limit| open.repeats_limit(limit, item));
            open.items.iter().map(repeats).collect::<Vec<_>>()
        };
        assert_eq!(hidden(&open), [false, true, true]);
        // It is a part of the past once another reply runs.
        open.runs.insert("r2".into(), serde_json::from_value(run("r2", 2, "running")).unwrap());
        assert_eq!(hidden(&open), [false, false, false]);
    }

    #[test]
    fn a_reply_goes_on_only_with_the_new_access() {
        let (mut app, mut wire) = crate::app::fake::window();
        let failure = json!({ "class": "usage_limit" });
        let item = json!({ "id": "e", "runId": "r1", "type": "error", "status": "failed", "failure": failure });
        app.conversation.items.push(serde_json::from_value(item).unwrap());
        let run = json!({ "id": "r1", "ordinal": 1, "status": "failed" });
        app.conversation.runs.insert("r1".into(), serde_json::from_value(run).unwrap());
        app.change_mode("approval-required");
        app.go_on();
        let (id, sent) = wire.command();
        assert_eq!(sent["type"], "thread.runtime-mode.set");
        assert!(wire.open.iter().all(|(_, _, payload)| payload["type"] != "message.dispatch"));
        app.finish(id, Ok(Value::Null));
        assert_eq!(wire.command().1["manualContinuationOfRunId"], "r1");
    }

    #[test]
    fn errors_inside_of_json_are_read() {
        assert_eq!(words_of(r#"{"error":{"message":"Too long"}}"#), "Too long");
        assert_eq!(words_of("plain"), "plain");
    }
}
