//! Resets that a plan has saved up: how many an account has, until when, and the button that spends one.

use crate::actions::Question;
use crate::app::{App, Topic};
use crate::clock;
use crate::composer::button;
use crate::theme::{MUTED, TEXT, xs};
use eframe::egui::{Rect, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::collections::HashMap;

const LINE: f32 = 30.0;

/// What became of the button of an account.
pub enum Use {
    /// It was asked for, and nothing else can be asked until the answer.
    Runs,
    Said(String),
}

pub type Uses = HashMap<String, Use>;

/// One kind of reset that can be spent.
#[derive(Debug, PartialEq)]
struct Choice {
    /// Claude has several kinds. Codex takes the next one itself.
    credit: Option<String>,
    summary: String,
    action: &'static str,
    /// What the question says before it is spent.
    about: String,
}

/// `2d 4h`, `4h 30m` or `12m`.
fn duration(milliseconds: i64) -> String {
    let minutes = (milliseconds.max(0) / 60_000).max(1);
    match (minutes / 1440, minutes / 60 % 24, minutes % 60) {
        (0, 0, minutes) => format!("{minutes}m"),
        (0, hours, minutes) => format!("{hours}h {minutes}m"),
        (days, hours, _) => format!("{days}d {hours}h"),
    }
}

fn choices(credits: &Value, now: i64) -> Vec<Choice> {
    let count = |of: &Value| of["availableCount"].as_u64().unwrap_or(0);
    let expires = |at: &Value| at.as_str().and_then(clock::parse).map(|at| duration(at - now));
    if count(credits) == 0 {
        return Vec::new();
    }
    if let Some(options) = credits["options"].as_array() {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let of = |option: &Value| {
            let label = text(&option["label"]);
            let end = expires(&option["expiresAt"]).map(|left| format!(" · expires in {left}")).unwrap_or_default();
            Choice {
                credit: Some(text(&option["creditId"])),
                summary: format!("{label} · {} left{end}", count(option)),
                action: "Use",
                about: format!("{label}: {} This cannot be undone.", text(&option["description"])),
            }
        };
        return options.iter().filter(|option| count(option) > 0).map(of).collect();
    }
    let many = count(credits);
    let word = if many == 1 { "reset" } else { "resets" };
    let end = expires(&credits["nextExpiresAt"]);
    let end = end.map(|left| format!(" · next expires in {left}")).unwrap_or_default();
    vec![Choice {
        credit: None,
        summary: format!("{many} {word} saved up{end}"),
        action: "Use reset",
        about: "This uses one saved reset of the account and clears its current limits. It cannot be undone.".into(),
    }]
}

fn said(answer: &Value) -> String {
    let words = match answer["outcome"].as_str() {
        Some("reset") => "The reset was used, and the limits are clear.",
        Some("nothingToReset") => "There is nothing to reset now.",
        Some("alreadyRedeemed") => "This reset was used already.",
        _ => "There is no reset left.",
    };
    answer["warning"].as_str().unwrap_or(words).to_owned()
}

impl App {
    /// How a person gets to see the resets of this account, when they are not read.
    fn resets_are_hidden(&self, provider: &Value) -> bool {
        let id = provider["instanceId"].as_str().unwrap_or_default();
        let access = &self.config.settings["providerInstances"][id]["usageAccess"];
        let limits = &provider["usageLimits"];
        provider["driver"] == "claudeAgent"
            && provider["auth"]["type"].is_string()
            && limits["resetCredits"].is_null()
            && limits["unavailable"].is_null()
            && access != "allowed"
    }

    /// The height of `resets`.
    pub fn resets_height(&self, provider: &Value) -> f32 {
        let id = provider["instanceId"].as_str().unwrap_or_default();
        let lines = choices(&provider["usageLimits"]["resetCredits"], self.now).len();
        let said = usize::from(matches!(self.resets.get(id), Some(Use::Said(_))));
        (lines + said + usize::from(self.resets_are_hidden(provider))) as f32 * LINE
    }

    /// The saved resets of an account at the lower end of its card.
    pub fn resets(&mut self, ui: &Ui, area: Rect, provider: &Value) {
        let id = provider["instanceId"].as_str().unwrap_or_default().to_owned();
        let painter = ui.painter().clone();
        let mut y = area.top();
        let runs = matches!(self.resets.get(&id), Some(Use::Runs));
        let place = |y: f32, words: &str| {
            let width = xs(TEXT).weight(500.0).lay(&painter, words, 160.0).size().x + 20.0;
            Rect::from_min_size(pos2(area.right() - width, y), vec2(width, 24.0))
        };
        for choice in choices(&provider["usageLimits"]["resetCredits"], self.now) {
            let action = if runs { "Using…" } else { choice.action };
            let at = place(y, action);
            xs(MUTED).within(&painter, pos2(area.left(), y + 4.0), &choice.summary, at.left() - area.left() - 12.0);
            let name = format!("{action}: {id}, {}", choice.summary);
            if button(ui, at, action, &name, false).clicked() && !runs {
                let title = self.config.account_name(&id);
                let (credit, about) = (choice.credit, choice.about);
                self.question = Some(Question::UseReset { id: id.clone(), title, credit, about });
            }
            y += LINE;
        }
        if let Some(Use::Said(words)) = self.resets.get(&id) {
            xs(TEXT).within(&painter, pos2(area.left(), y + 4.0), words, area.width());
            y += LINE;
        }
        if self.resets_are_hidden(provider) {
            let at = place(y, "Allow");
            let words = "Saved resets are not read. Allow usage access, which asks Anthropic with this sign-in.";
            xs(MUTED).within(&painter, pos2(area.left(), y + 4.0), words, at.left() - area.left() - 12.0);
            if button(ui, at, "Allow", &format!("Allow usage access for {id}"), false).clicked() {
                self.change_account(&id, |instance| instance["usageAccess"] = "allowed".into());
            }
        }
    }

    /// Spends a reset, after the person said yes.
    pub fn use_reset(&mut self, id: String, credit: Option<String>) {
        if matches!(self.resets.get(&id), Some(Use::Runs)) {
            return;
        }
        let mut payload = json!({ "instanceId": id });
        if let Some(credit) = credit {
            payload["creditId"] = credit.into();
        }
        self.resets.insert(id.clone(), Use::Runs);
        self.ask("provider.consumeResetCredit", payload, Topic::ResetUsed(id));
    }

    pub fn hear_reset(&mut self, id: String, outcome: Result<Value, String>) {
        let words = match outcome {
            Ok(answer) => said(&answer),
            Err(problem) => format!("The reset was not used. {problem}"),
        };
        if self.sheet != Some(crate::pages::Sheet::Usage) {
            self.say(words.clone());
        }
        self.resets.insert(id, Use::Said(words));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_of_reset_says_how_many_and_until_when() {
        let now = clock::parse("2026-12-25T00:00:00Z").unwrap();
        let credits = json!({ "availableCount": 1, "nextExpiresAt": "2026-12-27T04:30:00Z" });
        assert_eq!(choices(&credits, now)[0].summary, "1 reset saved up · next expires in 2d 4h");
        let credits = json!({ "availableCount": 3, "nextCreditId": "a", "options": [
            { "creditId": "a", "label": "Weekly reset", "description": "Refills it.", "availableCount": 3 },
            { "creditId": "b", "label": "Full reset", "description": "All.", "availableCount": 0 },
        ]});
        let all = choices(&credits, now);
        assert_eq!((all.len(), all[0].summary.as_str()), (1, "Weekly reset · 3 left"));
        assert_eq!(all[0].about, "Weekly reset: Refills it. This cannot be undone.");
        assert_eq!(choices(&json!({ "availableCount": 0, "options": [] }), now), []);
        assert_eq!(choices(&Value::Null, now), []);
    }

    #[test]
    fn a_reset_is_asked_for_once_and_only_after_a_yes() {
        let (mut app, mut wire) = crate::app::fake::window();
        let about = String::new();
        app.question = Some(Question::UseReset { id: "i".into(), title: "I".into(), credit: Some("a".into()), about });
        assert!(app.resets.is_empty());
        app.answer_question_of_app(true);
        app.use_reset("i".into(), Some("a".into()));
        let (id, asked) = wire.asked("provider.consumeResetCredit");
        assert_eq!(asked, json!({ "instanceId": "i", "creditId": "a" }));
        assert!(!wire.open.iter().any(|(_, tag, _)| *tag == "provider.consumeResetCredit"), "one click, one request");
        app.finish(id, Ok(json!({ "outcome": "reset" })));
        assert!(matches!(&app.resets["i"], Use::Said(words) if words.contains("clear")));
        // An unclear end is said, and the button is there again.
        app.use_reset("i".into(), None);
        let (id, _) = wire.asked("provider.consumeResetCredit");
        app.finish(id, Err("No answer.".into()));
        assert!(matches!(&app.resets["i"], Use::Said(words) if words.contains("No answer.")));
    }
}
