//! Answering one reply in particular, and going back to an earlier message to change it.

use crate::app::{App, Topic};
use crate::bar::{icon_button, square};
use crate::composer::{button, take_shortcut};
use crate::minimap::plain;
use crate::model::Item;
use crate::theme::{self, Icon, icons, sm, tint, xs};
use eframe::egui::{self, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};

/// How much of a reply goes along with an answer to it, and how much of that is its name.
const OPENING: usize = 300;
const LABEL: usize = 64;
/// How much of the text around the words helps to find them again.
const AROUND: usize = 32;
/// The part of a link that names something the message talks about.
const REFERENCE: &str = "t3-context://v1/";

/// The end of the first `most` UTF-16 units of a text, which is how the server counts.
fn cut(text: &str, most: usize) -> usize {
    let mut units = 0;
    for (place, letter) in text.char_indices() {
        units += letter.len_utf16();
        if units > most {
            return place;
        }
    }
    text.len()
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The short id that the web app makes from the long one of a message, so that a reply to the same
/// response is the same reference in both.
fn context_id(message: &str) -> String {
    let id = format!("response_{message}");
    let plain = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '_' | '-');
    if id.chars().all(plain) && id.len() <= 128 {
        return id;
    }
    let (mut forward, mut back) = (0x811c_9dc5_u32, 0x9dc5_811c_u32);
    let letters: Vec<u16> = id.encode_utf16().collect();
    for (first, last) in letters.iter().zip(letters.iter().rev()) {
        forward = (forward ^ u32::from(*first)).wrapping_mul(0x0100_0193);
        back = (back ^ u32::from(*last)).wrapping_mul(0x0100_0193);
    }
    let words: Vec<&str> = id.split(|letter| !plain(letter)).filter(|word| !word.is_empty()).collect();
    let slug: String = words.join("-").trim_matches('-').chars().take(48).collect();
    format!("{slug}-{forward:08x}{back:08x}")
}

/// What the server needs to know about the reply that is answered.
pub fn record(environment: &str, thread: &str, message: &str, item: &str, text: &str) -> Value {
    let words = plain_all(text);
    let opening = words[..cut(&words, OPENING)].trim_end();
    let rest = &words[opening.len()..];
    let label: String = opening[..cut(opening, LABEL)].replace(['[', ']', '\\'], " ");
    let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
    json!({
        "version": 1, "kind": "response", "contextId": context_id(message), "label": label,
        "itemId": item,
        "citation": {
            "version": 1, "environmentId": environment, "threadId": thread, "messageId": message,
            "text": opening, "start": 0, "end": units(opening), "prefix": "", "suffix": rest[..cut(rest, AROUND)],
        },
    })
}

/// The text without Markdown and with single spaces, as a person sees it.
fn plain_all(text: &str) -> String {
    // A bit more than the opening is enough; the signs of Markdown take some of it.
    plain(text, OPENING * 3)
}

/// The message with the link in front that says which reply it answers.
pub fn with_reference(record: &Value, text: &str) -> String {
    let part = |name: &str| record[name].as_str().unwrap_or_default();
    format!("[{}]({REFERENCE}response/{}) {text}", part("label"), part("contextId"))
}

/// The reply a message answers, by its first words, and the message itself.
pub fn split_reference(text: &str) -> (Option<&str>, &str) {
    let found = text.strip_prefix('[').and_then(|rest| {
        let (label, rest) = rest.split_once("](")?;
        let rest = rest.strip_prefix(REFERENCE)?.strip_prefix("response/")?;
        let (_, rest) = rest.split_once(')')?;
        Some((Some(label), rest.trim_start()))
    });
    found.unwrap_or((None, text))
}

/// A message as it reads: what it refers to by its name, without the address behind it.
pub fn without_reference(text: &str) -> String {
    split_reference(text).1.to_owned()
}

/// Going back to before a message waits for a yes.
pub struct Rewind {
    thread: String,
    text: String,
    files: Vec<Value>,
    /// What the message names, such as a comment on a line.
    records: Vec<Value>,
    scope: String,
    checkpoint: String,
    /// The files can go back too: the thread works in a folder of its own, and it was kept.
    with_files: bool,
}

impl App {
    /// The snapshot from before the turn that this message began.
    fn snapshot_before(&self, item: usize) -> Option<&Value> {
        let item = &self.conversation.items[item];
        let run = self.conversation.runs.get(item.run_id.as_ref()?)?;
        if run.user_message_id.is_none() || run.user_message_id != item.message_id || run.is_live() {
            return None;
        }
        self.conversation.snapshot_after(run.ordinal - 1)
    }

    pub fn can_rewind(&self, item: usize) -> bool {
        let account = self.config.provider(&self.conversation.thread.provider_instance_id);
        account.is_none_or(|account| account["supportsConversationRollback"] != false)
            && self.snapshot_before(item).is_some()
    }

    pub fn ask_rewind(&mut self, item: usize) {
        if self.ui_busy() {
            self.say("Stop the reply before you go back to an earlier message.");
            return;
        }
        let Some(snapshot) = self.snapshot_before(item) else { return };
        let text = |name: &str| snapshot[name].as_str().unwrap_or_default().to_owned();
        let kept = snapshot["status"] == "ready" && snapshot["conversationOnly"] != true;
        let entry = &self.conversation.items[item];
        let Some(thread) = self.open.clone() else { return };
        self.rewind = Some(Rewind {
            thread,
            text: entry.text.clone(),
            files: entry.more.get("attachments").and_then(Value::as_array).cloned().unwrap_or_default(),
            records: entry.more.get("context").and_then(|it| it["records"].as_array()).cloned().unwrap_or_default(),
            scope: text("scopeId"),
            checkpoint: text("id"),
            with_files: kept && self.conversation.thread.worktree_path.is_some(),
        });
    }

    fn go_back(&mut self, rewind: Rewind, files_too: bool) {
        let thread = rewind.thread;
        let command = json!({
            "type": "checkpoint.rollback", "commandId": crate::app::new_id(), "threadId": thread,
            "scopeId": rewind.scope, "checkpointId": rewind.checkpoint, "restoreFiles": files_too,
        });
        let topic = Topic::Rewound { thread, text: rewind.text, files: rewind.files, records: rewind.records };
        self.ask("orchestration.dispatchCommand", command, topic);
    }

    /// The message is out of the conversation, so its words and files are in the box again.
    pub fn rewound(&mut self, thread: &str, text: &str, files: Vec<Value>, records: Vec<Value>) {
        let (answered, words) = split_reference(text);
        for record in records {
            let Some(id) = record["contextId"].as_str().map(str::to_owned) else { continue };
            if record["kind"] == "response" && answered.is_some() {
                self.stored.replies.insert(thread.to_owned(), record);
            } else {
                self.stored.records.insert(id, record);
            }
        }
        let draft = self.stored.draft(thread);
        let both = if draft.trim().is_empty() { words.to_owned() } else { format!("{words}\n\n{draft}") };
        self.stored.set_draft(thread, both);
        for file in files {
            self.bring_back(thread, file);
        }
        // The person may write somewhere else by now.
        if self.open.as_deref() == Some(thread) {
            self.composer.focus = true;
        }
    }

    pub fn rewind_window(&mut self, ui: &mut Ui) {
        let Some(rewind) = &self.rewind else { return };
        let with_files = rewind.with_files;
        let mut answer = None;
        if ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape)) {
            answer = Some(None);
        }
        let modal = egui::Modal::new(egui::Id::unique("rewind")).frame(theme::frame(16));
        let shown = modal.backdrop_color(crate::palette::scrim()).show(ui.ctx(), |ui| {
            let wide = crate::room::width(ui.ctx(), 510.0);
            let painter = ui.painter().clone();
            let about = "Rewind chat to before this message. Your prompt and attachments return to the composer. “Revert files too” also undoes your own edits.";
            let about = sm(theme::muted()).wrap(&painter, about, wide - 48.0);
            let (rect, _) = ui.allocate_exact_size(vec2(wide, 148.5 + about.size().y), Sense::hover());
            sm(theme::text()).size(20.0, 27.5).weight(600.0).label(ui, rect.min + vec2(24.0, 24.0), "Edit from here?");
            theme::label(ui, rect.min + vec2(24.0, 59.5), about, theme::muted());
            let foot = rect.with_min_y(rect.bottom() - 65.0);
            let round = egui::CornerRadius { sw: 16, se: 16, ..egui::CornerRadius::ZERO };
            painter.rect_filled(foot, round, tint(theme::text(), 0.02));
            theme::rule(&painter, foot.left(), foot.right(), foot.top(), theme::border());
            let line = |right: f32, width: f32| {
                Rect::from_min_size(pos2(rect.right() - right - width, foot.top() + 17.0), vec2(width, 32.0))
            };
            if button(ui, line(24.0, 193.4), "Revert and keep changes", "keep", true).clicked() {
                answer = Some(Some(false));
            }
            let files = line(225.5, 124.4);
            let color = if with_files { theme::error_text() } else { theme::muted() };
            theme::fill(&painter, files, 8.0, theme::popup_control());
            let words = sm(color).weight(500.0).lay(&painter, "Revert files too", 124.0);
            painter.galley(files.center() - words.size() / 2.0, words, color);
            let response = ui.interact(files, ui.scope_id().with("files too"), Sense::click());
            crate::keyboard::ring(&painter, &response, 8.0);
            if !with_files {
                response.on_hover_text("Only a thread with a worktree of its own can take its files back.");
            } else if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                answer = Some(Some(true));
            }
            let cancel = button(ui, line(357.8, 70.5), "Cancel", "cancel", false);
            crate::keyboard::begin_at(ui, &cancel);
            if cancel.clicked() {
                answer = Some(None);
            }
        });
        if answer.is_none() && shown.backdrop_response.clicked() {
            answer = Some(None);
        }
        match answer {
            Some(Some(files_too)) => {
                if let Some(rewind) = self.rewind.take() {
                    self.go_back(rewind, files_too);
                }
            }
            Some(None) => self.rewind = None,
            None => {}
        }
    }

    /// The next message of this thread answers this reply.
    pub fn reply_to(&mut self, item: usize) {
        let entry = &self.conversation.items[item];
        let (Some(thread), Some(message)) = (&self.open, &entry.message_id) else { return };
        let record = record(&self.config.environment, thread, message, &entry.id, &entry.text);
        self.stored.replies.insert(self.draft_key(), record);
        self.composer.focus = true;
    }

    /// What the next message answers, in a strip on top of the message box.
    pub fn reply_strip(&mut self, ui: &mut Ui, frame: Rect) {
        let key = self.draft_key();
        let Some(record) = self.stored.replies.get(&key) else { return };
        let label = record["label"].as_str().unwrap_or_default().to_owned();
        let item = record["itemId"].as_str().unwrap_or_default().to_owned();
        let (strip, cross) = strip(ui, frame, icons::REPLY, "Cancel reply");
        let painter = ui.painter().clone();
        let line = strip.top() + 8.0;
        let x = strip.left() + 32.0;
        let end = x + xs(theme::text()).weight(500.0).at(&painter, pos2(x, line), "Replying to") + 4.0;
        let room = strip.right() - 40.0 - end;
        let words = xs(theme::muted()).lay(&painter, &label, room);
        let place = Rect::from_min_size(pos2(end, line), words.size());
        let response = ui.interact(place, ui.scope_id().with("replying to"), Sense::click());
        let color = crate::motion::near(ui, &response, theme::muted(), theme::text());
        painter.galley_with_override_text_color(place.min, words, color);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.timeline.goto = Some(item);
        }
        if cross {
            self.stored.replies.remove(&key);
        }
    }

    /// The message that this one answers, as its own notes say.
    fn answered_by(&self, item: usize) -> Option<String> {
        let records = self.conversation.items[item].more.get("context")?["records"].as_array()?;
        let record = records.iter().find(|record| record["kind"] == "response")?;
        let id = record["citation"]["messageId"].as_str().or(record["itemId"].as_str())?;
        Some(id.to_owned())
    }

    /// The first words of the answered reply, at the top of a message. A click goes to that reply.
    pub fn quote(&mut self, ui: &mut Ui, place: Rect, label: &str, of: usize) {
        let painter = ui.painter().clone();
        // A side chat has nothing blue below it, on which black could be seen.
        let ground = if self.is_side { tint(theme::text(), 0.07) } else { tint(theme::text(), 0.09) };
        theme::fill(&painter, place, 8.0, ground);
        let response = ui.interact(place, ui.scope_id().with(("quote", of)), Sense::click());
        let color = crate::motion::near(ui, &response, theme::muted(), theme::text());
        sm(color).within(&painter, place.min + vec2(10.0, 6.0), label, place.width() - 20.0);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            if let Some(id) = self.answered_by(of) {
                let there = |item: &Item| item.id == id || item.message_id.as_ref() == Some(&id);
                // A reply that is further up is loaded first.
                if self.conversation.items.iter().any(there) || self.conversation.history.is_some() {
                    self.timeline.goto = Some(id);
                } else {
                    self.say("The answered reply is not in this thread.");
                }
                return;
            }
            let earlier = self.conversation.items[..of].iter().rev();
            let mut replies = earlier.filter(|item| item.kind == "assistant_message");
            let found = replies.find(|item| {
                let words = plain_all(&item.text);
                let words: String = words.replace(['[', ']', '\\'], " ");
                words.split_whitespace().collect::<Vec<_>>().join(" ").starts_with(label)
            });
            match found.map(|item| item.id.clone()) {
                Some(id) => self.timeline.goto = Some(id),
                None => self.say("The answered reply is further up. Scroll up to load it."),
            }
        }
    }
}

/// How high the strip on top of the message box is.
pub const STRIP: f32 = 34.0;

/// The strip on top of the message box, with a sign and a cross. Gives its place and whether the cross was used.
pub fn strip(ui: &Ui, frame: Rect, icon: Icon, end: &str) -> (Rect, bool) {
    let strip = Rect::from_min_max(frame.min + vec2(22.0, -STRIP), pos2(frame.right() - 22.0, frame.top()));
    let painter = ui.painter();
    let round = egui::CornerRadius { nw: 16, ne: 16, ..egui::CornerRadius::ZERO };
    painter.rect_filled(strip, round, theme::popup_card());
    painter.rect_stroke(strip, round, egui::Stroke::new(1.0, tint(theme::text(), 0.05)), egui::StrokeKind::Inside);
    icon.at(painter, strip.min + vec2(10.0, 10.0), 12.0, theme::muted());
    let cross = square(strip.right() - 27.0, strip.top() + 4.0, 24.0);
    (
        strip,
        crate::bar::icon_control(ui, cross, end, icons::X, 14.0, theme::muted())
            .on_hover_text(format!("{end} (Esc)"))
            .clicked(),
    )
}

/// A small button with an icon below a message, with the words of the web app as its hint.
pub fn small_button(ui: &Ui, at: egui::Pos2, words: &str, icon: Icon) -> bool {
    icon_button(ui, square(at.x, at.y, 24.0), words, icon, 12.0, theme::muted()).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_has_the_id_of_the_web_app() {
        let message = "message:provider:claudeAgent:native-item:msg_753cff7c6ac3453198223611%3Atext%3A0";
        assert_eq!(context_id(message), "response_message-provider-claudeAgent-native-ite-6eb49f085e03bc6b");
        assert_eq!(context_id("m"), "response_m");
    }

    #[test]
    fn an_answer_names_the_reply_as_the_web_app_does() {
        let text = "You said: **Thanks**, and one more [thing] about pineapples";
        let record = record("e", "t", "message:x%3A0", "turn-item:x", text);
        assert_eq!(record["citation"]["text"], "You said: Thanks, and one more [thing] about pineapples");
        assert_eq!(record["citation"]["end"], 55);
        assert_eq!(record["label"], "You said: Thanks, and one more thing about pineapples");
        let id = record["contextId"].as_str().unwrap();
        assert!(id.len() <= 128 && id.chars().all(|it| it.is_ascii_alphanumeric() || it == '_' || it == '-'));
        let sent = with_reference(&record, "Say that again");
        assert_eq!(split_reference(&sent), (record["label"].as_str(), "Say that again"));
        assert_eq!(split_reference("[a](https://b.c) d"), (None, "[a](https://b.c) d"));
    }

    #[test]
    fn long_replies_are_cut_between_letters() {
        let long = "😀".repeat(400);
        let record = record("e", "t", "m", "i", &long);
        assert_eq!(record["citation"]["end"], 300);
        assert_eq!(units(record["label"].as_str().unwrap()), 64);
        assert_eq!(units(record["citation"]["suffix"].as_str().unwrap()), 32);
    }
}
