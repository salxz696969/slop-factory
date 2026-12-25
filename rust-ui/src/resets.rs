//! Resets of the usage limits that a plan has saved up: how many an account has, and the button that spends one.
//! As `ResetCredits` in `UsageLimits.tsx` with `usageLimitsCopy.ts`. The server does the rest (`reset_credits.rs`).

use crate::actions::Question;
use crate::app::{App, Topic};
use crate::clock;
use crate::composer::button;
use crate::limits::time_left;
use crate::motion::{self, COLORS};
use crate::pages::Sheet;
use crate::theme::{MUTED, TEXT, tint, xs};
use eframe::egui::{CursorIcon, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

pub const LINE: f32 = 32.0;

/// One kind of reset that can be spent.
#[derive(Debug, PartialEq)]
struct Choice {
    /// Claude has several kinds. Codex takes the next one.
    credit: Option<String>,
    words: String,
    /// What it does, for the question.
    about: String,
}

fn choices(limits: &Value, now: i64) -> Vec<Choice> {
    let credits = &limits["resetCredits"];
    let expires = |at: &Value, words: &str| {
        let at = at.as_str().and_then(clock::parse);
        at.map(|at| format!(" · {words} in {}", time_left(at - now))).unwrap_or_default()
    };
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    if let Some(options) = credits["options"].as_array() {
        let left = |option: &Value| option["availableCount"].as_u64().unwrap_or(0);
        let choice = |option: &Value| Choice {
            credit: option["creditId"].as_str().map(str::to_owned),
            words: format!(
                "{} · {} left{}",
                text(&option["label"]),
                left(option),
                expires(&option["expiresAt"], "expires")
            ),
            about: text(&option["description"]),
        };
        return options.iter().filter(|option| left(option) > 0).map(choice).collect();
    }
    let count = credits["availableCount"].as_u64().unwrap_or(0);
    if count == 0 {
        return Vec::new();
    }
    let resets = if count == 1 { "reset" } else { "resets" };
    let words = format!("{count} {resets} saved up{}", expires(&credits["nextExpiresAt"], "next expires"));
    let about = "Clears the limits that are used up now.".to_owned();
    vec![Choice { credit: None, words, about }]
}

#[derive(Default)]
pub struct Resets {
    /// Accounts whose reset is under way.
    busy: HashSet<String>,
    /// What came of the last one of each account.
    said: HashMap<String, String>,
}

impl Resets {
    /// The page opens again.
    pub fn forget(&mut self) {
        self.said.clear();
    }
}

impl App {
    /// An account of Claude with limits, whose resets cannot be seen without its sign-in.
    fn needs_access(&self, id: &str) -> bool {
        let provider = self.config.provider(id);
        let has_limits = provider.is_some_and(|it| {
            let windows = it["usageLimits"]["windows"].as_array();
            it["driver"] == "claudeAgent" && windows.is_some_and(|windows| !windows.is_empty())
        });
        has_limits && self.config.settings["providerInstances"][id]["usageAccess"] != "allowed"
    }

    pub fn resets_height(&self, id: &str) -> f32 {
        let limits = self.config.provider(id).map(|it| &it["usageLimits"]);
        let count = limits.map_or(0, |limits| choices(limits, self.now).len());
        let more = usize::from(self.needs_access(id)) + usize::from(self.resets.said.contains_key(id));
        (count + more) as f32 * LINE
    }

    /// The resets of an account below its limits. Gives the places of the buttons.
    pub fn reset_lines(&mut self, ui: &mut Ui, area: Rect, id: &str) -> Vec<Rect> {
        let limits = self.config.provider(id).map(|it| it["usageLimits"].clone()).unwrap_or_default();
        let mut buttons = Vec::new();
        let painter = ui.painter().clone();
        let busy = self.resets.busy.contains(id);
        let mut y = area.top();
        for choice in choices(&limits, self.now) {
            let name = choice.credit.as_deref().unwrap_or("next");
            let shown = motion::shows(ui.ctx(), ui.scope_id().with(("reset", id, name)), true, COLORS);
            let words = if busy { "Using…" } else { "Use reset" };
            let place = Rect::from_min_size(pos2(area.right() - 84.0, y + 2.0), vec2(84.0, 26.0));
            xs(tint(MUTED, shown)).within(&painter, pos2(area.left(), y + 7.0), &choice.words, area.width() - 96.0);
            let clicked = button(ui, place, words, &format!("Use {name} of {id}"), false).clicked();
            buttons.push(place);
            if clicked && !busy {
                let title = self.config.account_name(id);
                let (id, credit, about) = (id.to_owned(), choice.credit, choice.about);
                self.question = Some(Question::UseReset { id, credit, title, about });
            }
            y += LINE;
        }
        if let Some(said) = self.resets.said.get(id) {
            xs(TEXT).within(&painter, pos2(area.left(), y + 7.0), said, area.width());
            y += LINE;
        }
        if self.needs_access(id) {
            let words = "To see and use its saved resets, allow \"Usage access\" for this account in Settings.";
            let place = pos2(area.left(), y + 7.0);
            let end = xs(MUTED).lay(&painter, words, area.width()).size().x;
            let line = Rect::from_min_size(place, vec2(end, 16.0));
            let response = ui.interact(line, ui.scope_id().with(("allow access", id)), Sense::click());
            let color = motion::blend(MUTED, TEXT, motion::lit(ui, &response, response.hovered()));
            xs(color).within(&painter, place, words, area.width());
            crate::keyboard::ring(&painter, &response, 4.0);
            buttons.push(line);
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.pages.account = Some(id.to_owned());
                self.open_sheet(Sheet::Settings);
            }
        }
        buttons
    }

    /// Spends a reset, after the person said yes. One at a time for an account.
    pub fn use_reset(&mut self, id: &str, credit: Option<String>) {
        if !self.resets.busy.insert(id.to_owned()) {
            return;
        }
        self.resets.said.remove(id);
        let mut payload = json!({ "instanceId": id });
        if let Some(credit) = credit {
            payload["creditId"] = credit.into();
        }
        self.ask("provider.consumeResetCredit", payload, Topic::Reset(id.to_owned()));
    }

    pub fn hear_reset(&mut self, id: &str, outcome: Result<Value, String>) {
        self.resets.busy.remove(id);
        let words = match &outcome {
            Ok(answer) => match answer["outcome"].as_str() {
                Some("reset") => "Reset done. The limits start again.",
                Some("nothingToReset") => "There is nothing to reset right now.",
                Some("noCredit") => "No reset is left.",
                Some("alreadyRedeemed") => "This reset was used already.",
                _ => "The server gave no clear answer.",
            },
            Err(problem) => problem,
        };
        let words = words.to_owned();
        if self.sheet != Some(Sheet::Usage) {
            self.say(format!("{}: {words}", self.config.account_name(id)));
        }
        self.resets.said.insert(id.to_owned(), words);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;

    #[test]
    fn each_reset_says_how_many_there_are_and_when_they_end() {
        let codex = |count: u32| json!({ "resetCredits": { "availableCount": count, "nextExpiresAt": "1970-01-03T00:00:00Z" } });
        let words = |limits: &Value| choices(limits, 0).into_iter().map(|it| it.words).collect::<Vec<_>>();
        assert_eq!(words(&codex(2)), ["2 resets saved up · next expires in 2d"]);
        assert!(words(&codex(0)).is_empty() && words(&json!({})).is_empty());
        let option = |id: &str, count: u32| json!({ "creditId": id, "label": "Weekly reset", "description": "Refills it.", "availableCount": count });
        let claude =
            json!({ "resetCredits": { "availableCount": 1, "options": [option("w", 1), option("spent", 0)] } });
        let shown = choices(&claude, 0);
        assert_eq!((shown.len(), shown[0].credit.as_deref()), (1, Some("w")));
        assert_eq!((shown[0].words.as_str(), shown[0].about.as_str()), ("Weekly reset · 1 left", "Refills it."));
    }

    #[test]
    fn a_reset_is_asked_for_once_and_says_what_came_of_it() {
        let (mut app, mut wire) = fake::window();
        app.sheet = Some(Sheet::Usage);
        app.use_reset("i", Some("w".into()));
        app.use_reset("i", Some("w".into()));
        let (id, payload) = wire.asked("provider.consumeResetCredit");
        assert_eq!(payload, json!({ "instanceId": "i", "creditId": "w" }));
        assert!(
            wire.open.iter().all(|(_, tag, _)| *tag != "provider.consumeResetCredit"),
            "a second click does nothing"
        );
        app.finish(id, Ok(json!({ "outcome": "reset" })));
        assert_eq!(app.resets.said["i"], "Reset done. The limits start again.");
        app.use_reset("i", None);
        let (id, payload) = wire.asked("provider.consumeResetCredit");
        assert_eq!(payload, json!({ "instanceId": "i" }));
        assert!(!app.resets.said.contains_key("i"));
        app.finish(id, Err("Codex could not redeem the reset credit.".into()));
        assert_eq!(app.resets.said["i"], "Codex could not redeem the reset credit.");
        assert!(app.resets.busy.is_empty());
    }
}
