//! Up in an empty message box brings back what the person sent last in this chat, as in the terminal of Claude. Up again
//! goes to older messages and Down to newer ones, until the box is empty again. Once a message is changed the keys only
//! move the cursor, and in one of several lines they do so until its first or last line. A steer the agent has not read
//! comes back before any of that. Clearing the box takes it away; the cross on the strip leaves it.

use crate::app::App;
use eframe::egui::{self, Event, Key, Ui, text::CCursorRange};

/// The message that was brought back last.
pub struct Recalled {
    /// The draft it is in, and the entry of the conversation it comes from.
    draft: String,
    item: String,
    text: String,
}

/// A steer brought back into the box. It stays with the agent until the box is cleared.
#[derive(Clone)]
pub struct Taking {
    pub draft: String,
    pub message: String,
    /// The steer as it was sent. Enter on this text leaves it.
    pub text: String,
    /// What the box held before the steer was brought back.
    pub before: String,
}

/// The key alone: with Alt or Shift it means something else.
fn is_press(event: &Event, wanted: Key) -> bool {
    matches!(event, Event::Key { key, pressed: true, modifiers, .. } if *key == wanted && modifiers.is_none())
}

/// Whether the cursor is in the first line of the box, and in the last one.
fn lines_at_cursor(ui: &Ui, id: egui::Id) -> (bool, bool) {
    let cursor = egui::TextEdit::load_state(ui.ctx(), id).and_then(|state| state.cursor.char_range());
    let Some((laid, cursor)) = crate::rich::laid(ui, id).zip(cursor.filter(CCursorRange::is_empty)) else {
        return (false, false);
    };
    let row = laid.galley.layout_from_cursor(cursor.primary).row;
    (row == 0, row + 1 >= laid.galley.rows.len())
}

impl App {
    /// What the person sent in this conversation, the oldest first, each with its entry.
    fn sent_messages(&self) -> Vec<(String, String)> {
        let mut all: Vec<(String, String)> = Vec::new();
        for item in &self.conversation.items {
            if item.kind != "user_message" || item.status == "withdrawn" || self.conversation.is_taken_back(item) {
                continue;
            }
            // The reply it answered is not a part of what was typed.
            let text = crate::replies::split_reference(&item.text).1;
            let text = crate::menu::typed_command(text).unwrap_or_else(|| text.to_owned());
            let is_new = all.last().is_none_or(|(_, last)| *last != text);
            if is_new && !text.trim().is_empty() {
                all.push((item.id.clone(), text));
            }
        }
        all
    }

    /// Takes Up and Down before the message box gets them. `key` is the draft that it shows.
    pub fn recall_keys(&mut self, ui: &Ui, key: &str) {
        let id = self.message_box();
        // The answer to a question and a waiting message are no new message.
        let is_message = key == self.draft_key() && !self.stored.editing.contains_key(key);
        if !is_message || !ui.memory(|memory| memory.has_focus(id)) {
            return;
        }
        let text = self.stored.draft(key);
        // The whole steer is selected. Up and Down leave that selection where it is.
        if self.composer.taking.as_ref().is_some_and(|taking| taking.draft == key && taking.text == text) {
            let arrow = |event: &Event| is_press(event, Key::ArrowUp) || is_press(event, Key::ArrowDown);
            if ui.input(|input| input.events.iter().any(arrow)) {
                ui.input_mut(|input| input.events.retain(|event| !arrow(event)));
            }
            return;
        }
        let shown = self.composer.recalled.as_ref().filter(|it| it.draft == key && it.text == text);
        let shown = shown.map(|it| it.item.clone());
        if shown.is_none() && !text.is_empty() {
            return;
        }
        let (first, last) = if shown.is_some() { lines_at_cursor(ui, id) } else { (true, false) };
        let pressed = |wanted: Key| ui.input(|input| input.events.iter().any(|event| is_press(event, wanted)));
        let older = first && pressed(Key::ArrowUp);
        if !older && !(last && pressed(Key::ArrowDown)) {
            return;
        }
        let arrow = if older { Key::ArrowUp } else { Key::ArrowDown };
        let take = || ui.input_mut(|input| input.events.retain(|event| !is_press(event, arrow)));
        // One the agent has not read yet comes back before history and before a message that waits.
        if shown.is_none() && older && self.take_last_steer() {
            return take();
        }
        // One that still waits is the last one, and is changed where it stands instead of being sent twice.
        if shown.is_none() && self.edit_last_waiting() {
            return take();
        }
        let sent = self.sent_messages();
        let place = shown.and_then(|item| sent.iter().position(|(known, _)| *known == item));
        let next = match place {
            Some(place) if older => place.checked_sub(1),
            Some(place) => Some(place + 1),
            None => sent.len().checked_sub(1),
        };
        // Before the oldest one there is nothing, and after the newest one the empty box.
        let Some(next) = next else { return };
        take();
        let Some((item, text)) = sent.get(next).cloned() else {
            self.composer.recalled = None;
            return self.stored.set_draft(key, String::new());
        };
        let message = self.conversation.items.iter().find(|known| known.id == item);
        let message = message.and_then(|item| item.message_id.as_ref());
        let records = message.and_then(|message| self.conversation.records.get(message)).cloned();
        self.know_records(records.unwrap_or_default());
        self.leave_list_closed(&text);
        self.stored.set_draft(key, text.clone());
        self.composer.recalled = Some(Recalled { draft: key.to_owned(), item, text });
    }

    /// Brings the newest unread steer into the box and selects it, so one Backspace clears it.
    fn take_last_steer(&mut self) -> bool {
        let key = self.draft_key();
        if self.composer.taking.as_ref().is_some_and(|taking| taking.draft == key) {
            return false;
        }
        let found = self
            .conversation
            .items
            .iter()
            .rev()
            .find(|item| crate::folds::is_unread(item) && !self.conversation.is_taken_back(item));
        let Some(item) = found else { return false };
        let Some(message) = item.message_id.clone() else { return false };
        let text = crate::replies::split_reference(&item.text).1;
        let text = crate::menu::typed_command(text).unwrap_or_else(|| text.to_owned());
        if text.trim().is_empty() {
            return false;
        }
        let records = self.conversation.records.get(&message).cloned().unwrap_or_default();
        self.know_records(records);
        self.leave_list_closed(&text);
        let before = self.stored.draft(&key).to_owned();
        self.stored.set_draft(&key, text.clone());
        self.composer.taking = Some(Taking { draft: key, message, text, before });
        self.composer.select_text = true;
        self.composer.focus = true;
        self.composer.recalled = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Modifiers, RawInput, Rect, pos2, vec2};
    use serde_json::json;

    fn draw(app: &mut App, events: Vec<Event>) {
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 700.0));
        let input = RawInput { screen_rect: Some(area), events, ..RawInput::default() };
        app.ctx.clone().run_ui(input, |ui| app.room = app.composer(ui, area)).textures_delta.clear();
    }

    fn press(app: &mut App, key: Key, modifiers: Modifiers) -> String {
        draw(app, vec![Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }]);
        draw(app, vec![]);
        app.stored.draft("a").to_owned()
    }

    fn chat(messages: &[&str]) -> (App, crate::app::fake::Wire) {
        let (mut app, wire) = crate::app::fake::window();
        crate::theme::install(&app.ctx);
        let items = messages.iter().enumerate().flat_map(|(place, text)| {
            let message = json!({ "id": format!("m{place}"), "type": "user_message", "text": text, "messageId": format!("i{place}") });
            [message, json!({ "id": format!("r{place}"), "type": "assistant_message", "text": "A reply" })]
        });
        app.conversation.items = items.map(|item| serde_json::from_value(item).unwrap()).collect();
        app.conversation.loaded = true;
        app.composer.focus = true;
        (0..4).for_each(|_| draw(&mut app, vec![]));
        (app, wire)
    }

    #[test]
    fn up_goes_through_what_was_sent_and_down_comes_back() {
        let ran = "I ran this command:\n\n```sh\ngit status\n```\n\nIt finished without output.";
        let third = "[Yes](t3-context://v1/response/response_1) third";
        let (mut app, _wire) = chat(&["first", "second", "second", " ", ran, third]);
        let mut seen = Vec::new();
        for key in [Key::ArrowUp; 5].into_iter().chain([Key::ArrowDown; 5]) {
            seen.push(press(&mut app, key, Modifiers::NONE));
        }
        let all = ["third", "!git status", "second", "first", "first", "second", "!git status", "third", "", ""];
        assert_eq!(seen, all);
    }

    #[test]
    fn words_of_the_person_are_never_replaced() {
        let (mut app, _wire) = chat(&["first", "second"]);
        assert_eq!(press(&mut app, Key::ArrowUp, Modifiers::SHIFT), "");
        draw(&mut app, vec![Event::Text("own".into())]);
        assert_eq!(press(&mut app, Key::ArrowUp, Modifiers::NONE), "own");
        app.stored.set_draft("a", String::new());
        draw(&mut app, vec![]);
        assert_eq!(press(&mut app, Key::ArrowUp, Modifiers::NONE), "second");
        draw(&mut app, vec![Event::Text("!".into())]);
        assert_eq!(press(&mut app, Key::ArrowUp, Modifiers::NONE), "second!", "the cursor stood at its end");
        assert_eq!(press(&mut app, Key::ArrowDown, Modifiers::NONE), "second!");
    }

    #[test]
    fn in_several_lines_the_cursor_moves_first() {
        let (mut app, _wire) = chat(&["first", "one\ntwo"]);
        assert_eq!(press(&mut app, Key::ArrowUp, Modifiers::NONE), "one\ntwo");
        assert_eq!(press(&mut app, Key::ArrowUp, Modifiers::NONE), "one\ntwo");
        assert_eq!(press(&mut app, Key::ArrowUp, Modifiers::NONE), "first");
    }

    #[test]
    fn a_waiting_message_is_changed_where_it_stands() {
        let (mut app, _wire) = chat(&["first"]);
        let run = json!({ "id": "q", "status": "queued", "userMessageId": "w", "ordinal": 2 });
        app.conversation.runs.insert("q".into(), serde_json::from_value(run).unwrap());
        app.conversation.messages.insert("w".into(), "waits".into());
        assert_eq!(press(&mut app, Key::ArrowUp, Modifiers::NONE), "waits");
        assert_eq!(app.stored.editing["a"].run, "q");
        assert_eq!(press(&mut app, Key::ArrowUp, Modifiers::NONE), "waits");
    }

    fn unread(app: &mut App, text: &str) {
        let steer = json!({
            "id": "s", "type": "user_message", "text": text, "messageId": "ms",
            "status": "pending", "inputIntent": "steer",
        });
        app.conversation.items.push(serde_json::from_value(steer).unwrap());
    }

    #[test]
    fn up_on_an_unread_steer_brings_it_back_and_backspace_removes_it() {
        let (mut app, mut wire) = chat(&["first"]);
        unread(&mut app, "stop that");
        assert_eq!(press(&mut app, Key::ArrowUp, Modifiers::NONE), "stop that");
        assert!(app.composer.taking.as_ref().is_some_and(|taking| taking.message == "ms"));
        assert!(app.composer.recalled.is_none());
        assert_eq!(press(&mut app, Key::ArrowUp, Modifiers::NONE), "stop that");
        let mut draft = String::new();
        for _ in 0..9 {
            draft = press(&mut app, Key::Backspace, Modifiers::NONE);
        }
        assert_eq!(draft, "");
        let (_, command) = wire.command();
        assert_eq!((command["type"].as_str(), command["messageId"].as_str()), (Some("steer.withdraw"), Some("ms")),);
        assert_eq!(command["threadId"].as_str(), Some("a"));
    }

    #[test]
    fn enter_on_the_same_steer_leaves_it() {
        let (mut app, mut wire) = chat(&["first"]);
        unread(&mut app, "stop that");
        assert_eq!(press(&mut app, Key::ArrowUp, Modifiers::NONE), "stop that");
        assert_eq!(press(&mut app, Key::Enter, Modifiers::NONE), "");
        assert!(app.composer.taking.is_none());
        assert!(!wire.has_asked("orchestration.dispatchCommand", "steer.withdraw"));
    }

    #[test]
    fn enter_on_a_changed_steer_takes_it_back_before_sending() {
        let (mut app, mut wire) = chat(&["first"]);
        unread(&mut app, "stop that");
        assert_eq!(press(&mut app, Key::ArrowUp, Modifiers::NONE), "stop that");
        app.stored.set_draft("a", "else".into());
        assert_eq!(press(&mut app, Key::Enter, Modifiers::NONE), "");
        let (_, command) = wire.command();
        assert_eq!(command["type"].as_str(), Some("steer.withdraw"));
        assert!(!wire.has_asked("orchestration.dispatchCommand", "message.dispatch"));
    }

    #[test]
    fn an_unread_steer_comes_before_a_message_that_waits() {
        let (mut app, _wire) = chat(&["first"]);
        unread(&mut app, "stop that");
        let run = json!({ "id": "q", "status": "queued", "userMessageId": "w", "ordinal": 2 });
        app.conversation.runs.insert("q".into(), serde_json::from_value(run).unwrap());
        app.conversation.messages.insert("w".into(), "waits".into());
        assert_eq!(press(&mut app, Key::ArrowUp, Modifiers::NONE), "stop that");
        assert!(!app.stored.editing.contains_key("a"));
    }
}
