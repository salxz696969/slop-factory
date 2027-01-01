//! Which text field has the keyboard, and what happens when it loses it without the person's doing. Words
//! that nobody takes go to the message box, where the next Enter would send them to the agent.

use crate::app::App;
use crate::theme;
use eframe::egui::containers::menu::MenuConfig;
use eframe::egui::response::Flags;
use eframe::egui::{
    Context, Event, FocusDirection, Id, Key, Modifiers, Order, Painter, PointerButton, Popup, PopupCloseBehavior, Rect,
    Response, TextEdit, Ui,
};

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
    /// The keys of this picture end the writing in such a field.
    pub leaves_field: bool,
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
    /// What had the keyboard before something came over the window, and whether it waits for it.
    below: Option<Id>,
    is_covered: bool,
    /// When Right Ctrl alone started being held, so a short hold peeks at shortcuts in place.
    ctrl_since: Option<f64>,
    ctrl_used: bool,
    reveals_keys: bool,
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

/// Up, Down and Enter for a list below a search field, which keeps the keyboard. To be asked before the field is
/// drawn. Moves the mark, and gives whether it moved and whether Enter was pressed.
pub fn list_keys(ui: &Ui, marked: &mut usize, count: usize) -> (bool, bool) {
    let (up, down, enter) = ui.input_mut(|input| {
        let mut taken = |key| input.consume_key(Modifiers::NONE, key);
        (taken(Key::ArrowUp), taken(Key::ArrowDown), taken(Key::Enter))
    });
    if up || down {
        // egui would go to another part of the window.
        ui.memory_mut(|memory| memory.move_focus(FocusDirection::None));
        *marked = (*marked + if down { 1 } else { count.max(1) - 1 }) % count.max(1);
    }
    (up || down, enter)
}

/// A line of a menu for the keyboard: egui goes from line to line with the arrows, and Enter is a click. Only one line
/// is lit, that of the mouse or that of the keyboard.
pub fn line(ui: &Ui, response: Response) -> Response {
    let closes = MenuConfig::find(ui).close_behavior == PopupCloseBehavior::CloseOnClick;
    if closes && response.has_focus() && response.clicked() && !response.clicked_by(PointerButton::Primary) {
        ui.close();
    }
    light(ui, response)
}

/// The same for a line that opens another menu, which goes on after a click.
pub fn light(ui: &Ui, mut response: Response) -> Response {
    let writes = |id: Id| TextEdit::load_state(ui.ctx(), id).is_some();
    if response.has_focus() {
        response.flags |= Flags::HOVERED;
        if response.gained_focus() {
            response.scroll_to_me(None);
        }
    } else if response.hovered() && ui.memory(|memory| memory.focused()).is_some_and(|other| !writes(other)) {
        if ui.input(|input| input.pointer.is_moving()) {
            ui.memory_mut(|memory| memory.stop_text_input());
        } else {
            response.flags -= Flags::HOVERED;
        }
    }
    response
}

/// The line that a typed letter goes to: the next one after the marked line that begins with it, or the first.
#[derive(Clone, Default)]
struct Letter {
    typed: String,
    first: Option<Id>,
    /// The marked line was drawn, so the next one with the letter is the one.
    passed: bool,
}

/// Before the lines of a menu listen to the keys. A letter goes to a line that begins with it.
pub fn letter_keys(ui: &Ui) {
    let id = Id::unique("letter for a menu");
    // Nothing came after the marked line, so the first one in the menu is it.
    if let Some(first) = ui.data_mut(|data| data.remove_temp::<Letter>(id)).and_then(|letter| letter.first) {
        ui.memory_mut(|memory| memory.request_focus(first));
    }
    let writes = ui.memory(|memory| memory.focused()).is_some_and(|id| TextEdit::load_state(ui.ctx(), id).is_some());
    if writes || !Popup::is_any_open(ui.ctx()) {
        return;
    }
    let typed = ui.input(|input| {
        input.events.iter().find_map(|event| match event {
            Event::Text(text) if !text.trim().is_empty() => Some(text.to_lowercase()),
            _ => None,
        })
    });
    if let Some(typed) = typed {
        let passed = ui.memory(|memory| memory.focused().is_none());
        ui.data_mut(|data| data.insert_temp(id, Letter { typed, first: None, passed }));
        ui.ctx().request_repaint();
    }
}

/// Tells a line of a menu what is written in it, so that a typed letter finds it.
pub fn named(ui: &Ui, line: &Response, words: &str) {
    crate::reader::name(line, words);
    let id = Id::unique("letter for a menu");
    let Some(mut letter) = ui.data(|data| data.get_temp::<Letter>(id)) else { return };
    let fits = words.to_lowercase().starts_with(&letter.typed);
    if line.has_focus() {
        letter.passed = true;
    } else if fits && letter.passed {
        line.request_focus();
        return ui.data_mut(|data| data.remove_temp::<Letter>(id)).map_or((), drop);
    }
    if fits {
        letter.first.get_or_insert(line.id);
    }
    ui.data_mut(|data| data.insert_temp(id, letter));
}

/// The button that Enter presses when a question opens, which is the one that changes nothing. Tab goes to the others.
pub fn begin_at(ui: &Ui, button: &Response) {
    let arrows = [Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight];
    if ui.input(|input| arrows.iter().any(|key| input.key_pressed(*key))) {
        // egui would go to something behind the question.
        ui.memory_mut(|memory| memory.move_focus(FocusDirection::None));
    }
    // With Tab the next button is about to get it.
    if ui.memory(|memory| memory.focused().is_none()) && !ui.input(|input| input.key_pressed(Key::Tab)) {
        button.request_focus();
    }
}

/// A line around the button that Enter presses.
pub fn ring(painter: &Painter, button: &Response, round: f32) {
    if button.has_focus() {
        theme::outline(
            painter,
            button.rect.expand(2.0),
            round + 2.0,
            if theme::pops(painter) { theme::primary() } else { theme::focus_line() },
        );
    }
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
    /// Whether something lies over the message box that takes the keys: a menu, a question or a dialog.
    pub fn is_covered(&self, ctx: &Context) -> bool {
        self.question.is_some()
            || self.rewind.is_some()
            || self.update.open
            || self.new_project.is_some()
            || self.welcome.is_some()
            || self.choosing
            || self.icon_picker.is_some()
            || self.sheet.is_some()
            || self.enlarged.is_some()
            || self.palette.open
            || self.file_picker.open
            || self.switcher.is_some()
            || self.idea.open
            || self.peek.is_editing()
            || Popup::is_any_open(ctx)
    }

    /// Whether a text field has the keyboard that is no message box.
    pub fn is_in_other_field(&self, ui: &Ui) -> bool {
        let ctx = ui.ctx();
        let is_field = |id: &Id| !self.is_any_message_box(ctx, *id) && TextEdit::load_state(ctx, *id).is_some();
        ui.memory(|memory| memory.focused()).is_some_and(|id| is_field(&id))
    }

    /// What is below a menu or a dialog has no keyboard meanwhile, so that Enter sends nothing behind it. It gets the
    /// keyboard back afterwards, unless something else has it then.
    pub fn cover_keyboard(&mut self, ui: &Ui) {
        let covered = self.is_covered(ui.ctx());
        let focused = ui.memory(|memory| memory.focused());
        // It was part of the menu or the dialog that just closed.
        let is_over = |field: Response| field.layer_id.order >= Order::Foreground;
        let was_covered = std::mem::replace(&mut self.keyboard.is_covered, covered);
        if covered {
            if focused.is_some() && focused == self.keyboard.below {
                ui.memory_mut(|memory| memory.stop_text_input());
            }
        } else if was_covered
            && focused.is_none_or(|id| ui.ctx().read_response(id).is_some_and(is_over))
            && let Some(below) = self.keyboard.below
        {
            self.box_takes_keyboard();
            ui.memory_mut(|memory| memory.request_focus(below));
        }
    }

    /// At the end of a picture: what has the keyboard while nothing lies over it.
    pub fn note_keyboard(&mut self, ui: &Ui) {
        if !self.keyboard.is_covered && !self.is_covered(ui.ctx()) {
            self.keyboard.below = ui.memory(|memory| memory.focused());
        }
    }

    /// Whether holding Right Ctrl alone is currently revealing shortcuts in place.
    pub fn reveals_keys(&self) -> bool {
        self.keyboard.reveals_keys
    }

    /// Before anything listens to the keys: gives the keyboard back to a field that lost it by itself.
    pub fn watch_keyboard(&mut self, ui: &Ui) {
        let (rctrl_only, any_rctrl, now, rctrl_action) = ui.input(|input| {
            let m = input.modifiers;
            let action = input.events.iter().any(|event| match event {
                Event::Key { key, pressed: true, .. } => *key != Key::ControlRight,
                Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut => true,
                Event::PointerButton { pressed: true, .. } | Event::MouseWheel { .. } => true,
                _ => false,
            });
            let page_ctrl = self.browser.page_ctrl.is_some();
            let rctrl = input.key_down(Key::ControlRight) && m.ctrl && input.focused;
            let only = rctrl && !m.alt && !m.shift && !input.key_down(Key::ControlLeft);
            (page_ctrl || only, page_ctrl || rctrl, input.time, action)
        });
        let blocked = self.switcher.is_some() || self.is_covered(ui.ctx());
        if !any_rctrl {
            self.keyboard.ctrl_since = None;
            self.keyboard.ctrl_used = false;
            self.keyboard.reveals_keys = false;
        } else if !rctrl_only || rctrl_action || blocked {
            self.keyboard.ctrl_used = true;
            self.keyboard.reveals_keys = false;
        } else if !self.keyboard.ctrl_used {
            let since = *self.keyboard.ctrl_since.get_or_insert(now);
            let reveal_at = since + 0.2;
            self.keyboard.reveals_keys = now >= reveal_at;
            if !self.keyboard.reveals_keys {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(reveal_at - now));
            }
        }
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
            self.to_box.holds = false;
            self.keyboard.stray = false;
        }
        self.keyboard.leaves_field = false;
        let focused = ui.memory(|memory| memory.focused());
        let ctx = ui.ctx();
        let is_field = |id: &Id| !self.is_any_message_box(ctx, *id) && TextEdit::load_state(ctx, *id).is_some();
        if let Some(field) = focused.filter(is_field) {
            self.keyboard.field_at = self.now;
            // A field that just closed still has it in the picture after that.
            let is_done = left || (left_before && self.composer.focus);
            self.keyboard.field = (!is_done).then_some(field);
            return;
        }
        self.keyboard.leaves_field = left && self.keyboard.field.is_some();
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

    /// The message box, or what else is below, gets the keyboard from the app. When that is not the person's doing, somebody may
    /// still be writing in another field.
    pub fn box_takes_keyboard(&mut self) {
        if self.keyboard.field.take().is_some() {
            self.keyboard.stray = true;
        }
    }

    /// The person asked for the box, so what is typed now is for nothing else.
    pub fn keyboard_is_meant_for_box(&mut self) {
        (self.keyboard.field, self.keyboard.stray, self.keyboard.field_at) = (None, false, 0);
        self.keyboard.below = Some(self.message_box());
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

    /// Whether a page took the keyboard by itself while the person writes, looks for words or asked for the box.
    pub fn page_disturbs(&self, ctx: &eframe::egui::Context) -> bool {
        let now = crate::clock::now();
        let writes = ctx.memory(|memory| memory.focused().is_some()) && now - self.keyboard.typed_at < WRITING;
        writes || self.to_box.holds || now - self.keyboard.searched_at < SEARCHING
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;
    use eframe::egui::{Modifiers, RawInput, pos2};
    use serde_json::json;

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

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }
    }

    const CTRL_SHIFT: Modifiers = Modifiers { ctrl: true, shift: true, alt: false, command: true, mac_cmd: false };

    fn press(app: &mut App, what: Key) {
        draw(app, vec![key(what, Modifiers::NONE)]);
        // egui moves the keyboard to the next line of a menu in the picture after the key.
        draw(app, Vec::new());
    }

    fn sent(wire: &mut fake::Wire) -> bool {
        wire.has_asked("orchestration.dispatchCommand", "message.dispatch")
            || wire.open.iter().any(|(_, tag, _)| *tag == "orchestration.launchThread")
    }

    #[test]
    fn the_list_of_models_takes_words_and_enter() {
        let (mut app, mut wire) = window();
        let model = |slug: &str, name: &str| json!({ "slug": slug, "name": name });
        app.config.providers = vec![json!({
            "instanceId": "i", "enabled": true, "driver": "codex", "displayName": "Codex",
            "models": [model("m", "GPT-6 Sol"), model("t", "GPT-6 Terra"), model("l", "GPT-6 Luna")],
        })];
        draw(&mut app, vec![key(Key::M, CTRL_SHIFT)]);
        write(&mut app, "luna");
        assert_eq!((app.composer.search.as_str(), app.stored.draft("a")), ("luna", ""));
        draw(&mut app, vec![enter()]);
        assert_eq!(app.chosen_model().model, "l");
        draw(&mut app, vec![key(Key::Escape, Modifiers::NONE)]);
        draw(&mut app, Vec::new());
        // The arrows begin at the model that is chosen.
        draw(&mut app, vec![key(Key::M, CTRL_SHIFT)]);
        assert_eq!(app.composer.search, "");
        press(&mut app, Key::ArrowUp);
        draw(&mut app, vec![enter()]);
        assert_eq!(app.chosen_model().model, "t");
        // Enter closed it. The keys open it, the same keys close it, and the message box has the keyboard again.
        assert!(!eframe::egui::Popup::is_any_open(&app.ctx));
        draw(&mut app, vec![key(Key::M, CTRL_SHIFT)]);
        draw(&mut app, Vec::new());
        assert!(eframe::egui::Popup::is_any_open(&app.ctx));
        draw(&mut app, vec![key(Key::M, CTRL_SHIFT)]);
        draw(&mut app, Vec::new());
        assert!(!eframe::egui::Popup::is_any_open(&app.ctx));
        write(&mut app, "words");
        assert_eq!(app.stored.draft("a"), "words");
        assert!(!sent(&mut wire));
    }

    #[test]
    fn effort_slider_uses_only_supported_levels_and_keeps_other_options() {
        let (mut app, mut wire) = window();
        app.config.providers = vec![json!({
            "instanceId": "i", "enabled": true, "driver": "codex", "models": [{
                "slug": "m", "name": "Model", "capabilities": { "optionDescriptors": [
                    { "id": "serviceTier", "type": "select", "options": [{"id":"fast","isDefault":true}] },
                    { "id": "reasoningEffort", "type": "select", "promptInjectedValues": ["prompt"],
                      "options": [{"id":"low","isDefault":true},{"id":"prompt"},{"id":"high"}] }
                ] }
            }]
        })];
        app.choose(crate::model::ModelSelection {
            instance_id: "i".into(),
            model: "m".into(),
            options: Some(json!([{"id":"serviceTier","value":"fast"}])),
        });
        app.composer.opens = Some("effort");
        draw(&mut app, Vec::new());
        draw(&mut app, Vec::new());
        assert!(Popup::is_any_open(&app.ctx));
        press(&mut app, Key::ArrowRight);
        assert_eq!(
            app.chosen_model().options,
            Some(json!([
                {"id":"serviceTier","value":"fast"}, {"id":"reasoningEffort","value":"high"}
            ]))
        );
        press(&mut app, Key::Home);
        assert_eq!(app.effort_name(&app.chosen_model()).as_deref(), Some("low"));
        press(&mut app, Key::Enter);
        assert!(!Popup::is_any_open(&app.ctx));
        assert!(!sent(&mut wire));
    }

    #[test]
    fn words_find_each_account_of_a_model() {
        let (mut app, _wire) = window();
        let provider = |id: &str, driver: &str, slug: &str| {
            json!({ "instanceId": id, "enabled": true, "driver": driver, "displayName": id,
                "models": [json!({ "slug": "m", "name": "First" }), json!({ "slug": slug, "name": "Second" })] })
        };
        app.config.providers =
            vec![provider("i", "codex", "t"), provider("j", "codex", "t"), provider("k", "claudeAgent", "u")];
        draw(&mut app, vec![key(Key::M, CTRL_SHIFT)]);
        write(&mut app, "second");
        draw(&mut app, vec![enter()]);
        let chosen = |app: &App| (app.chosen_model().instance_id, app.chosen_model().model);
        assert_eq!(chosen(&app), ("i".to_owned(), "t".to_owned()), "the account stays");
        // Each account of the model has its own line, the other one below it.
        draw(&mut app, Vec::new());
        draw(&mut app, vec![key(Key::M, CTRL_SHIFT)]);
        write(&mut app, "second");
        press(&mut app, Key::ArrowDown);
        draw(&mut app, vec![enter()]);
        assert_eq!(chosen(&app), ("j".to_owned(), "t".to_owned()));
        assert_eq!(app.stored.draft("a"), "");
    }

    fn with_branches() -> (App, fake::Wire) {
        let (mut app, mut wire) = window();
        app.show_draft();
        draw(&mut app, Vec::new());
        draw(&mut app, Vec::new());
        let (asked, _) = wire.asked("vcs.listRefs");
        let branch = |name: &str, on: bool| json!({ "name": name, "current": on, "isDefault": on });
        app.finish(asked, Ok(json!({ "refs": [branch("main", true), branch("cart", false), branch("cards", false)] })));
        write(&mut app, "words");
        (app, wire)
    }

    #[test]
    fn a_menu_that_a_key_opened_takes_the_arrows_and_enter() {
        let (mut app, mut wire) = with_branches();
        draw(&mut app, vec![key(Key::X, CTRL_SHIFT)]);
        press(&mut app, Key::ArrowDown);
        draw(&mut app, vec![enter()]);
        draw(&mut app, Vec::new());
        assert_eq!(app.composer.worktrees.get("new:p").map(String::as_str), Some("main"));
        assert!(!eframe::egui::Popup::is_any_open(&app.ctx));
        assert!(!sent(&mut wire));
        // The access, which stands there when it is not the full one, and the keyboard afterwards.
        app.change_mode("auto-accept-edits");
        draw(&mut app, Vec::new());
        draw(&mut app, vec![key(Key::A, CTRL_SHIFT)]);
        press(&mut app, Key::ArrowUp);
        draw(&mut app, vec![enter()]);
        draw(&mut app, Vec::new());
        assert_eq!(app.chosen_mode(), "approval-required");
        write(&mut app, "!");
        assert_eq!(app.stored.draft("new:p"), "words!");
        assert!(!sent(&mut wire));
    }

    #[test]
    fn a_letter_goes_to_the_next_line_that_begins_with_it() {
        let (mut app, _wire) = with_branches();
        app.change_mode("approval-required");
        draw(&mut app, Vec::new());
        draw(&mut app, vec![key(Key::A, CTRL_SHIFT)]);
        for (letter, mode) in [("a", "auto-accept-edits"), ("a", "auto"), ("s", "approval-required")] {
            draw(&mut app, vec![Event::Text(letter.into())]);
            draw(&mut app, Vec::new());
            draw(&mut app, vec![enter()]);
            draw(&mut app, Vec::new());
            assert_eq!(app.chosen_mode(), mode);
            draw(&mut app, vec![key(Key::A, CTRL_SHIFT)]);
        }
        assert_eq!(app.stored.draft("new:p"), "words");
    }

    #[test]
    fn the_list_of_branches_takes_words_arrows_and_enter() {
        let (mut app, mut wire) = with_branches();
        app.composer.worktrees.insert("new:p".into(), "main".into());
        draw(&mut app, vec![key(Key::G, CTRL_SHIFT)]);
        write(&mut app, "ca");
        press(&mut app, Key::ArrowDown);
        draw(&mut app, vec![enter()]);
        draw(&mut app, Vec::new());
        assert_eq!(app.composer.worktrees.get("new:p").map(String::as_str), Some("cards"));
        assert_eq!(app.stored.draft("new:p"), "words");
        assert!(!sent(&mut wire));
    }

    #[test]
    fn queue_keys_target_the_first_message_to_send_and_the_last_to_edit_or_cancel() {
        let (mut app, mut wire) = window();
        for (id, ordinal) in [("first", 1), ("last", 2)] {
            let run = json!({ "id": id, "status": "queued", "userMessageId": id, "ordinal": ordinal });
            app.conversation.runs.insert(id.into(), serde_json::from_value(run).unwrap());
            app.conversation.messages.insert(id.into(), id.into());
        }
        draw(&mut app, vec![key(Key::ArrowUp, Modifiers::ALT)]);
        assert_eq!(app.stored.draft("a"), "last");
        assert_eq!(app.stored.editing["a"].run, "last");
        assert!(app.why_not("thread.editQueuedMessage").is_some());
        press(&mut app, Key::Escape);
        assert_eq!(app.stored.draft("a"), "");
        assert!(app.why_not("thread.editQueuedMessage").is_none());
        draw(&mut app, vec![key(Key::Backspace, CTRL_SHIFT)]);
        let (_, cancel) = wire.command();
        assert_eq!(cancel["type"], "queued-run.cancel");
        assert_eq!(cancel["runId"], "last");
        draw(&mut app, vec![key(Key::Enter, CTRL_SHIFT)]);
        let (_, send) = wire.command();
        assert_eq!(send["type"], "queued-run.start");
        assert_eq!(send["runId"], "first");
        assert!(!sent(&mut wire));
    }

    #[test]
    fn approval_shortcuts_answer_only_the_pending_request() {
        for (letter, decision) in [(Key::Y, "accept"), (Key::D, "decline")] {
            let (mut app, mut wire) = window();
            let request = json!({ "id": "q", "kind": "approval", "status": "pending" });
            app.conversation.requests.push(serde_json::from_value(request).unwrap());
            draw(&mut app, vec![key(letter, Modifiers::ALT)]);
            let (_, answer) = wire.command();
            assert_eq!(answer["type"], "runtime-request.respond");
            assert_eq!(answer["requestId"], "q");
            assert_eq!(answer["decision"], decision);
            assert!(!sent(&mut wire));
        }
    }

    #[test]
    fn the_files_list_can_refresh_but_has_no_document_to_wrap_or_tree_to_hide() {
        let (mut app, _wire) = window();
        app.open_view(crate::viewers::View::Files);
        assert!(app.why_not("file.refresh").is_none());
        for command in ["file.toggleWrap", "file.toggleTree"] {
            assert!(app.why_not(command).is_some());
        }
    }

    #[test]
    fn copy_shortcuts_distinguish_the_thread_link_folder_and_file() {
        let (mut app, mut wire) = window();
        app.open_view(crate::viewers::View::File("test.txt".into()));
        let (request, _) = wire.asked("projects.readFile");
        app.finish(request, Ok(json!({ "contents": "sample text" })));
        let alt_shift = Modifiers::ALT | Modifiers::SHIFT;
        for (letter, held, expected) in [
            (Key::C, CTRL_SHIFT, app.thread_link("a")),
            (Key::C, alt_shift, "/p".into()),
            (Key::Y, alt_shift, "sample text".into()),
        ] {
            let input = RawInput { events: vec![key(letter, held)], ..RawInput::default() };
            let mut output = app.ctx.clone().run_ui(input, |ui| app.window(ui));
            output.textures_delta.clear();
            let copied = output.platform_output.commands.iter().find_map(|command| match command {
                eframe::egui::OutputCommand::CopyText(text) => Some(text),
                _ => None,
            });
            assert_eq!(copied, Some(&expected));
        }
    }

    #[test]
    fn escape_closes_only_the_menu() {
        let (mut app, wire) = window();
        let run = json!({ "id": "r", "status": "running", "ordinal": 1 });
        let projection = json!({ "thread": { "id": "a", "projectId": "p", "lineage": {} }, "runs": [run] });
        let snapshot = json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": projection });
        let _ = app.conversation.apply(snapshot);
        assert!(app.ui_busy());
        draw(&mut app, vec![key(Key::M, CTRL_SHIFT)]);
        draw(&mut app, Vec::new());
        press(&mut app, Key::Escape);
        assert!(!eframe::egui::Popup::is_any_open(&app.ctx));
        assert!(wire.open.iter().all(|(_, _, payload)| payload["type"] != "thread.stop"), "{:?}", wire.open);
        write(&mut app, "x");
        assert_eq!(app.stored.draft("a"), "x");
    }

    #[test]
    fn escape_in_a_field_stops_no_reply() {
        let (mut app, mut wire) = window();
        let run = json!({ "id": "r", "status": "running", "ordinal": 1 });
        let projection = json!({ "thread": { "id": "a", "projectId": "p", "lineage": {} }, "runs": [run] });
        let _ = app.conversation.apply(json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": projection }));
        app.open_find();
        draw(&mut app, Vec::new());
        write(&mut app, "ca");
        press(&mut app, Key::Escape);
        assert!(app.find.is_none());
        assert!(!wire.has_asked("orchestration.dispatchCommand", "thread.stop"));
        press(&mut app, Key::Escape);
        assert!(!wire.has_asked("orchestration.dispatchCommand", "thread.stop"));
        draw(&mut app, vec![key(Key::Period, Modifiers::CTRL)]);
        assert!(wire.has_asked("orchestration.dispatchCommand", "thread.stop"));
    }

    #[test]
    fn escape_in_enlarged_picture_closes_it_without_stopping_reply() {
        let (mut app, mut wire) = window();
        let run = json!({ "id": "r", "status": "running", "ordinal": 1 });
        let projection = json!({ "thread": { "id": "a", "projectId": "p", "lineage": {} }, "runs": [run] });
        let _ = app.conversation.apply(json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": projection }));
        assert!(app.ui_busy());
        app.enlarged = Some(("attachment:one".into(), false));
        draw(&mut app, Vec::new());
        press(&mut app, Key::Escape);
        assert!(app.enlarged.is_none());
        assert!(!wire.has_asked("orchestration.dispatchCommand", "thread.stop"));
        press(&mut app, Key::Escape);
        assert!(!wire.has_asked("orchestration.dispatchCommand", "thread.stop"));
    }

    #[test]
    fn holding_right_ctrl_alone_reveals_keys_and_left_ctrl_does_not() {
        let (mut app, _wire) = window();
        let draw_at = |app: &mut App, time: f64, modifiers: Modifiers, mut events: Vec<Event>| {
            events.insert(0, Event::ModifiersChanged(modifiers));
            let input = eframe::egui::RawInput {
                screen_rect: Some(Rect::from_min_size(eframe::egui::pos2(0.0, 0.0), eframe::egui::vec2(1200.0, 800.0))),
                time: Some(time),
                focused: true,
                events,
                ..Default::default()
            };
            app.ctx.clone().run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        };
        // Holding Left Ctrl never reveals shortcuts.
        draw_at(&mut app, 1.0, Modifiers::CTRL, vec![key(Key::ControlLeft, Modifiers::CTRL)]);
        draw_at(&mut app, 1.5, Modifiers::CTRL, Vec::new());
        assert!(!app.reveals_keys());
        let release_left = Event::Key {
            key: Key::ControlLeft,
            physical_key: Some(Key::ControlLeft),
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        draw_at(&mut app, 1.7, Modifiers::NONE, vec![release_left]);
        // Holding Right Ctrl alone reveals shortcuts after 0.2s.
        draw_at(&mut app, 2.0, Modifiers::CTRL, vec![key(Key::ControlRight, Modifiers::CTRL)]);
        assert!(!app.reveals_keys());
        draw_at(&mut app, 2.199, Modifiers::CTRL, Vec::new());
        assert!(!app.reveals_keys());
        draw_at(&mut app, 2.2, Modifiers::CTRL, Vec::new());
        assert!(app.reveals_keys());
        draw_at(&mut app, 2.7, Modifiers::CTRL, vec![key(Key::Tab, Modifiers::CTRL)]);
        assert!(!app.reveals_keys());
        draw_at(&mut app, 2.8, Modifiers::NONE, Vec::new());
        assert!(!app.reveals_keys());
    }

    #[test]
    fn enter_at_a_question_neither_deletes_nor_sends() {
        let (mut app, mut wire) = window();
        write(&mut app, "words");
        app.question = Some(crate::actions::Question::DeleteThread { id: "b".into(), title: "b".into() });
        draw(&mut app, Vec::new());
        draw(&mut app, vec![enter()]);
        assert!(app.question.is_none());
        assert!(!wire.has_asked("orchestration.dispatchCommand", "thread.delete"));
        assert_eq!(app.stored.draft("a"), "words");
        assert!(!sent(&mut wire));
        draw(&mut app, Vec::new());
        write(&mut app, "!");
        assert_eq!(app.stored.draft("a"), "words!");
        // With Tab the other button.
        app.question = Some(crate::actions::Question::DeleteThread { id: "b".into(), title: "b".into() });
        draw(&mut app, Vec::new());
        press(&mut app, Key::Tab);
        draw(&mut app, vec![enter()]);
        assert!(wire.has_asked("orchestration.dispatchCommand", "thread.delete"));
        assert!(!sent(&mut wire));
    }

    #[test]
    fn escape_in_the_message_box_does_not_end_the_writing() {
        let (mut app, _wire) = window();
        write(&mut app, "word");
        press(&mut app, Key::Escape);
        press(&mut app, Key::Backspace);
        write(&mut app, "k");
        assert_eq!(app.stored.draft("a"), "work");
    }

    #[test]
    fn undoing_brings_no_words_of_another_thread() {
        let (mut app, mut wire) = window();
        write(&mut app, "hello there");
        // Steps to undo are kept once the words rest for a moment.
        app.stored.set_draft("a", String::new());
        draw(&mut app, Vec::new());
        app.show_thread("b");
        draw(&mut app, Vec::new());
        app.settle_open();
        draw(&mut app, vec![key(Key::Z, Modifiers::COMMAND | Modifiers::CTRL)]);
        assert_eq!((app.stored.draft("a"), app.stored.draft("b")), ("", ""));
        assert!(wire.has_asked("orchestration.dispatchCommand", "thread.unsettle"));
        draw(&mut app, vec![key(Key::Z, Modifiers::COMMAND | Modifiers::CTRL)]);
        assert_eq!(app.stored.draft("b"), "");
    }

    #[test]
    fn the_arrows_go_into_a_menu_beside_a_menu() {
        let (mut app, _wire) = window();
        app.shell.threads.get_mut("a").unwrap().title = "A thread with a long title".into();
        draw(&mut app, Vec::new());
        let at = pos2(500.0, 16.0);
        let click = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        draw(&mut app, vec![Event::PointerMoved(at)]);
        draw(&mut app, vec![click(true)]);
        draw(&mut app, vec![click(false)]);
        draw(&mut app, Vec::new());
        assert!(Popup::is_any_open(&app.ctx));
        // Up from nothing is the last line, "Delete", and above it is "Copy other".
        press(&mut app, Key::ArrowUp);
        press(&mut app, Key::ArrowUp);
        press(&mut app, Key::ArrowRight);
        draw(&mut app, Vec::new());
        assert!(Popup::is_any_open(&app.ctx));
        let ctx = app.ctx.clone();
        let copied = std::cell::RefCell::new(None);
        for event in [enter(), Event::PointerGone] {
            let screen_rect = Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(1400.0, 900.0)));
            let input = RawInput { screen_rect, events: vec![event], ..RawInput::default() };
            let mut output = ctx.run_ui(input, |ui| {
                app.window(ui);
                ui.output(|output| {
                    for command in &output.commands {
                        if let eframe::egui::OutputCommand::CopyText(text) = command {
                            *copied.borrow_mut() = Some(text.clone());
                        }
                    }
                });
            });
            output.textures_delta.clear();
        }
        assert_eq!(copied.into_inner().as_deref(), Some("a"));
        assert!(!Popup::is_any_open(&app.ctx));
    }

    /// A click on something in the window, by its place in a window of 1400 x 900.
    fn click(app: &mut App, x: f32, y: f32, button: PointerButton) {
        let pos = pos2(x, y);
        let press = |pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
        draw(app, vec![Event::PointerMoved(pos)]);
        draw(app, vec![press(true)]);
        draw(app, vec![press(false)]);
        draw(app, Vec::new());
    }

    #[test]
    fn nothing_that_is_open_lets_words_or_enter_through_to_the_agent() {
        type Open = fn(&mut App);
        let popups: [(&str, Open); 5] = [
            ("title", |app| click(app, 500.0, 16.0, PointerButton::Primary)),
            ("tab", |app| click(app, 40.0, crate::rail::TOP + 85.0, PointerButton::Secondary)),
            ("model", |app| draw(app, vec![key(Key::M, CTRL_SHIFT)])),
            ("access", |app| draw(app, vec![key(Key::A, CTRL_SHIFT)])),
            ("thread", |app| click(app, 200.0, crate::sidebar::first_thread_y(), PointerButton::Secondary)),
        ];
        let others: [(&str, Open); 16] = [
            ("new account", |app| {
                app.open_sheet(crate::pages::Sheet::Settings);
                app.open_new_account();
            }),
            ("question", |app| app.question = Some(crate::actions::Question::DeleteLog)),
            ("project", |app| app.open_add_project()),
            ("icon", |app| app.open_icon_picker("p")),
            ("settings", |app| app.open_sheet(crate::pages::Sheet::Settings)),
            ("usage", |app| app.open_sheet(crate::pages::Sheet::Usage)),
            ("activity", |app| app.open_sheet(crate::pages::Sheet::Activity)),
            ("updates", |app| app.open_sheet(crate::pages::Sheet::Upstream)),
            ("commands", |app| app.open_palette()),
            ("contents", |app| app.open_contents(false)),
            ("files", |app| app.open_file_picker()),
            ("idea", |app| app.open_idea_box()),
            ("picture", |app| app.enlarged = Some(("x".into(), false))),
            ("find", |app| app.open_find()),
            ("search", |app| app.open_search()),
            ("name", |app| app.rename_open()),
        ];
        for (name, open) in popups.into_iter().chain(others) {
            let (mut app, mut wire) = window();
            for thread in app.shell.threads.values_mut() {
                (thread.latest_run_id, thread.title) = (Some("r".into()), "A thread with a long title".into());
            }
            draw(&mut app, Vec::new());
            write(&mut app, "words");
            open(&mut app);
            draw(&mut app, Vec::new());
            let popup = popups.iter().any(|(known, _)| *known == name);
            assert_eq!(Popup::is_any_open(&app.ctx), popup, "{name}");
            // Words that nothing has, so that Enter chooses nothing either.
            write(&mut app, "qzx");
            press(&mut app, Key::Enter);
            assert_eq!(app.stored.draft("a"), "words", "{name}");
            assert!(!sent(&mut wire), "{name}");
        }
    }
}
