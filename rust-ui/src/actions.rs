//! What can be done with a thread, by menu or by key, and the questions asked before it.

use crate::app::App;
use crate::composer::{button, take_shortcut};
use crate::drafts::Unsent;
use crate::keyboard::field_id;
use crate::log::Area;
use crate::model::{Group, Status, Thread};
use crate::theme::{self, icons, sm, xs};
use eframe::egui::{self, Color32, Key, Modifiers, Rect, Response, Sense, Ui, pos2, vec2};
use serde_json::json;

/// So long the last thing can be taken back with one key.
const UNDO_TIME: i64 = 5_000;

/// The name of a thread while the person changes it in the list.
pub struct Renaming {
    pub thread: String,
    pub text: String,
    /// The field has the focus since the last picture.
    pub started: bool,
    /// In how many pictures the list had no row for it.
    pub tries: u8,
}

/// Something that cannot be undone and waits for a yes.
pub enum Question {
    DeleteThread {
        id: String,
        title: String,
    },
    RemoveProject {
        id: String,
        title: String,
    },
    DeleteLog,
    PutShortcutsBack,
    /// A thread that goes on in another project, and the name of that.
    MoveThread {
        id: String,
        project: String,
        title: String,
    },
    /// The account and its name on its computer.
    SignOut {
        id: String,
        title: String,
    },
    /// An account that goes, or one that only gets its usual settings back.
    RemoveAccount {
        id: String,
        title: String,
        removes: bool,
    },
    /// A saved reset of the limits of an account: which one, and what it does.
    UseReset {
        id: String,
        credit: Option<String>,
        title: String,
        about: String,
    },
}

/// A line of a context menu that also has keys.
fn choice_with_keys(ui: &mut Ui, text: &str, keys: &str) -> Response {
    let hint = crate::shortcuts::key_hint(text, keys);
    let keys = xs(theme::muted()).lay(ui.painter(), keys, 100.0);
    let line = choice_of(ui, text, theme::text(), keys.size().x + 12.0);
    let small = theme::row_small(line.hovered());
    let response = crate::keyboard::line(ui, line);
    let at = response.rect.right_top() + vec2(-8.0 - keys.size().x, 6.0);
    ui.painter().galley_with_override_text_color(at, keys, small);
    response.on_hover_text(hint)
}

/// A line of a context menu, with words only.
fn choice(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let line = choice_of(ui, text, color, 0.0);
    crate::keyboard::line(ui, line).on_hover_text(text)
}

/// `end` is the room that something at its end needs.
fn choice_of(ui: &mut Ui, text: &str, color: Color32, end: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    let response = crate::keyboard::light(ui, response);
    crate::keyboard::named(ui, &response, text);
    theme::row(ui.painter(), rect, 8.0, response.hovered());
    sm(color).within(ui.painter(), rect.min + vec2(8.0, 4.0), text, rect.width() - 16.0 - end);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    theme::rule(ui.painter(), rect.left() + 8.0, rect.right() - 8.0, rect.top() + 4.0, theme::border());
}

/// Something that can be taken back for some seconds.
pub enum Done {
    Settled(String),
    /// What was in the box of this thread.
    Discarded(String, Box<Unsent>),
}

impl Done {
    pub fn word(&self) -> &'static str {
        match self {
            Done::Settled(_) => "done",
            Done::Discarded(..) => "discarded",
        }
    }
}

/// What the person did last with the threads in the list.
#[derive(Default)]
pub struct Undo {
    done: Vec<Done>,
    since: i64,
    /// The next Ctrl+Z is for it, also while the message box has the keyboard. Another key ends that.
    pub has_key: bool,
}

impl Undo {
    pub fn add(&mut self, done: Done, now: i64) {
        if self.done.last().is_some_and(|last| last.word() != done.word()) {
            self.done.clear();
        }
        self.done.push(done);
        (self.since, self.has_key) = (now, true);
    }

    pub fn has_any(&self, now: i64) -> bool {
        !self.done.is_empty() && now - self.since <= UNDO_TIME
    }

    pub fn forget(&mut self, id: &str) {
        self.done.retain(|done| !matches!(done, Done::Settled(known) if known == id));
    }

    fn take(&mut self) -> Vec<Done> {
        self.has_key = false;
        std::mem::take(&mut self.done)
    }

    /// What can be taken back now.
    pub fn list(&mut self, now: i64) -> &[Done] {
        if now - self.since > UNDO_TIME {
            self.take();
        }
        &self.done
    }
}

impl App {
    pub fn thread_menu(&mut self, ui: &mut Ui, id: &str) {
        let Some(thread) = self.shell.threads.get(id).cloned() else { return };
        // The keys work for the open thread only.
        let is_open = self.open.as_deref() == Some(id);
        let keys = |command: &str| if is_open { self.shortcuts.label(command) } else { String::new() };
        let (pin, settle) = (keys("thread.pin"), keys("thread.settle"));
        let (rename, copy) = (keys("thread.rename"), keys("thread.copyReference"));
        let settled = thread.is_archived();
        let words = if settled { "Take out of Archive" } else { "Move to Archive" };
        let end = xs(theme::muted()).lay(ui.painter(), &settle, 100.0).size().x;
        ui.set_width((sm(theme::text()).lay(ui.painter(), words, 200.0).size().x + end + 32.0).max(216.0));
        let action = |kind: &str| json!({ "type": kind, "threadId": id });
        if thread.pinned_at.is_some() {
            if choice_with_keys(ui, "Unpin", &pin).clicked() {
                self.log_command("thread.pin", None);
                self.command("The thread was not unpinned", action("thread.unpin"));
            }
        } else if choice_with_keys(ui, "Pin", &pin).clicked() {
            self.log_command("thread.pin", None);
            self.command("The thread was not pinned", action("thread.pin"));
        }
        if choice_with_keys(ui, words, &settle).clicked() {
            self.log_command("thread.settle", None);
            self.set_settled(id, !settled);
        }
        if thread.can_be_unread() && choice(ui, "Mark unread", theme::text()).clicked() {
            self.mark_unread(id);
        }
        if !self.is_thread_in_main(id) && choice(ui, "Add to main chat", theme::text()).clicked() {
            self.add_thread_pane(id);
        }
        divider(ui);
        if choice_with_keys(ui, "Rename…", &rename).clicked() {
            self.renaming =
                Some(Renaming { thread: id.to_owned(), text: thread.title.clone(), started: false, tries: 0 });
        }
        if choice(ui, "Regenerate title", theme::text()).clicked() {
            let command = json!({ "type": "thread.metadata.update", "threadId": id, "regenerateTitle": true });
            self.command("The title was not made again", command);
        }
        if thread.can_move() && choice(ui, "Move to project…", theme::text()).clicked() {
            self.choose_project_for(id);
        }
        divider(ui);
        if choice_with_keys(ui, "Copy link", &copy).clicked() {
            ui.copy_text(self.thread_link(id));
        }
        if self.stored.look.pets {
            let pet = choice_of(ui, "Pet", theme::text(), 22.0);
            icons::CHEVRON_RIGHT.at(ui.painter(), pet.rect.right_top() + vec2(-22.0, 7.0), 14.0, theme::muted());
            self.pet_menu(ui, &pet, id);
        }
        let more = choice_of(ui, "Copy other", theme::text(), 22.0);
        icons::CHEVRON_RIGHT.at(ui.painter(), more.rect.right_top() + vec2(-22.0, 7.0), 14.0, theme::muted());
        self.copy_menu(ui, &more, &thread);
        divider(ui);
        if choice(ui, "Delete…", theme::error_text()).clicked() {
            self.question = Some(Question::DeleteThread { id: id.to_owned(), title: thread.title.clone() });
        }
    }

    /// What else of a thread can be copied, beside the line of a menu.
    /// The name and the kind of the pet of one agent.
    pub fn pet_menu(&mut self, ui: &Ui, line: &Response, thread: &str) {
        const TILE: f32 = 40.0;
        egui::containers::menu::SubMenu::new().show(ui, line, |ui| {
            ui.set_width(TILE * 6.0);
            let now = self.pet_of(thread);
            let mut own = self.stored.pets.get(thread).cloned().unwrap_or_default();
            let (field, _) = ui.allocate_exact_size(vec2(TILE * 6.0, 36.0), Sense::hover());
            let field = field.shrink2(vec2(2.0, 3.0));
            theme::fill(ui.painter(), field, 8.0, theme::popup_field());
            let edit = egui::TextEdit::singleline(&mut own.name)
                .id(field_id(ui, "pet"))
                .hint_text(egui::RichText::new(crate::pets::of(thread).name).color(theme::muted()))
                .char_limit(24)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .font(sm(theme::text()).format().font_id);
            let inner = field.shrink2(vec2(9.0, 5.0));
            let response = ui.put(inner, edit);
            theme::focus(ui.painter(), field, 8.0, response.has_focus());
            for (place, kind) in crate::pets::KINDS.iter().enumerate() {
                if place % 6 == 0 {
                    ui.allocate_exact_size(vec2(TILE * 6.0, TILE), Sense::hover());
                }
                let corner = field.left_bottom() + vec2(-2.0, 3.0);
                let at = corner + vec2((place % 6) as f32 * TILE, (place / 6) as f32 * TILE);
                let tile = Rect::from_min_size(at, vec2(TILE, TILE));
                let response = ui.interact(tile, ui.scope_id().with(("pet", kind.id)), Sense::click());
                let on = now.kind == kind.id;
                theme::row(ui.painter(), tile.shrink(1.0), 8.0, on || response.hovered());
                crate::pets::paint(ui.painter(), tile.center(), 34.0, kind.id, "", true, 1.0);
                crate::keyboard::named(ui, &response, kind.name);
                if response.on_hover_text(kind.name).clicked() {
                    own.kind = kind.id.to_owned();
                }
            }
            self.set_pet(thread, own);
        });
    }

    /// Nothing is kept for an agent that has the pet it would have anyway.
    pub fn set_pet(&mut self, thread: &str, own: crate::pets::Pet) {
        if own == crate::pets::Pet::default() {
            self.stored.pets.remove(thread);
        } else if self.stored.pets.get(thread) != Some(&own) {
            self.stored.pets.insert(thread.to_owned(), own);
        }
    }

    pub fn copy_menu(&self, ui: &Ui, line: &Response, thread: &Thread) {
        egui::containers::menu::SubMenu::new().show(ui, line, |ui| {
            ui.set_width(112.0);
            if choice(ui, "Thread ID", theme::text()).clicked() {
                ui.copy_text(thread.id.clone());
                ui.close();
            }
            let folder = thread.worktree_path.clone().or_else(|| self.root_of(&thread.project_id));
            let Some(folder) = folder else { return };
            divider(ui);
            let branch = thread.branch.clone().or_else(|| self.branches.current_of(&folder));
            if let Some(branch) = branch
                && choice(ui, "Branch", theme::text()).clicked()
            {
                ui.copy_text(branch);
                ui.close();
            }
            if choice(ui, "Path", theme::text()).clicked() {
                ui.copy_text(folder);
                ui.close();
            }
        });
    }

    /// A new thread in the folder where this one works.
    pub fn draft_beside(&mut self, thread: &Thread) {
        self.show_draft();
        if let Some(folder) = thread.worktree_path.clone() {
            self.composer.folders.insert(self.draft_key(), folder);
        }
    }

    /// The field for a new name in the row of its thread. Gives whether it is there.
    pub fn rename_field(&mut self, ui: &mut Ui, row: Rect, thread: &str) -> bool {
        let Some(renaming) = self.renaming.as_mut().filter(|renaming| renaming.thread == thread) else { return false };
        let rect = Rect::from_min_size(row.min + vec2(9.0, 7.0), vec2(row.width() - 25.0, 22.0));
        theme::fill(ui.painter(), rect, 4.0, theme::control_rest());
        theme::outline(ui.painter(), rect, 4.0, theme::text());
        let edit = egui::TextEdit::singleline(&mut renaming.text)
            .id(field_id(ui, "title"))
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .font(sm(theme::text()).format().font_id);
        // The row has its place already, so the field must not move that of the groups below.
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(4.0, 2.0))));
        let response = inside.add_sized(rect.shrink2(vec2(4.0, 2.0)).size(), edit);
        if !renaming.started {
            renaming.started = true;
            response.request_focus();
            let end = egui::text::CCursor::new(renaming.text.chars().count());
            let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), end);
            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), response.id) {
                state.cursor.set_char_range(Some(all));
                state.store(ui.ctx(), response.id);
            }
        } else if response.lost_focus() {
            let cancelled = ui.input(|input| input.key_pressed(Key::Escape));
            let title = renaming.text.trim().to_owned();
            self.renaming = None;
            let old = self.shell.threads.get(thread).map(|thread| thread.title.clone());
            if !cancelled && !title.is_empty() && old.as_ref() != Some(&title) {
                let command = json!({ "type": "thread.metadata.update", "threadId": thread, "title": title });
                self.command("The thread was not renamed", command);
            }
        }
        true
    }

    /// Without a row for the thread there is no field, and no key would do anything until it is there.
    pub fn end_lost_rename(&mut self) {
        let Some(renaming) = self.renaming.as_mut().filter(|renaming| !renaming.started) else { return };
        renaming.tries += 1;
        match renaming.tries {
            1 => {}
            // The list shows what was searched for and not all threads.
            2 if self.search.open => self.search = Default::default(),
            2 | 3 => {}
            _ => self.renaming = None,
        }
    }

    /// A question over the whole window. Nothing else can be used until it is answered.
    pub fn ask_question(&mut self, ui: &mut Ui) {
        let Some(question) = &self.question else { return };
        let spends;
        let (title, about, yes) = match question {
            Question::DeleteThread { title, .. } => (
                format!("Delete thread \"{title}\"?"),
                "This permanently clears conversation history for this thread.",
                "Confirm",
            ),
            Question::RemoveProject { title, .. } => (
                format!("Remove project \"{title}\"?"),
                "All its threads are deleted from Slop Factory. The files in its folder stay. This cannot be undone.",
                "Confirm",
            ),
            Question::DeleteLog => (
                "Delete the whole activity log?".to_owned(),
                "This removes every month, not only what is shown here. Your ideas stay.",
                "Confirm",
            ),
            Question::PutShortcutsBack => (
                "Put all shortcuts back?".to_owned(),
                "Every action gets its usual keys again. The keys that you chose are forgotten.",
                "Put back",
            ),
            Question::MoveThread { title, .. } => (
                format!("Move thread to \"{title}\"?"),
                "The conversation stays with the thread. Files stay in their current folder.",
                "Move",
            ),
            Question::SignOut { title, .. } => (
                format!("Sign out of {title}?"),
                "This stops running threads that share this sign-in. Thread history is kept.",
                "Confirm",
            ),
            Question::RemoveAccount { title, removes, .. } => (
                if *removes {
                    format!("Remove the {title} provider instance?")
                } else {
                    format!("Reset the {title} provider to its defaults?")
                },
                "Its saved settings, including any custom binary path, will be removed.",
                "Confirm",
            ),
            Question::UseReset { title, about, .. } => {
                spends =
                    format!("{about} This uses up one of the resets that your plan has saved, and cannot be undone.");
                (format!("Use a reset of {title}?"), spends.as_str(), "Use reset")
            }
        };
        // Nothing is deleted by these.
        let harmless =
            matches!(question, Question::SignOut { .. } | Question::MoveThread { .. } | Question::UseReset { .. });
        let (color, on) =
            if harmless { (theme::primary(), theme::on_primary()) } else { (theme::error(), Color32::WHITE) };
        let mut answer = None;
        if ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape)) {
            answer = Some(false);
        }
        let modal = egui::Modal::new(egui::Id::unique("question")).frame(theme::frame(16));
        let wide = crate::room::width(ui.ctx(), 512.0);
        modal.backdrop_color(crate::palette::scrim()).show(ui.ctx(), |ui| {
            let painter = ui.painter().clone();
            let title = sm(theme::text()).size(18.0, 26.0).weight(600.0).wrap(&painter, &title, wide - 48.0);
            let about = sm(theme::muted()).wrap(&painter, about, wide - 48.0);
            let height = 24.0 + title.size().y + 8.0 + about.size().y + 24.0 + 32.0 + 20.0;
            let (rect, _) = ui.allocate_exact_size(vec2(wide, height), Sense::hover());
            let after = rect.top() + 32.0 + title.size().y;
            painter.galley(rect.min + vec2(24.0, 24.0), title, theme::text());
            painter.galley(pos2(rect.left() + 24.0, after), about, theme::muted());
            let line = rect.bottom() - 52.0;
            let delete = Rect::from_min_size(pos2(rect.right() - 24.0 - 76.0, line), vec2(76.0, 32.0));
            let cancel = Rect::from_min_size(pos2(delete.left() - 84.0, line), vec2(76.0, 32.0));
            let cancel = button(ui, cancel, "Cancel", "Cancel", false);
            crate::keyboard::begin_at(ui, &cancel);
            if cancel.clicked() {
                answer = Some(false);
            }
            let response = ui.interact(delete, ui.scope_id().with("yes"), Sense::click());
            let since = crate::motion::mark(ui);
            crate::key::key(ui, &response, delete, 9.0, color);
            let words = sm(on).weight(600.0).lay(&painter, yes, 70.0);
            painter.galley(delete.center() - words.size() / 2.0, words, on);
            crate::motion::press(ui, &response, since);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                answer = Some(true);
            }
        });
        if let Some(yes) = answer {
            self.answer_question_of_app(yes);
        }
    }

    /// Does what was asked, or leaves it.
    pub fn answer_question_of_app(&mut self, yes: bool) {
        match self.question.take().filter(|_| yes) {
            Some(Question::UseReset { id, credit, .. }) => self.use_reset(&id, credit),
            Some(Question::DeleteThread { id, .. }) => self.delete_thread(&id),
            Some(Question::RemoveProject { id, .. }) => self.remove_project(&id),
            Some(Question::DeleteLog) => self.delete_log(),
            Some(Question::PutShortcutsBack) => self.put_all_back(),
            Some(Question::MoveThread { id, project, title }) => self.move_thread(id, &project, title),
            Some(Question::SignOut { id, .. }) => self.sign_out(&id),
            Some(Question::RemoveAccount { id, removes, .. }) => self.remove_account(&id, removes),
            None => {}
        }
    }

    fn delete_thread(&mut self, id: &str) {
        if self.open.as_deref() == Some(id) {
            self.show_draft();
        }
        self.withdraw_side(id);
        self.viewers.closed.retain(|view| *view != crate::viewers::View::Side(id.to_owned()));
        self.command("The thread was not deleted", json!({ "type": "thread.delete", "threadId": id }));
    }

    /// Marks the open thread as done, or removes that mark, as Ctrl+Shift+S does.
    pub fn settle_open(&mut self) {
        let Some(thread) = self.open_thread().cloned() else { return };
        if thread.is_archived() {
            self.set_settled(&thread.id, false);
            return;
        }
        if self.set_settled(&thread.id, true)
            && let Some(next) = self.shell.after_archive(&thread).map(|row| row.id.clone())
        {
            self.show_thread(&next);
        }
    }

    /// Moves a thread to Archive or out of it. Gives whether that is under way.
    pub fn set_settled(&mut self, id: &str, settled: bool) -> bool {
        let command = |kind: &str| json!({ "type": kind, "threadId": id });
        self.undo.forget(id);
        if !settled {
            self.stopping.retain(|(waiting, _)| waiting != id);
            let mut command = command("thread.unsettle");
            command["reason"] = "user".into();
            self.command("The thread could not be moved", command);
            return true;
        }
        match self.shell.threads.get(id).map(Thread::status) {
            Some(Status::Preparing | Status::Working) => {
                self.say("This thread is still working. Stop it first, then move it to Archive.");
                return false;
            }
            // The server moves no thread that waits for an answer, so the question ends first.
            Some(Status::Approval | Status::Input | Status::Action) => {
                self.command("The thread could not be stopped", command("thread.stop"));
                self.stopping.retain(|(waiting, _)| waiting != id);
                self.stopping.push((id.to_owned(), self.now));
            }
            _ => self.command("The thread could not be moved", command("thread.settle")),
        }
        self.undo.add(Done::Settled(id.to_owned()), self.now);
        true
    }

    /// Brings threads back that were moved to Archive a moment ago, or drafts that were thrown away. Gives
    /// whether there were any.
    pub fn undo_last(&mut self) -> bool {
        let last = self.undo.take();
        let any = !last.is_empty();
        for done in last {
            match done {
                Done::Settled(id) => {
                    self.set_settled(&id, false);
                }
                Done::Discarded(id, unsent) => self.put_back(&id, *unsent),
            }
        }
        any
    }

    /// Whether something was typed for a thread, or files wait there, and was not sent.
    pub fn has_draft(&self, thread: &str) -> bool {
        !self.stored.draft(thread).trim().is_empty() || self.attachments.any(thread)
    }

    pub fn discard_draft(&mut self, thread: &str) {
        let text = self.stored.draft(thread).to_owned();
        let unsent = self.take_draft(thread, &text);
        self.undo.add(Done::Discarded(thread.to_owned(), Box::new(unsent)), self.now);
    }

    /// Moves the threads to Archive that had to stop first.
    pub fn settle_stopped(&mut self) {
        for (id, since) in std::mem::take(&mut self.stopping) {
            let Some(thread) = self.shell.threads.get(&id) else { continue };
            let runs = matches!(
                thread.status(),
                Status::Preparing | Status::Working | Status::Approval | Status::Input | Status::Action
            );
            if !runs {
                self.command("The thread could not be moved", json!({ "type": "thread.settle", "threadId": id }));
            } else if self.now - since < 10_000 {
                self.stopping.push((id, since));
            } else {
                self.say("The thread did not stop, so it was not moved to Archive.");
            }
        }
    }

    /// Whether what is typed or pasted now belongs to the message box: it has the keyboard, or nothing else
    /// has it and nothing lies over the box.
    pub fn box_takes_words(&self, ui: &Ui) -> bool {
        let focused = ui.memory(egui::Memory::focused);
        if focused.is_some() || self.is_nested() {
            return focused == Some(self.message_box());
        }
        let covered = self.renaming.is_some() || self.is_covered(ui.ctx());
        let hidden = self.choosing || self.views_cover_chat();
        !(covered || hidden || (self.terminals.shown && self.area == Area::Terminal))
    }

    /// Writing goes to the message box when nothing else takes it.
    fn catch_words(&mut self, ui: &Ui) {
        if ui.memory(|memory| memory.focused().is_some()) || !self.box_takes_words(ui) {
            return;
        }
        let asks = self.asks_question();
        let writes = ui.input(|input| {
            let is_word = |event: &egui::Event| match event {
                // Numbers choose the answers of a question.
                egui::Event::Text(text) => !(asks && text.bytes().all(|sign| sign.is_ascii_digit())),
                egui::Event::Paste(_) => true,
                _ => false,
            };
            input.events.iter().any(is_word)
        });
        if writes {
            self.words_go_to_box();
            let id = self.active_message_box();
            ui.memory_mut(|memory| memory.request_focus(id));
        }
    }

    pub fn toggle_pin(&mut self) {
        let Some(thread) = self.open_thread().cloned() else { return };
        let kind = if thread.pinned_at.is_some() { "thread.unpin" } else { "thread.pin" };
        self.command("The thread was not pinned", json!({ "type": kind, "threadId": thread.id }));
    }

    pub fn rename_open(&mut self) {
        if let Some(thread) = self.open_thread() {
            let (thread, text) = (thread.id.clone(), thread.title.clone());
            self.show_list();
            self.renaming = Some(Renaming { thread, text, started: false, tries: 0 });
        }
    }

    /// The thread after or before the open one in its group.
    pub fn neighbour(&self, step: isize) -> Option<String> {
        let project = self.project_id()?;
        let open = self.open_thread();
        let group = open.map_or(Group::Done, Thread::group);
        let threads = self.shell.in_group(&project, group);
        let place = threads.iter().position(|thread| Some(&thread.id) == self.open.as_ref());
        let count = threads.len() as isize;
        let next = place.map_or(0, |place| (place as isize + step).rem_euclid(count.max(1)));
        threads.get(next as usize).map(|thread| thread.id.clone())
    }

    pub fn step_tab(&mut self, step: isize) {
        let mut tabs: Vec<Option<String>> = vec![None];
        tabs.extend(self.stored.tabs.iter().map(|tab| Some(tab.id.clone())));
        let place = tabs.iter().position(|tab| *tab == self.stored.active).unwrap_or(0) as isize;
        let next = (place + step).rem_euclid(tabs.len() as isize) as usize;
        self.stored.one_project = true;
        self.show_tab(tabs.swap_remove(next));
    }

    /// The keys that work everywhere in the window.
    pub fn keys(&mut self, ui: &Ui) {
        if (self.tab_drag.is_some() || self.thread_drag.is_some())
            && ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape))
            && (self.cancel_tab_drag() || self.cancel_thread_drag())
        {
            return;
        }
        if self.renaming.is_none()
            && !self.search.open
            && self.sees_list()
            && !self.has_list()
            && !self.is_covered(ui.ctx())
            && ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape))
        {
            self.leave_list();
            return;
        }
        let covered = self.palette.open
            || self.file_picker.open
            || self.idea.open
            || self.new_project.is_some()
            || self.icon_picker.is_some()
            || self.update.open
            || self.enlarged.is_some()
            || self.sides.values().any(|side| side.enlarged.is_some());
        let writes = self.writes_shortcut();
        if self.question.is_some() || self.rewind.is_some() || self.renaming.is_some() || covered || writes {
            return;
        }
        // Escape cancels editing a queued message or replying before anything else handles it.
        if self.sheet.is_none()
            && !self.choosing
            && !self.search.open
            && self.find.is_none()
            && self.browser.find.is_none()
            && !self.menu.is_open()
            && !self.is_covered(ui.ctx())
            && !self.is_in_other_field(ui)
        {
            let key = self.draft_key();
            if self.stored.editing.contains_key(&key)
                && ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape))
            {
                self.end_edit(&key);
                self.composer.focus = true;
                return;
            }
            if self.stored.replies.contains_key(&key)
                && ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape))
            {
                self.stored.replies.remove(&key);
                self.composer.focus = true;
                return;
            }
        }
        #[cfg(target_os = "macos")]
        self.follow_menus(ui);
        self.run_shortcuts(ui);
        if self.sheet.is_some() {
            return;
        }
        self.launcher_keys(ui);
        self.catch_words(ui);
    }

    /// The chat wider or narrower, or the side chat beside it.
    pub fn widen_chat(&mut self, step: f32) {
        if self.column().is_some() && !self.browser_shown() {
            self.widen_column(self.column_width, step);
        } else {
            let width = self.stored.chat_width.unwrap_or(self.usual_chat) + step;
            self.stored.chat_width = Some(width.clamp(280.0, 1200.0));
        }
    }
}
