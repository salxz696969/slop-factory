//! Which text field has the keyboard, and what happens when it loses it without the person's doing. Words
//! that nobody takes go to the message box, where the next Enter would send them to the agent.

use crate::app::App;
use eframe::egui::{Event, Id, Key, Rect, TextEdit, Ui};

/// Words that come so soon after a field was open may have been meant for it.
const MOMENT: i64 = 3_000;
/// After such words Enter sends only when it does not follow them at once.
const PAUSE: i64 = 1_500;
/// So long the person has not seen yet that their words are in the message box.
const UNSEEN: i64 = 10_000;
/// A page that takes the keyboard so soon after a key does it while the person writes.
const WRITING: i64 = 1_000;
/// So long after words were looked for, a page may take the keyboard because of that.
const SEARCHING: i64 = 1_500;

#[derive(Default)]
pub struct Keyboard {
    /// The field that has the keyboard, or lost it although the person did nothing for that. Never the message box.
    field: Option<Id>,
    /// When a field had the keyboard last.
    field_at: i64,
    /// When something was typed last, and how long nothing was before the Enter of this picture.
    pub typed_at: i64,
    rest: i64,
    /// The person did something in the last picture that leaves a field.
    left: bool,
    /// When words were looked for in a page last.
    pub searched_at: i64,
    /// What is typed in the message box now may have been meant for another field.
    stray: bool,
}

/// The id of a text field. Without one of its own egui counts the parts drawn before it, and a field whose
/// number changes loses the keyboard.
pub fn field_id(ui: &Ui, name: &str) -> Id {
    ui.scope_id().with(("field", name))
}

/// Whether the mouse was pressed or let go in this place just now.
pub fn pressed_in(ui: &Ui, place: Rect) -> bool {
    ui.input(|input| {
        let hits = |event: &Event| matches!(event, Event::PointerButton { pos, .. } if place.contains(*pos));
        input.events.iter().any(hits)
    })
}

/// The person leaves a field with this: a click, a shortcut, or a key that ends the writing.
fn leaves(event: &Event) -> bool {
    match event {
        Event::PointerButton { .. } | Event::Touch { .. } => true,
        Event::Key { key, pressed: true, modifiers, .. } => {
            matches!(key, Key::Enter | Key::Escape | Key::Tab) || modifiers.ctrl || modifiers.alt
        }
        _ => false,
    }
}

impl App {
    /// Before anything listens to the keys: gives the keyboard back to a field that lost it by itself.
    pub fn watch_keyboard(&mut self, ui: &Ui) {
        let (left, clicked, typed, writes) = ui.input(|input| {
            let clicks = |event: &Event| matches!(event, Event::PointerButton { pressed: true, .. });
            let types = |event: &Event| matches!(event, Event::Key { pressed: true, .. });
            let writes = |event: &Event| match event {
                Event::Text(_) | Event::Paste(_) => true,
                Event::Key { key, pressed, .. } => *pressed && *key != Key::Enter,
                _ => false,
            };
            let any = |is: &dyn Fn(&Event) -> bool| input.events.iter().any(is);
            (any(&leaves), any(&clicks), any(&types), any(&writes))
        });
        let left_before = std::mem::replace(&mut self.keyboard.left, left);
        self.keyboard.rest = if writes { 0 } else { self.now - self.keyboard.typed_at };
        if typed || writes {
            self.keyboard.typed_at = self.now;
        }
        if clicked {
            self.keyboard.stray = false;
        }
        let focused = ui.memory(|memory| memory.focused());
        let is_field = |id: &Id| *id != self.message_box() && TextEdit::load_state(ui.ctx(), *id).is_some();
        if let Some(field) = focused.filter(is_field) {
            self.keyboard.field_at = self.now;
            // A field that just closed still has it in the picture after that.
            let is_done = left || (left_before && self.composer.focus);
            self.keyboard.field = (!is_done).then_some(field);
            return;
        }
        if left || focused.is_some() || self.browser.has_keyboard() {
            self.keyboard.field = None;
            return;
        }
        // One that is not on the screen any more cannot take it.
        if let Some(field) = self.keyboard.field.filter(|field| ui.ctx().read_response(*field).is_some()) {
            ui.memory_mut(|memory| memory.request_focus(field));
        }
    }

    /// The message box takes words that no field has asked for.
    pub fn words_go_to_box(&mut self) {
        if self.now - self.keyboard.field_at < MOMENT {
            self.keyboard.stray = true;
        }
    }

    /// The message box gets the keyboard from the app. When that is not the person's doing, somebody may
    /// still be writing in another field.
    pub fn box_takes_keyboard(&mut self) {
        if self.keyboard.field.take().is_some() {
            self.keyboard.stray = true;
        }
    }

    /// The person is done with the field, also when it closes only later.
    pub fn leave_field(&mut self) {
        self.keyboard.field = None;
    }

    /// Whether Enter must not send, because the words may have been meant for another field.
    pub fn holds_enter(&mut self) -> bool {
        let unseen = self.now - self.keyboard.field_at < UNSEEN;
        self.keyboard.stray &= unseen && self.keyboard.rest < PAUSE;
        if !self.keyboard.stray {
            return false;
        }
        self.say("Not sent: a moment ago you wrote in another field. Look at the message, then press Enter once more.");
        true
    }

    /// Whether a page took the keyboard by itself while the person writes or looks for words.
    pub fn page_disturbs(&self, ctx: &eframe::egui::Context) -> bool {
        let now = crate::clock::now();
        let writes = ctx.memory(|memory| memory.focused().is_some()) && now - self.keyboard.typed_at < WRITING;
        writes || now - self.keyboard.searched_at < SEARCHING
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;
    use eframe::egui::{Modifiers, RawInput, pos2};

    fn draw(app: &mut App, events: Vec<Event>) {
        let ctx = app.ctx.clone();
        let screen_rect = Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(1400.0, 900.0)));
        let mut output = ctx.run_ui(RawInput { screen_rect, events, ..RawInput::default() }, |ui| app.window(ui));
        output.textures_delta.clear();
    }

    fn enter() -> Event {
        let (key, modifiers) = (Key::Enter, Modifiers::NONE);
        Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }
    }

    fn window() -> (App, fake::Wire) {
        let (mut app, wire) = fake::window();
        crate::theme::install(&app.ctx);
        for _ in 0..3 {
            draw(&mut app, Vec::new());
        }
        (app, wire)
    }

    fn write(app: &mut App, text: &str) {
        for sign in text.chars() {
            draw(app, vec![Event::Text(sign.into())]);
        }
    }

    #[test]
    fn a_field_that_loses_the_keyboard_by_itself_gets_it_back() {
        let (mut app, _wire) = window();
        app.open_find();
        draw(&mut app, Vec::new());
        write(&mut app, "ca");
        app.ctx.memory_mut(|memory| memory.stop_text_input());
        write(&mut app, "rs");
        assert_eq!(app.find.as_ref().unwrap().text, "cars");
        assert_eq!(app.stored.draft("a"), "");
    }

    #[test]
    fn words_for_a_field_that_went_away_are_not_sent_at_once() {
        let (mut app, mut wire) = window();
        app.open_find();
        draw(&mut app, Vec::new());
        write(&mut app, "ca");
        // It closes without the person.
        app.find = None;
        draw(&mut app, Vec::new());
        write(&mut app, "rs");
        assert_eq!(app.stored.draft("a"), "rs", "nothing is lost");
        for _ in 0..3 {
            draw(&mut app, vec![enter()]);
        }
        draw(&mut app, vec![Event::Text("x".into()), enter()]);
        assert!(!wire.has_asked("orchestration.dispatchCommand", "message.dispatch"));
        assert_eq!(app.stored.draft("a"), "rsx");
        // After a moment to look at them, Enter sends.
        app.keyboard.typed_at -= PAUSE;
        draw(&mut app, vec![enter()]);
        assert!(wire.has_asked("orchestration.dispatchCommand", "message.dispatch"));
        assert_eq!(app.stored.draft("a"), "");
    }

    #[test]
    fn the_box_that_takes_the_keyboard_from_a_field_does_not_send_either() {
        let (mut app, mut wire) = window();
        app.open_palette();
        draw(&mut app, Vec::new());
        write(&mut app, "ca");
        (app.palette.open, app.composer.focus) = (false, true);
        draw(&mut app, Vec::new());
        write(&mut app, "rs");
        draw(&mut app, vec![enter()]);
        assert!(!wire.has_asked("orchestration.dispatchCommand", "message.dispatch"));
        assert_eq!(app.stored.draft("a"), "rs");
    }

    #[test]
    fn a_field_that_the_person_closed_holds_nothing_up() {
        for key in [Key::Escape, Key::Enter] {
            let (mut app, mut wire) = window();
            app.open_palette();
            draw(&mut app, Vec::new());
            // Nothing is found, so that Enter runs nothing.
            write(&mut app, "zzz");
            let modifiers = Modifiers::NONE;
            draw(&mut app, vec![Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }]);
            app.palette.open = false;
            app.composer.focus = true;
            draw(&mut app, Vec::new());
            draw(&mut app, Vec::new());
            write(&mut app, "go on");
            draw(&mut app, vec![enter()]);
            assert!(wire.has_asked("orchestration.dispatchCommand", "message.dispatch"), "{key:?}");
        }
    }
}
