//! The screen of the laptop in the hands of an agent: the card that asks the person first, and the bar that says who
//! has the screen, with Stop. The server decides who may hold it (`rust/src/extra/agent_tools/screen.rs`).

use crate::app::{App, Topic};
use crate::theme::{self, icons, sm, xs};
use eframe::egui::{self, Id, LayerId, Order, Rect, Ui, pos2, vec2};
use serde_json::{Value, json};

/// The layer of the card and the bar. Pages of the browser get holes for it (`covers.rs`).
pub const LAYER: &str = "screen";
/// So long after its last step the bar goes away by itself, as the server lets go of the screen then.
const SHOWN: i64 = 60_000;

/// A thread that asks for the screen, by the number of its question.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub number: u64,
    pub thread: String,
    pub account: String,
}

/// The thread that has the screen, and what it did last.
#[derive(Clone, Debug, PartialEq)]
pub struct Holder {
    pub thread: String,
    pub account: String,
    pub step: String,
    pub at: i64,
}

fn text(value: &Value, name: &str) -> String {
    value[name].as_str().unwrap_or_default().to_owned()
}

impl App {
    /// A question of the server about the screen. Gives whether it is one; an ask is answered later.
    pub fn hear_screen_question(&mut self, number: u64, question: &Value) -> Option<Option<Result<Value, String>>> {
        match question["do"].as_str() {
            Some("screen-ask") => {
                let ask = Ask { number, thread: text(question, "threadId"), account: text(question, "account") };
                self.browser.screen_asks.push(ask);
                self.ctx.request_repaint();
                Some(None)
            }
            Some("screen-step") => {
                let step = text(question, "step");
                self.browser.screen_holder = (step != "is done").then(|| Holder {
                    thread: text(question, "threadId"),
                    account: text(question, "account"),
                    step,
                    at: self.now,
                });
                self.ctx.request_repaint();
                Some(Some(Ok(Value::Null)))
            }
            _ => None,
        }
    }

    pub fn answer_screen(&mut self, allowed: bool) {
        if self.browser.screen_asks.is_empty() {
            return;
        }
        let ask = self.browser.screen_asks.remove(0);
        self.answer_question(ask.number, Ok(json!({ "allowed": allowed })));
    }

    pub fn stop_screen(&mut self) {
        self.browser.screen_holder = None;
        self.ask("slop.screen", json!({ "command": "stop" }), Topic::Action("The agent was not stopped"));
        self.say("The agent let go of your screen. It asks again before it uses it.");
    }

    fn thread_name(&self, thread: &str) -> String {
        let title = self.shell.threads.get(thread).map(|it| it.title.clone()).filter(|it| !it.is_empty());
        title.unwrap_or_else(|| "a thread".to_owned())
    }

    /// The card or the bar at the top of the window, over everything else.
    pub fn screen_card(&mut self, ui: &mut Ui, area: Rect) {
        if self.browser.screen_holder.as_ref().is_some_and(|it| self.now - it.at > SHOWN) {
            self.browser.screen_holder = None;
        }
        let painter = ui.ctx().layer_painter(LayerId::new(Order::Foreground, Id::unique(LAYER)));
        let width = 440f32.min(area.width() - 32.0);
        if let Some(ask) = self.browser.screen_asks.first().cloned() {
            let card = Rect::from_min_size(pos2(area.center().x - width / 2.0, area.top() + 56.0), vec2(width, 132.0));
            theme::float(&painter, card, 12.0);
            let inside = ui.new_child(egui::UiBuilder::new().layer_id(painter.layer_id()).max_rect(card));
            icons::LAPTOP.at(&painter, card.min + vec2(16.0, 16.0), 16.0, theme::text());
            let account = if ask.account.is_empty() { "An agent" } else { &ask.account };
            let title = format!("{account} wants to use your screen");
            sm(theme::text()).weight(600.0).within(&painter, card.min + vec2(42.0, 14.0), &title, width - 58.0);
            let words = format!(
                "For {}. It sees your whole screen, clicks and types until the thread is done. Press Esc on the \
                 keyboard to stop it at any time.",
                self.thread_name(&ask.thread)
            );
            let words = xs(theme::muted()).size(12.0, 18.0).wrap(&painter, &words, width - 58.0);
            theme::label(&inside, card.min + vec2(42.0, 40.0), words, theme::muted());
            let at = |from_right: f32, wide: f32| {
                Rect::from_min_size(pos2(card.right() - from_right, card.bottom() - 42.0), vec2(wide, 28.0))
            };
            if crate::composer::button(&inside, at(244.0, 80.0), "Deny", "deny the screen", false).clicked() {
                self.answer_screen(false);
            } else if crate::composer::button(&inside, at(156.0, 140.0), "Allow this thread", "allow the screen", true)
                .clicked()
            {
                self.answer_screen(true);
            }
            inside.interact(card, Id::unique("screen card"), egui::Sense::click());
        } else if let Some(holder) = self.browser.screen_holder.clone() {
            let bar = Rect::from_min_size(pos2(area.center().x - width / 2.0, area.top() + 8.0), vec2(width, 36.0));
            theme::float(&painter, bar, 10.0);
            let inside = ui.new_child(egui::UiBuilder::new().layer_id(painter.layer_id()).max_rect(bar));
            painter.circle_filled(bar.min + vec2(18.0, 18.0), 4.0, egui::Color32::from_rgb(235, 87, 87));
            let account = if holder.account.is_empty() { "An agent" } else { &holder.account };
            let words = format!("{account} {} · Esc stops it", holder.step);
            sm(theme::text()).within(&painter, bar.min + vec2(32.0, 8.0), &words, width - 120.0);
            let stop = Rect::from_min_size(pos2(bar.right() - 76.0, bar.top() + 4.0), vec2(68.0, 28.0));
            if crate::composer::button(&inside, stop, "Stop", "stop the agent on the screen", true).clicked() {
                self.stop_screen();
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use crate::app::fake;
    use serde_json::{Value, json};

    #[test]
    fn the_person_says_yes_or_no_to_the_screen_and_can_stop_it() {
        let (mut app, mut wire) = fake::window();
        let ask = json!({ "id": 5, "do": "screen-ask", "threadId": "a", "account": "Codex Home" });
        app.hear_page_question(&ask);
        assert_eq!(app.browser.screen_asks.len(), 1);
        app.answer_screen(true);
        let (_, answer) = wire.asked("previewHost.answer");
        assert_eq!(answer, json!({ "id": 5, "value": { "allowed": true } }));
        let step = json!({ "id": 6, "do": "screen-step", "threadId": "a", "account": "Codex Home", "step": "clicks" });
        app.hear_page_question(&step);
        assert_eq!(wire.asked("previewHost.answer").1["value"], Value::Null);
        assert_eq!(app.browser.screen_holder.as_ref().map(|it| it.step.as_str()), Some("clicks"));
        app.stop_screen();
        assert_eq!(wire.asked("slop.screen").1, json!({ "command": "stop" }));
        assert!(app.browser.screen_holder.is_none());
    }
}
