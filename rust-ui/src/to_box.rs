//! One key that always puts the keyboard into the message box of the main chat, wherever the person is in the window.
//! What is typed after the key waits until the box has the keyboard, and then arrives there in order.

use crate::app::App;
use crate::log::Area;
use crate::webview;
use eframe::egui::text::CCursorRange;
use eframe::egui::{Context, Event, FocusDirection, InputState, Key, Popup, TextEdit, Ui};

pub const COMMAND: &str = "chat.focus";

/// In so many pictures the box must have got the keyboard. Usually it needs two.
const TRIES: u8 = 30;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Step {
    #[default]
    Rest,
    /// What was typed before the key goes where the keyboard was.
    Before,
    /// The field that had the keyboard sees that it lost it, and keeps or saves what is in it.
    Leave,
    /// What lies over the box closes, and the box gets the keyboard.
    Go(u8),
}

#[derive(Default)]
pub struct ToBox {
    step: Step,
    /// What was typed after the key.
    late: Vec<Event>,
    /// The draft and what was marked in it when the box had the keyboard last.
    marked: Option<(String, String, CCursorRange)>,
    /// No page and no side chat that opens takes the keyboard by itself, until the person goes elsewhere.
    pub holds: bool,
}

fn is_typed(event: &Event) -> bool {
    matches!(event, Event::Key { .. } | Event::Text(_) | Event::Paste(_) | Event::Ime(_) | Event::Copy | Event::Cut)
}

fn is_enter(event: &Event) -> bool {
    matches!(event, Event::Key { key: Key::Enter, pressed: true, .. })
}

fn take_typed(input: &mut InputState, from: usize) -> Vec<Event> {
    let from = from.min(input.events.len());
    let (typed, others) = input.events.split_off(from).into_iter().partition(is_typed);
    input.events.extend::<Vec<_>>(others);
    typed
}

impl App {
    /// A question that needs a yes or a no stays, and the key does nothing until it is answered.
    fn is_asked(&self) -> bool {
        let asks = |app: &App| app.question.is_some() || app.rewind.is_some();
        asks(self) || self.sides.values().any(|side| asks(side))
    }

    fn is_in_box(&self, ui: &Ui) -> bool {
        ui.memory(|memory| memory.has_focus(self.message_box()))
            && !self.is_covered(ui.ctx())
            && !self.browser.has_keyboard()
            && !self.is_box_hidden()
            && !self.is_box_under_float()
    }

    fn is_box_hidden(&self) -> bool {
        self.choosing || self.views_cover_chat()
    }

    fn is_box_under_float(&self) -> bool {
        self.float.place.zip(self.composer.place).is_some_and(|(panel, frame)| panel.intersects(frame))
    }

    /// Before anything else listens to the keys: looks for the key, and goes on with what it began.
    pub fn box_key_pressed(&mut self, ui: &Ui) {
        self.go_on_to_box(ui);
        // More than one can be in a picture, when a key is held.
        while let Some((place, keys)) = self.find_box_key(ui) {
            // Some systems send the letter of the key beside it. After one out of a page the letters are the person's.
            let has_letter = !self.key_came_from_page();
            let typed_before = ui.input_mut(|input| {
                input.events.remove(place);
                if has_letter && matches!(input.events.get(place), Some(Event::Text(_))) {
                    input.events.remove(place);
                }
                input.events[..place].iter().any(is_typed)
            });
            if self.is_asked() {
                continue;
            }
            if self.is_in_box(ui) {
                self.to_box.holds = true;
                continue;
            }
            self.log_command(COMMAND, Some(&keys));
            self.to_box.late = ui.input_mut(|input| take_typed(input, place));
            self.go_to_box(ui.ctx());
            match typed_before {
                true => self.to_box.step = Step::Before,
                false => self.leave_for_box(ui.ctx()),
            }
            return;
        }
    }

    /// The place of the key among what happened, and how it is called.
    fn find_box_key(&self, ui: &Ui) -> Option<(usize, String)> {
        if self.writes_shortcut() {
            return None;
        }
        let pressed: Vec<_> = ui.input(|input| {
            let keys = input.events.iter().enumerate().filter_map(|(place, event)| match event {
                Event::Key { key, physical_key, pressed: true, modifiers, .. } => {
                    Some((place, *key, *physical_key, *modifiers))
                }
                _ => None,
            });
            keys.collect()
        });
        let is = |name: &str| self.holds_now(ui, name, false);
        pressed.into_iter().find_map(|(place, key, physical, modifiers)| {
            Some((place, self.shortcuts.keys_for(COMMAND, key, physical, modifiers, &is)?))
        })
    }

    /// The way to the box begins, by its key or by its name in the command palette.
    pub fn go_to_box(&mut self, ctx: &Context) {
        if self.is_asked() {
            return;
        }
        (self.to_box.step, self.to_box.holds) = (Step::Leave, true);
        self.take_keyboard_for_box();
        ctx.request_repaint();
    }

    fn take_keyboard_for_box(&self) {
        if let Some(window) = self.browser.window() {
            webview::keep_keyboard(window);
        }
    }

    fn leave_for_box(&mut self, ctx: &Context) {
        self.leave_field();
        let other = ctx.memory(|memory| memory.focused()).is_some_and(|id| id != self.message_box());
        if other {
            ctx.memory_mut(|memory| memory.stop_text_input());
        }
        // Tab and the arrows were for the box, and egui heard them already.
        ctx.memory_mut(|memory| memory.move_focus(FocusDirection::None));
        self.to_box.step = Step::Go(TRIES);
        // A field that had the keyboard is drawn once more before anything closes.
        if !other && !self.is_covered(ctx) {
            self.open_way_to_box(ctx);
        }
        ctx.request_repaint();
    }

    fn go_on_to_box(&mut self, ui: &Ui) {
        if self.to_box.step == Step::Rest && self.to_box.late.is_empty() {
            return;
        }
        let typed = ui.input_mut(|input| take_typed(input, 0));
        self.to_box.late.extend(typed);
        if self.to_box.step != Step::Rest && self.is_asked() {
            return self.give_up_box();
        }
        match self.to_box.step {
            Step::Before | Step::Leave => self.leave_for_box(ui.ctx()),
            Step::Go(_) if self.is_in_box(ui) => {
                self.to_box.step = Step::Rest;
                self.keyboard_is_meant_for_box();
                self.select_again(ui.ctx());
            }
            Step::Go(0) => self.give_up_box(),
            Step::Go(tries) => {
                self.to_box.step = Step::Go(tries - 1);
                self.open_way_to_box(ui.ctx());
                ui.ctx().request_repaint();
            }
            Step::Rest => {}
        }
        if self.to_box.step == Step::Rest && !self.to_box.late.is_empty() {
            // Enter sends what is there then, so what comes after it waits for the next picture.
            let late = &mut self.to_box.late;
            let end = late.iter().position(is_enter).map_or(late.len(), |place| place + 1);
            let now: Vec<Event> = late.drain(..end).collect();
            ui.input_mut(|input| drop(input.events.splice(0..0, now)));
            if !self.to_box.late.is_empty() {
                ui.ctx().request_repaint();
            }
        }
    }

    /// To be called while the box has the keyboard, with what is marked in it.
    pub fn note_selection(&mut self, key: String, text: &str, marked: Option<CCursorRange>) {
        self.to_box.marked = marked.filter(|marked| !marked.is_empty()).map(|marked| (key, text.to_owned(), marked));
    }

    /// egui forgets what is marked in a field that loses the keyboard.
    fn select_again(&mut self, ctx: &Context) {
        let key = self.box_key();
        let Some((of, text, marked)) = self.to_box.marked.take() else { return };
        let id = self.message_box();
        if of == key
            && self.stored.draft(&key) == text
            && let Some(mut state) = TextEdit::load_state(ctx, id)
        {
            state.cursor.set_char_range(Some(marked));
            state.store(ctx, id);
        }
    }

    /// The box cannot have the keyboard. The words go into it all the same, and nothing is sent or answered.
    fn give_up_box(&mut self) {
        self.to_box.step = Step::Rest;
        let mut held = false;
        let words = |event: Event| match event {
            Event::Key { modifiers, .. } => {
                held = modifiers.ctrl || modifiers.alt;
                None
            }
            Event::Text(text) if !held => Some(text),
            Event::Paste(text) => Some(text),
            _ => None,
        };
        let words: String = std::mem::take(&mut self.to_box.late).into_iter().filter_map(words).collect();
        if !words.is_empty() {
            let key = self.box_key();
            let text = format!("{}{words}", self.stored.draft(&key));
            self.stored.set_draft(&key, text);
        }
    }

    /// Closes what lies over the box, as Escape would, and takes back what was about to get the keyboard.
    fn open_way_to_box(&mut self, ctx: &Context) {
        (self.palette.open, self.palette.contents, self.idea.open, self.update.open) = (false, None, false, false);
        self.file_picker = Default::default();
        (self.sheet, self.new_account, self.new_project) = (None, None, None);
        (self.icon_picker, self.enlarged, self.switcher, self.renaming) = (None, None, None, None);
        if self.is_box_under_float() {
            self.put_float_aside(ctx);
        }
        self.choosing = false;
        self.leave_list();
        self.uncover_chat();
        Popup::close_all(ctx);
        (self.composer.show_models, self.composer.opens) = (false, None);
        for side in self.sides.values_mut() {
            (side.enlarged, side.composer.show_models, side.composer.opens) = (None, false, None);
            side.composer.focus = false;
        }
        (self.terminals.focus, self.viewers.find_file) = (false, false);
        self.browser.keep_out();
        self.area = Area::Chat;
        self.composer.focus = true;
        self.take_keyboard_for_box();
    }
}

// The pages of these tests are those of the stand-in, which takes the place of WebView2 elsewhere.
#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;
    use crate::actions::{Question, Renaming};
    use crate::app::fake::{self, Wire};
    use crate::pages::Sheet;
    use crate::viewers::View;
    use crate::webview::{self, Chord, Event as PageEvent, PageId, gets_keys, press, say};
    use eframe::egui::{Modifiers, RawInput, Rect, pos2, text::CCursor, vec2};
    use serde_json::json;

    thread_local! {
        static SIZE: std::cell::Cell<eframe::egui::Vec2> = const { std::cell::Cell::new(vec2(1400.0, 900.0)) };
    }

    fn draw(app: &mut App, events: Vec<Event>) {
        let ctx = app.ctx.clone();
        let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), SIZE.get()));
        ctx.run_ui(RawInput { screen_rect, events, ..RawInput::default() }, |ui| app.window(ui)).textures_delta.clear();
        app.browser.window.store(1, std::sync::atomic::Ordering::Relaxed);
    }

    fn rest(app: &mut App) {
        (0..6).for_each(|_| draw(app, Vec::new()));
    }

    fn window() -> (App, Wire) {
        webview::pretend();
        let (mut app, wire) = fake::window();
        crate::theme::install(&app.ctx);
        app.shell.threads.values_mut().for_each(|thread| thread.latest_run_id = Some("r".into()));
        rest(&mut app);
        (app, wire)
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }
    }

    fn text(text: &str) -> Vec<Event> {
        text.chars().map(|sign| Event::Text(sign.into())).collect()
    }

    /// The key as Windows sends it, with its letter, and what was typed before the next picture.
    fn alt_c(after: &str) -> Vec<Event> {
        let mut events = vec![key(Key::C, Modifiers::ALT), Event::Text("c".into())];
        events.extend(text(after));
        events
    }

    fn draft(app: &App) -> &str {
        app.stored.draft(&app.box_key())
    }

    fn sent(wire: &mut Wire) -> bool {
        wire.has_asked("orchestration.dispatchCommand", "message.dispatch")
    }

    type Look = fn(&App) -> String;
    type Place = (&'static str, fn(&mut App), Look);

    /// Every place in which the person can be, and what they wrote there, which must still be there afterwards.
    fn places() -> Vec<Place> {
        fn nothing(_: &App) -> String {
            "xy".into()
        }
        fn side(app: &mut App) {
            app.open_view(View::Side("b".into()));
            draw(app, Vec::new());
            app.sides.get_mut("b").unwrap().page = crate::app::Page::Main;
        }
        fn settings(app: &mut App) {
            app.open_sheet(Sheet::Settings);
        }
        vec![
            ("nowhere", |app| app.ctx.memory_mut(|memory| memory.stop_text_input()), nothing),
            ("address", |app| drop(app.open_page_tab("", "default")), nothing),
            (
                "words in a page",
                |app| {
                    app.open_page_tab("https://example.com/", "default");
                    rest(app);
                    assert!(app.page_command("preview.find"));
                },
                |app| app.browser.find.as_ref().unwrap().text.clone(),
            ),
            ("side chat", side, |app| app.sides["b"].stored.draft("b").to_owned()),
            (
                "search",
                |app| {
                    app.show_list();
                    app.open_search();
                },
                |app| app.search.text.clone(),
            ),
            ("find", |app| app.open_find(), |app| app.find.as_ref().unwrap().text.clone()),
            ("palette", |app| app.open_palette(), nothing),
            ("words in files", |app| app.open_contents(false), nothing),
            ("a file by its name", |app| app.open_file_picker(), nothing),
            ("idea", |app| app.open_idea_box(), |app| app.idea.text.clone()),
            ("new project", |app| app.open_add_project(), nothing),
            ("models", |app| app.composer.show_models = true, nothing),
            ("settings", settings, nothing),
            ("usage", |app| app.open_sheet(Sheet::Usage), nothing),
            ("activity", |app| app.open_sheet(Sheet::Activity), nothing),
            (
                "files",
                |app| {
                    app.open_view(View::Files);
                    app.viewers.find_file = true;
                },
                |app| app.viewers.search.clone(),
            ),
            (
                "a maximized panel",
                |app| {
                    app.open_view(View::Files);
                    app.viewers.full = true;
                },
                nothing,
            ),
            ("a new tab", |app| app.choosing = true, nothing),
        ]
    }

    #[test]
    fn from_every_place_the_words_arrive_in_the_box() {
        arrives_from_every_place();
    }

    #[test]
    fn the_same_in_the_smallest_window() {
        SIZE.set(crate::zoom::SMALLEST);
        arrives_from_every_place();
    }

    fn arrives_from_every_place() {
        for (name, open, look) in places() {
            let (mut app, mut wire) = window();
            app.stored.set_draft("a", "one two".into());
            rest(&mut app);
            open(&mut app);
            rest(&mut app);
            text("xy").into_iter().for_each(|sign| draw(&mut app, vec![sign]));
            let before = draft(&app).to_owned();
            let written = look(&app);
            draw(&mut app, alt_c("hi"));
            draw(&mut app, text(" there"));
            rest(&mut app);
            assert_eq!(draft(&app), format!("{before}hi there"), "{name}");
            assert_eq!((look(&app), written.as_str()), (written.clone(), "xy"), "{name}: what was written there");
            assert!(!app.is_covered(&app.ctx) && !app.is_box_hidden(), "{name}: the box is seen");
            assert!(!sent(&mut wire), "{name}: nothing is sent");
            assert!(app.area == Area::Chat, "{name}");
        }
    }

    #[test]
    fn views_and_terminals_stay_open() {
        let (mut app, _wire) = window();
        app.open_view(View::Files);
        app.viewers.full = true;
        app.terminals.shown = true;
        app.area = Area::Terminal;
        rest(&mut app);
        draw(&mut app, alt_c("ok"));
        rest(&mut app);
        assert!(app.viewers.shown() && !app.viewers.full && app.terminals.shown);
        assert_eq!(draft(&app), "ok");
    }

    #[test]
    fn a_program_in_a_terminal_hears_nothing_of_the_key() {
        let (mut app, mut wire) = window();
        app.toggle_terminals();
        let (id, _) = wire.asked("terminal.open");
        app.finish(id, Ok(json!(null)));
        // A program that fills the screen, wants the mouse and takes every key.
        let modes = "\x1b[?1049h\x1b[?1h\x1b[?1003h\x1b[?2004h";
        app.hear_terminal("a", "term-1", &[json!({ "type": "output", "data": modes })]);
        rest(&mut app);
        draw(&mut app, text("x"));
        assert!(app.terminals.has_keyboard && wire.asked("terminal.write").1["data"] == "x");
        draw(&mut app, alt_c("words"));
        rest(&mut app);
        assert!(wire.open.iter().all(|(_, tag, _)| *tag != "terminal.write"));
        assert!(app.terminals.shown && !app.terminals.has_keyboard);
        assert_eq!(draft(&app), "words");
    }

    #[test]
    fn a_file_that_is_being_changed_stays_as_it_is() {
        let (mut app, _wire) = window();
        app.stored.tree_hidden = true;
        app.open_view(View::File("a.rs".into()));
        app.refresh_edit("a.rs", Some("let a = 1;\n"));
        rest(&mut app);
        let at = pos2(1200.0, 300.0);
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: eframe::egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        draw(&mut app, vec![Event::PointerMoved(at), press(true)]);
        draw(&mut app, vec![press(false)]);
        draw(&mut app, text("xy"));
        let place = crate::edit::place_of("/p", "a.rs");
        assert!(app.edits[&place].text.contains("xy"), "the person writes in the file");
        let written = app.edits[&place].text.clone();
        draw(&mut app, alt_c("words"));
        rest(&mut app);
        assert_eq!((draft(&app), app.edits[&place].text.as_str()), ("words", written.as_str()));
    }

    #[test]
    fn a_comment_on_a_line_stays_begun() {
        let (mut app, _wire) = window();
        app.open_view(View::Changes);
        rest(&mut app);
        let patch = "diff --git a/x.rs b/x.rs\n--- a/x.rs\n+++ b/x.rs\n@@ -1,2 +1,2 @@\n fn main() {\n-    a\n+    b\n";
        app.viewers.changes = Some(Ok(crate::diff::read(patch)));
        app.viewers.open_changes.insert("x.rs".into());
        let file = crate::diff::read(patch).remove(0);
        app.viewers.comment = Some(crate::review::Draft::new("x.rs", 2, &file.lines[2]));
        rest(&mut app);
        draw(&mut app, text("why"));
        let comment = |app: &App| app.viewers.comment.as_ref().map(crate::review::Draft::is_begun);
        assert_eq!((comment(&app), draft(&app)), (Some(true), ""));
        draw(&mut app, alt_c("words"));
        rest(&mut app);
        assert_eq!((comment(&app), draft(&app)), (Some(true), "words"));
        assert_eq!(app.viewers.comment.take().unwrap().text(), "why");
    }

    #[test]
    fn a_setting_that_was_being_typed_is_saved() {
        let (mut app, mut wire) = window();
        let provider = json!({ "instanceId": "codex", "driver": "codex", "enabled": true, "installed": true });
        app.config.providers = vec![provider];
        app.pages.account = Some("codex".into());
        app.open_sheet(Sheet::Settings);
        rest(&mut app);
        // The first field of the account, wherever it stands.
        for _ in 0..40 {
            draw(&mut app, vec![key(Key::Tab, Modifiers::NONE)]);
            draw(&mut app, Vec::new());
            let id = app.ctx.memory(|memory| memory.focused());
            if id.is_some_and(|id| TextEdit::load_state(&app.ctx, id).is_some()) {
                break;
            }
        }
        draw(&mut app, text("mine"));
        assert!(app.pages.typing.values().any(|typed| typed.contains("mine")), "a field has the keyboard");
        draw(&mut app, alt_c("words"));
        rest(&mut app);
        assert_eq!((app.sheet, draft(&app)), (None, "words"));
        assert!(wire.asked("server.updateSettings").1.to_string().contains("mine"));
    }

    #[test]
    fn a_name_that_was_being_changed_is_saved() {
        let (mut app, mut wire) = window();
        let title = String::from("old");
        app.renaming = Some(Renaming { thread: "a".into(), text: title, started: false, tries: 0 });
        app.stored.sidebar_hidden = false;
        rest(&mut app);
        assert!(app.renaming.as_ref().is_some_and(|renaming| renaming.started), "the field is there");
        text("new").into_iter().for_each(|sign| draw(&mut app, vec![sign]));
        draw(&mut app, alt_c("x"));
        rest(&mut app);
        assert!(app.renaming.is_none());
        assert_eq!(draft(&app), "x");
        assert!(wire.has_asked("orchestration.dispatchCommand", "thread.metadata.update"));
    }

    fn page() -> (App, Wire, PageId) {
        let (mut app, wire) = window();
        let tab = app.open_page_tab("https://example.com/", "default");
        rest(&mut app);
        let id = app.browser.page(&tab).unwrap();
        say(id, PageEvent::Focus);
        rest(&mut app);
        assert!(webview::has_keyboard(id));
        (app, wire, id)
    }

    const ALT_C: Chord = Chord { key: b'C' as u32, ctrl: false, alt: true, shift: false };

    #[test]
    fn out_of_a_page_before_the_next_picture() {
        let (mut app, _wire, id) = page();
        assert!(press(id, ALT_C), "the page gives the key away");
        assert!(!gets_keys(id), "the window has the keyboard before it draws");
        // The window hears these itself, and hears of the key of the page only after them.
        draw(&mut app, text("fast"));
        draw(&mut app, text(" words"));
        rest(&mut app);
        assert_eq!(draft(&app), "fast words");
        assert!(app.front_page().is_some() && app.area == Area::Chat, "the page stays open");
    }

    #[test]
    fn a_page_does_not_take_the_keyboard_back() {
        let (mut app, _wire, id) = page();
        press(id, ALT_C);
        rest(&mut app);
        (app.keyboard.searched_at, app.keyboard.typed_at) = (0, 0);
        for _ in 0..3 {
            say(id, PageEvent::FocusAlone);
            rest(&mut app);
            assert!(!gets_keys(id) && app.ctx.memory(|memory| memory.has_focus(app.message_box())));
        }
        // A click of the person still does it.
        say(id, PageEvent::Focus);
        rest(&mut app);
        assert!(gets_keys(id) && !app.to_box.holds);
    }

    #[test]
    fn the_draft_the_cursor_and_the_selection_stay() {
        let (mut app, _wire) = window();
        app.stored.set_draft("a", "one two three".into());
        rest(&mut app);
        let id = app.message_box();
        let range = CCursorRange::two(CCursor::new(4), CCursor::new(7));
        let mut state = TextEdit::load_state(&app.ctx, id).unwrap();
        state.cursor.set_char_range(Some(range));
        state.store(&app.ctx, id);
        for open in [App::open_find as fn(&mut App), App::open_palette, |_| {}] {
            open(&mut app);
            rest(&mut app);
            draw(&mut app, alt_c(""));
            rest(&mut app);
            let now = TextEdit::load_state(&app.ctx, id).unwrap().cursor.char_range();
            assert_eq!((now, draft(&app)), (Some(range), "one two three"));
        }
        draw(&mut app, text("2"));
        assert_eq!(draft(&app), "one 2 three");
    }

    #[test]
    fn what_was_typed_before_the_key_stays_where_it_was() {
        let (mut app, _wire) = window();
        app.open_idea_box();
        rest(&mut app);
        let mut events = text("ab");
        events.extend(alt_c("cd"));
        draw(&mut app, events);
        rest(&mut app);
        assert_eq!((app.idea.text.as_str(), draft(&app)), ("ab", "cd"));
    }

    #[test]
    fn enter_after_the_key_sends_what_came_before_it() {
        let (mut app, mut wire) = window();
        app.open_find();
        rest(&mut app);
        let mut events = alt_c("go");
        events.push(key(Key::Enter, Modifiers::NONE));
        events.extend(text("next"));
        draw(&mut app, events);
        rest(&mut app);
        let (_, command) = wire.command();
        assert_eq!((command["text"].as_str(), draft(&app)), (Some("go"), "next"));
    }

    #[test]
    fn a_question_stays_and_gets_no_answer() {
        let (mut app, mut wire) = window();
        app.question = Some(Question::DeleteThread { id: "a".into(), title: "a".into() });
        rest(&mut app);
        draw(&mut app, alt_c(""));
        rest(&mut app);
        assert!(app.question.is_some() && draft(&app).is_empty());
        assert!(!wire.has_asked("orchestration.dispatchCommand", "thread.delete"));
        // One that comes while the keyboard is on its way is not answered by what was typed for the box.
        app.question = None;
        rest(&mut app);
        app.open_palette();
        rest(&mut app);
        let mut events = alt_c("yes");
        events.push(key(Key::Enter, Modifiers::NONE));
        draw(&mut app, events);
        app.question = Some(Question::DeleteThread { id: "a".into(), title: "a".into() });
        rest(&mut app);
        assert!(app.question.is_some());
        assert_eq!(draft(&app), "yes");
    }

    #[test]
    fn an_answer_in_words_takes_the_place_of_the_box() {
        let (mut app, _wire) = window();
        app.stored.set_draft("a", "draft".into());
        let request = json!({ "id": "q", "kind": "user_input", "status": "pending", "questions": [] });
        app.conversation.requests.push(serde_json::from_value(request).unwrap());
        rest(&mut app);
        app.open_find();
        rest(&mut app);
        draw(&mut app, alt_c("blue"));
        rest(&mut app);
        assert_eq!((draft(&app), app.stored.draft("a")), ("blue", "draft"));
    }

    #[test]
    fn a_key_of_the_person_takes_the_place_of_the_usual_one() {
        let (mut app, _wire) = window();
        let rule = json!([{ "command": COMMAND, "shortcut": { "key": "y", "ctrlKey": true, "altKey": true } }]);
        app.shortcuts.learn(&rule);
        app.open_find();
        rest(&mut app);
        draw(&mut app, vec![key(Key::Y, Modifiers::CTRL | Modifiers::ALT)]);
        rest(&mut app);
        draw(&mut app, text("mine"));
        assert_eq!(draft(&app), "mine");
        assert_eq!(app.shortcuts.label(COMMAND), "Ctrl+Alt+Y");
    }
}
