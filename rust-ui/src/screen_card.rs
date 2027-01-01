//! The screen of the laptop in the hands of an agent: the question to the person over the message box, and the bar that says who
//! has the screen, with Stop. The server decides who may hold it (`rust/src/extra/agent_tools/screen.rs`).

use crate::app::{App, Topic};
use crate::theme::{self, icons, sm, xs};
use eframe::egui::{self, Id, LayerId, Order, Rect, Ui, pos2, vec2};
use serde_json::{Value, json};

/// The layers of the question and the bar. Pages of the browser get holes for it (`covers.rs`).
pub const LAYER: &str = "screen";
pub const BAR: &str = "screen bar";
/// The question is as far in from the sides of the message box as the list of the commands.
const INSET: f32 = 22.0;
/// The width of Deny and Allow.
const BUTTONS: f32 = 152.0;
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
    /// What the server says about the screen. Gives whether it was about that; a question is answered later.
    pub fn hear_screen(&mut self, question: &Value) -> bool {
        match question["do"].as_str() {
            Some("screen-ask") => {
                let Some(number) = question["id"].as_u64() else { return true };
                let ask = Ask { number, thread: text(question, "threadId"), account: text(question, "account") };
                // A thread has one question at a time.
                self.browser.screen_asks.retain(|other| other.thread != ask.thread);
                self.browser.screen_asks.push(ask);
            }
            // Another window answered, or the time is over.
            Some("asked") => {
                let over = question["over"].as_u64();
                let panes = self.pane_apps.values_mut().map(|pane| &mut pane.browser.screen_asks);
                let all = std::iter::once(&mut self.browser.screen_asks).chain(panes);
                all.for_each(|asks| asks.retain(|ask| Some(ask.number) != over));
            }
            Some("screen-step") => {
                let step = text(question, "step");
                self.browser.screen_holder = (step != "is done").then(|| Holder {
                    thread: text(question, "threadId"),
                    account: text(question, "account"),
                    step,
                    at: self.now,
                });
            }
            _ => return false,
        }
        self.ctx.request_repaint();
        true
    }

    /// Each question goes to the message box of its own chat when that is on the screen, and else to the main one.
    pub fn share_screen_asks(&mut self) {
        self.browser.asked_in_box = false;
        let panes = self.pane_apps.values_mut().map(|pane| &mut pane.browser.screen_asks);
        let mut asks: Vec<Ask> =
            std::iter::once(&mut self.browser.screen_asks).chain(panes).flat_map(std::mem::take).collect();
        asks.sort_by_key(|ask| ask.number);
        let covered = self.is_covered(&self.ctx.clone());
        for ask in asks {
            let beside = !covered && self.extra_threads.contains(&ask.thread);
            match self.pane_apps.get_mut(&ask.thread).filter(|_| beside) {
                Some(pane) => pane.browser.screen_asks.push(ask),
                None => self.browser.screen_asks.push(ask),
            }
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

    /// The question over the message box, where the commands are listed too.
    pub fn screen_sheet(&mut self, ui: &mut Ui, frame: Rect) {
        if self.browser.screen_asks.is_empty() || self.is_covered(ui.ctx()) {
            return;
        }
        self.browser.asked_in_box = true;
        // The list of the commands stands there while the person writes one.
        if !self.menu.is_open() {
            self.composer.lists_work = None;
            self.screen_question(ui, frame.shrink2(vec2(INSET, 0.0)), true);
        }
    }

    /// Who wants the screen, with Deny and Allow. It stands on the top edge of `below`.
    fn screen_question(&mut self, ui: &mut Ui, below: Rect, on_box: bool) {
        let Some(ask) = self.browser.screen_asks.first().cloned() else { return };
        let account = if ask.account.is_empty() { "An agent" } else { &ask.account };
        let title = format!("{account} wants to use your screen");
        let words = "It sees, clicks and types until this chat is done. Esc stops it.";
        let words = if self.open.as_ref() == Some(&ask.thread) {
            words.to_owned()
        } else {
            format!("For {}. {words}", self.thread_name(&ask.thread))
        };
        // Without a box there is a dialog, which would keep the clicks from everything in its own order.
        let order = if on_box { Order::Foreground } else { Order::Tooltip };
        let layer = LayerId::new(order, Id::unique(LAYER));
        // The buttons stand beside the words when there is room.
        let wide = below.width() >= 460.0;
        let room = below.width() - 58.0 - if wide { BUTTONS + 12.0 } else { 0.0 };
        let words = xs(theme::muted()).size(12.0, 18.0).wrap(ui.painter(), &words, room);
        let height = 54.0 + words.size().y + if wide { 0.0 } else { 38.0 };
        let panel = Rect::from_min_max(pos2(below.left(), below.top() - height), pos2(below.right(), below.top()));
        let mut ui = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(panel));
        let painter = ui.painter().clone().with_clip_rect(if on_box { panel } else { panel.expand(1.0) });
        let back = if on_box { panel.with_max_y(panel.bottom() + 16.0) } else { panel };
        theme::fill(&painter, back, 16.0, theme::popup());
        theme::outline(&painter, back, 16.0, theme::popup_line());
        // Before the buttons: what comes last gets the clicks.
        ui.interact(panel, ui.scope_id().with("screen sheet"), egui::Sense::click());
        ui.set_clip_rect(panel);
        icons::LAPTOP.at(&painter, panel.min + vec2(16.0, 16.0), 16.0, theme::text());
        sm(theme::text()).weight(600.0).within(&painter, panel.min + vec2(42.0, 14.0), &title, room);
        theme::label(&ui, panel.min + vec2(42.0, 36.0), words, theme::muted());
        let middle = if wide { panel.center().y } else { panel.bottom() - 28.0 };
        let allow = Rect::from_min_size(pos2(panel.right() - 16.0 - 76.0, middle - 14.0), vec2(76.0, 28.0));
        let deny = Rect::from_min_size(pos2(allow.left() - 8.0 - 68.0, allow.top()), vec2(68.0, 28.0));
        if crate::composer::button(&ui, deny, "Deny", "deny the screen", false).clicked() {
            self.answer_screen(false);
        } else if crate::composer::button(&ui, allow, "Allow", "allow the screen", true).clicked() {
            self.answer_screen(true);
        }
    }

    /// The bar that says who has the screen. The question stands here only where no message box is to be seen.
    pub fn screen_card(&mut self, ui: &mut Ui, area: Rect) {
        if self.browser.screen_holder.as_ref().is_some_and(|it| self.now - it.at > SHOWN) {
            self.browser.screen_holder = None;
        }
        let painter = ui.ctx().layer_painter(LayerId::new(Order::Foreground, Id::unique(BAR)));
        let width = 440f32.min(area.width() - 32.0);
        if !self.browser.screen_asks.is_empty() {
            if !self.browser.asked_in_box {
                let wide = 620f32.min(area.width() - 32.0);
                let below =
                    Rect::from_min_size(pos2(area.center().x - wide / 2.0, area.bottom() - 24.0), vec2(wide, 0.0));
                self.screen_question(ui, below, false);
            }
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
    use serde_json::json;

    #[test]
    fn the_person_says_yes_or_no_to_the_screen_and_can_stop_it() {
        let (mut app, mut wire) = fake::window();
        let ask = json!({ "id": 5, "do": "screen-ask", "threadId": "a", "account": "Codex Home" });
        app.hear_page_question(&ask);
        assert_eq!(app.browser.screen_asks.len(), 1);
        app.answer_screen(true);
        let (_, answer) = wire.asked("previewHost.answer");
        assert_eq!(answer, json!({ "id": 5, "value": { "allowed": true } }));
        let step = json!({ "do": "screen-step", "threadId": "a", "account": "Codex Home", "step": "clicks" });
        app.hear_page_question(&step);
        assert_eq!(app.browser.screen_holder.as_ref().map(|it| it.step.as_str()), Some("clicks"));
        app.stop_screen();
        assert_eq!(wire.asked("slop.screen").1, json!({ "command": "stop" }));
        assert!(app.browser.screen_holder.is_none());
    }

    fn ask(app: &mut crate::app::App, id: u64, thread: &str) {
        app.hear_page_question(&json!({ "id": id, "do": "screen-ask", "threadId": thread, "account": "Codex" }));
    }

    #[test]
    fn a_click_over_the_message_box_answers() {
        use crate::context::tests::{SIZE, click, draw, place_of};
        let (mut app, mut wire) = fake::window();
        // One that came again, as after a restart, takes the place of the first.
        ask(&mut app, 4, "a");
        for (id, button) in [(5, "Allow"), (6, "Deny")] {
            ask(&mut app, id, "a");
            draw(&mut app, SIZE, Vec::new());
            let shapes = draw(&mut app, SIZE, Vec::new());
            let at = place_of(&shapes, button).expect("it asks");
            let field = app.composer.place.expect("the message box");
            assert!(at.y < field.top() && at.y > field.top() - 90.0);
            click(&mut app, at);
            assert!(app.browser.screen_asks.is_empty(), "the click did nothing");
            let answer = json!({ "id": id, "value": { "allowed": button == "Allow" } });
            assert_eq!(wire.asked("previewHost.answer").1, answer);
        }
    }

    #[test]
    fn the_question_is_seen_everywhere_and_goes_away_when_another_window_answered() {
        use crate::context::tests::{SIZE, click, draw, place_of};
        let (mut app, mut wire) = fake::window();
        ask(&mut app, 5, "b");
        draw(&mut app, SIZE, Vec::new());
        assert!(place_of(&draw(&mut app, SIZE, Vec::new()), "Allow").is_some(), "over the box of another chat");
        app.open_sheet(crate::pages::Sheet::Settings);
        draw(&mut app, SIZE, Vec::new());
        let at = place_of(&draw(&mut app, SIZE, Vec::new()), "Allow").expect("over the settings");
        click(&mut app, at);
        assert_eq!(wire.asked("previewHost.answer").1["id"], 5);
        ask(&mut app, 6, "b");
        app.hear_page_question(&json!({ "do": "asked", "over": 6 }));
        assert!(app.browser.screen_asks.is_empty());
    }
}
