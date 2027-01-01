//! Side chats: a question beside a conversation that does not become a part of it. Each is a thread
//! of its own that began as a copy, shown by a second state of the window that draws only its chat.

use crate::actions::Question;
use crate::app::{App, HEADER, Page, Topic, new_id};
use crate::bar::{icon_button, icon_control, square};
use crate::composer::{Held, Kind};
use crate::drafts::Unsent;
use crate::model::ModelSelection;
use crate::peek::Keyed;
use crate::reader::Hint;
use crate::theme::{self, icons, sm, tint, xs};
use crate::viewers::View;
use eframe::egui::{self, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};

/// The commands of this program at the start of a message, with their words in the web app.
pub const COMMANDS: [(&str, &str); 9] = [
    ("model", "Switch response model for this thread"),
    ("login", "Sign in, or change the account"),
    ("fork", "Fork from the last response"),
    ("side", "Ask a side question in a new side chat"),
    ("btw", "Same as /side"),
    ("new", "Start a new thread"),
    ("resume", "Search your threads"),
    ("logout", "Sign out of this provider"),
    ("settings", "Open the settings"),
];
/// So many of them stand before the commands of the agent.
pub const FIRST: usize = 4;

/// Whether the command takes no words, so that choosing it is enough.
pub fn is_alone(name: &str) -> bool {
    matches!(name, "model" | "fork") || is_for_window(name)
}

/// Whether the command is about the window and not about the open thread.
pub fn is_for_window(name: &str) -> bool {
    matches!(name, "new" | "resume" | "login" | "logout" | "settings")
}

/// A command of this program and what stands behind it.
pub fn command_in(text: &str) -> Option<(&'static str, &str)> {
    let (word, rest) = text.trim().split_once(char::is_whitespace).unwrap_or((text.trim(), ""));
    let name = word.strip_prefix('/')?;
    COMMANDS.iter().find(|(known, _)| *known == name).map(|(known, _)| (*known, rest.trim()))
}

impl App {
    /// Does what a command of this program says. Gives whether there was one.
    pub fn run_own_command(&mut self, text: &str) -> bool {
        let Some((name, rest)) = command_in(text) else { return false };
        // These take no words, so with some they are a message to the agent.
        if is_alone(name) && !rest.is_empty() {
            return false;
        }
        match name {
            "model" => self.composer.show_models = true,
            name if is_for_window(name) => {
                // Before another chat is in front.
                self.stored.drafts.remove(&self.draft_key());
                match name {
                    "new" => self.show_draft(),
                    "resume" => self.open_search(),
                    "settings" => self.open_sheet(crate::pages::Sheet::Settings),
                    "login" => self.log_in(),
                    _ => self.log_out(),
                }
                return true;
            }
            // The words stay in the box, because they went nowhere.
            _ if self.is_side => {
                self.say("Side chats cannot start side chats or forks.");
                return true;
            }
            _ if self.open.is_none() => {
                self.say("This works after the first message of a thread.");
                return true;
            }
            "fork" => {
                let runs = self.conversation.runs.values().filter(|run| run.completed_at.is_some());
                match runs.max_by_key(|run| run.ordinal).map(|run| run.id.clone()) {
                    Some(run) => self.fork_from(&run),
                    None => self.say("There is no finished response to fork from yet."),
                }
            }
            _ => {
                self.start_side();
                return true;
            }
        }
        self.stored.drafts.remove(&self.draft_key());
        true
    }

    /// The words, the files and the model go along at once, so what is typed afterwards is another message.
    fn start_side(&mut self) {
        let Some(parent) = self.open.clone() else { return };
        let files = match self.files_to_send() {
            Ok(files) => files,
            Err(why) => return self.say(why),
        };
        let (key, model) = (self.draft_key(), self.chosen_model());
        let whole = self.stored.draft(&key).to_owned();
        let unsent = self.take_draft(&key, &whole);
        // The copy has the access that its thread has then.
        let held = Held { unsent, files, model, queued: false, kind: Kind::Side(false) };
        if let Some(Held { unsent, files, model, .. }) = self.composer.hold(&parent, held) {
            self.ask_for_side(&parent, unsent, files, model, false);
        }
    }

    /// A side chat without words, which begin in it. It stands beside the chat or floats over the window.
    pub fn new_side_chat(&mut self, floats: bool) {
        let Some(parent) = self.open.clone().filter(|_| !self.is_side) else { return };
        let (unsent, files, model) = (Unsent::default(), Vec::new(), self.chosen_model());
        let held = Held { unsent, files, model, queued: false, kind: Kind::Side(floats) };
        if let Some(Held { unsent, files, model, .. }) = self.composer.hold(&parent, held) {
            self.ask_for_side(&parent, unsent, files, model, floats);
        }
    }

    pub fn ask_for_side(
        &mut self,
        parent: &str,
        unsent: Unsent,
        files: Vec<Value>,
        model: ModelSelection,
        floats: bool,
    ) {
        let id = self.new_side_id();
        let command = json!({
            "type": "thread.fork", "commandId": new_id(), "createdBy": "user", "creationSource": "web",
            "sourceThreadId": parent, "targetThreadId": id, "sourcePoint": { "type": "latest_stable" },
            "title": "Side chat", "sideChat": true,
        });
        self.log_command("side-chat", None);
        self.to_box.holds = false;
        let topic = Topic::Side { id, parent: parent.to_owned(), unsent: Box::new(unsent), files, model, floats };
        self.ask("orchestration.dispatchCommand", command, topic);
    }

    pub fn side_started(
        &mut self,
        id: &str,
        parent: &str,
        unsent: Unsent,
        files: Vec<Value>,
        model: &ModelSelection,
        floats: bool,
    ) {
        let words = command_in(&unsent.text).map(|(_, words)| words.to_owned()).unwrap_or_default();
        if !words.is_empty() || !files.is_empty() {
            self.dispatch(id.to_owned(), Unsent { text: words, ..unsent }, files, model, false);
        }
        if floats {
            self.float_side(id);
        } else if self.open.as_deref() == Some(parent) {
            self.place_side(id);
        }
    }

    /// The state of a side chat, made when it comes to the screen. Who draws it puts it back into `sides`.
    pub fn take_side(&mut self, ui: &Ui, id: &str) -> Box<App> {
        let side = self.sides.remove(id).unwrap_or_else(|| {
            let mut side = App::with(&self.ctx, self.stored.for_another(None), self.address.clone());
            side.is_side = true;
            side.composer.focus = !self.to_box.holds;
            side.open = Some(id.to_owned());
            // What was not sent there is kept here while it is not on the screen.
            side.stored.copy_unsent(&self.stored, id);
            side.take_files_over(id, self.attachments.take(id));
            Box::new(side)
        });
        // Its window can become another one, when the first window closes.
        side.draws_in(ui.ctx().viewport_id());
        side
    }

    pub fn side_title(&self) -> String {
        let title = Some(self.conversation.thread.title.clone()).filter(|title| !title.is_empty());
        title.unwrap_or_else(|| "Side chat".into())
    }

    /// Nothing was asked or typed in it, so it leaves nothing behind when it is closed.
    pub fn is_unused(&self) -> bool {
        self.conversation.loaded
            && self.conversation.runs.is_empty()
            && !(self.has_text() || self.has_files() || self.waits())
    }

    /// What the cross of a side chat says.
    pub fn closed_hint(&self) -> String {
        match self.shortcuts.label("view.reopenClosed") {
            keys if keys.is_empty() => "Close".into(),
            keys => format!("Close. {keys} opens it again"),
        }
    }

    /// Says below the head where it comes from, in the middle of a line. Gives where the chat begins.
    pub fn side_origin(&self, painter: &egui::Painter, head: Rect, side: &App) -> f32 {
        let parent = side.conversation.thread.lineage.parent_thread_id.as_ref();
        let Some(parent) = parent.and_then(|parent| self.shell.threads.get(parent)) else { return head.bottom() };
        let words = xs(theme::muted()).lay(painter, &format!("Context from {}", parent.title), head.width() - 100.0);
        let left = head.center().x - words.size().x / 2.0 + 10.0;
        let middle = head.bottom() + 16.0;
        icons::MESSAGES_SQUARE.at(painter, pos2(left - 20.0, middle - 7.0), 14.0, theme::muted());
        theme::rule(painter, head.left() + 12.0, left - 28.0, middle, theme::border());
        theme::rule(painter, left + words.size().x + 8.0, head.right() - 12.0, middle, theme::border());
        painter.galley(pos2(left, middle - words.size().y / 2.0), words, theme::muted());
        head.bottom() + 32.0
    }

    /// The side chat in its part of the window, with its own heading. In a column that is a part of the second bar, and
    /// among the views it stands below their tabs.
    pub fn side_view(&mut self, ui: &mut Ui, area: Rect, id: &str, in_band: bool) {
        let mut side = self.take_side(ui, id);
        self.drawn_side = Some(id.to_owned());
        let painter = ui.painter().clone();
        side.ground = theme::canvas;
        let head = area.with_max_y(area.top() + if in_band { HEADER } else { 36.0 });
        theme::fill(&painter, area.with_min_y(head.bottom()), 0.0, (side.ground)());
        if !in_band {
            theme::rule(&painter, head.left(), head.right(), head.bottom() - 1.0, theme::border());
        }
        let title = side.side_title();
        let top = head.center().y - 12.0;
        let line = top + 4.0;
        let narrow = self.is_narrow();
        let taken = if narrow { 226.0 } else { 198.0 };
        self.side_name(ui, pos2(head.left() + 12.0, line), id, &title, head.width() - taken);
        let place = |right: f32| square(head.right() - right, top, 24.0);
        let done = icon_control(ui, place(28.0), "Close side chat", icons::X, 14.0, theme::muted());
        let done = done.keys(self, &self.closed_hint(), "rightPanel.close").clicked();
        let delete = icon_button(ui, place(56.0), "Delete side chat", icons::TRASH_2, 14.0, theme::muted());
        let delete = delete.clicked();
        let floats = icon_control(ui, place(84.0), "Let it float", icons::PICTURE_IN_PICTURE_2, 14.0, theme::muted());
        let floats = floats.keys(self, "Let it float over the window", crate::floating::COMMAND).clicked();
        // Without room for both, this is the way back with the mouse.
        let main = narrow
            && icon_control(ui, place(112.0), "Show the main chat", icons::MESSAGE_SQUARE, 14.0, theme::muted())
                .keys(self, "Show the main chat", crate::to_box::COMMAND)
                .clicked();
        let add_end = if narrow { 120.0 } else { 92.0 };
        let ready = !side.conversation.runs.is_empty();
        let words = sm(tint(theme::text(), if ready { 1.0 } else { 0.64 })).size(12.0, 16.0).weight(500.0);
        let words = words.lay(&painter, "Add to chat", 90.0);
        let add = Rect::from_min_size(
            pos2(head.right() - add_end - words.size().x - 16.0, top),
            vec2(words.size().x + 16.0, 24.0),
        );
        let response = ui.interact(add, ui.scope_id().with("add to chat"), Sense::click());
        let near = crate::motion::lit(ui, &response, response.hovered() && ready);
        theme::fill(&painter, add, 8.0, theme::hover().gamma_multiply(near));
        painter.galley(add.min + vec2(8.0, 4.0), words, theme::text());
        let hint = if ready {
            "Adds this side chat to the main thread's next message."
        } else {
            "Available after the first message."
        };
        if response.hint(hint).clicked() && ready {
            self.refer_to_thread(id, &title);
        }

        let top = self.side_origin(&painter, head, &side);
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area.with_min_y(top)).id_salt(("side", id)));
        side.chat_only(&mut inside);
        self.sides.insert(id.to_owned(), side);
        if delete {
            self.question = Some(Question::DeleteThread { id: id.to_owned(), title });
        }
        if floats {
            self.float_side(id);
        }
        if main {
            self.uncover_chat();
            self.composer.focus = true;
        }
        if done {
            self.end_side(id);
        }
    }

    /// Takes its tab away from the views.
    pub fn close_side(&mut self, id: &str) {
        if let Some(place) = self.viewers.tabs.iter().position(|tab| *tab == View::Side(id.to_owned())) {
            self.close_view(place);
        }
    }

    /// Side chats that are not on the screen have no connection. What was not sent in them stays here.
    pub fn put_sides_away(&mut self, shown: impl Fn(&str) -> bool) {
        let hidden: Vec<String> = self.sides.keys().filter(|id| !shown(id)).cloned().collect();
        for id in hidden {
            let Some(mut side) = self.sides.remove(&id) else { continue };
            side.listen();
            side.take_commands();
            if side.waits() || !side.runs.is_empty() {
                self.sides.insert(id, side);
                continue;
            }
            side.note_unsent();
            self.stored.copy_unsent(&side.stored, &id);
            for (key, files) in side.attachments.take_all() {
                self.take_files_over(&key, files);
            }
            self.fetch_restoring();
        }
    }

    /// The conversation and its message box, without what belongs to the whole window.
    pub fn chat_only(&mut self, ui: &mut Ui) {
        self.listen();
        self.keep_time();
        if ui.input(|input| input.focused) || self.browser.active {
            self.visit();
        }
        self.pictures.take_loaded(ui.ctx());
        self.take_files(ui);
        self.take_commands();
        let area = ui.max_rect();
        ui.set_clip_rect(area);
        if !matches!(self.page, Page::Main) {
            return;
        }
        self.timeline(ui, area.with_max_y(area.bottom() - self.room), self.room);
        self.room = self.composer(ui, area);
        self.turn_map(ui, area);
        self.show_notice(ui, area);
        self.enlarged_picture(ui);
        self.ask_question(ui);
        self.rewind_window(ui);
    }

    fn side_in_use(&self, ctx: &egui::Context) -> Option<&App> {
        self.sides.values().map(|side| &**side).find(|side| ctx.memory(|memory| memory.has_focus(side.message_box())))
    }

    /// Whether the message box that has the keyboard is empty, or that of the main chat when none has it.
    pub fn is_box_empty(&self, ctx: &egui::Context) -> bool {
        !self.side_in_use(ctx).unwrap_or(self).has_text()
    }

    pub fn stop_side(&mut self, ctx: &egui::Context) -> bool {
        let Some(id) = self.side_in_use(ctx).and_then(|side| side.open.clone()) else { return false };
        let side = self.sides.get_mut(&id).filter(|side| side.ui_busy());
        side.map(|side| side.stop()).is_some()
    }

    /// Whether a message box of a side chat has the keyboard, so that files go there.
    pub fn side_has_keyboard(&self, ctx: &egui::Context) -> bool {
        self.sides.values().any(|side| ctx.memory(|memory| memory.has_focus(side.message_box())))
    }

    /// Names another thread in the message box. The agent gets its conversation with the message.
    fn refer_to_thread(&mut self, thread: &str, title: &str) {
        let label = title.replace(['[', ']', '\\'], " ").split_whitespace().collect::<Vec<_>>().join(" ");
        let id = format!("thread_{thread}");
        let record = json!({
            "version": 1, "kind": "thread", "contextId": id, "label": label, "title": label,
            "environmentId": self.config.environment, "threadId": thread,
        });
        self.stored.records.insert(id.clone(), record);
        self.add_reference("thread", &id, &label);
    }

    /// Puts the name of something into the message box, as one piece. Its record is known already.
    pub fn add_reference(&mut self, kind: &str, id: &str, label: &str) {
        let key = self.draft_key();
        let draft = self.stored.drafts.entry(key).or_default();
        if !draft.contains(id) {
            let space = if draft.is_empty() || draft.ends_with(char::is_whitespace) { "" } else { " " };
            draft.push_str(&format!("{space}[{label}](t3-context://v1/{kind}/{id}) "));
        }
        self.composer.focus = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_commands_stand_at_the_start() {
        assert_eq!(command_in("/side what is this?"), Some(("side", "what is this?")));
        assert_eq!(command_in(" /fork "), Some(("fork", "")));
        assert_eq!(command_in("/sidewalk"), None);
        assert_eq!(command_in("a /side b"), None);
    }
}
