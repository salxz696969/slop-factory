//! What was typed and has not arrived yet, with all that belongs to it. It goes along with a message as one
//! piece, comes back as one piece when the message fails, and moves as one piece when a window closes.

use crate::app::{App, Topic};
use crate::attach::{Attached, Kept};
use crate::edit::{Edit, from_earlier, path_in};
use crate::model::ModelSelection;
use crate::stored::Stored;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// So long a closing window waits for the answers to what was sent last.
const LAST_ANSWERS: Duration = Duration::from_millis(1500);

/// A message that waits for its turn and is being changed in the box.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Editing {
    pub run: String,
    /// What was in the box before. It comes back afterwards.
    pub before: String,
}

/// What was picked and typed for the questions of one request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answers {
    /// The options or the own words, by question.
    pub picked: BTreeMap<String, BTreeSet<String>>,
    /// The question on the screen.
    pub question: usize,
    /// The question that is only one line, so that the text above can be read.
    #[serde(skip)]
    pub small: Option<usize>,
    /// They are on their way.
    #[serde(skip)]
    pub sent: bool,
}

fn answers_of(thread: &str) -> String {
    format!("answer:{thread}:")
}

/// The name under which the answers to a request are kept, and the words typed for the question on the
/// screen. So the draft of the thread does not become an answer.
pub fn answer_key(thread: &str, request: &str) -> String {
    answers_of(thread) + request
}

/// A message on its way, as it was in the box.
#[derive(Default)]
pub struct Unsent {
    pub text: String,
    pub files: Vec<Attached>,
    /// The reply it answers.
    pub reply: Option<Value>,
    /// What the text names, by the id in its link.
    pub records: Vec<(String, Value)>,
    /// What was chosen for a new thread.
    pub model: Option<ModelSelection>,
    pub mode: Option<String>,
    pub worktree: Option<String>,
}

/// The same in the file of the window, for a start after the program ended before an answer came.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UnderWay {
    draft: String,
    text: String,
    pub files: Vec<Kept>,
    reply: Option<Value>,
    records: Vec<(String, Value)>,
    model: Option<ModelSelection>,
    mode: Option<String>,
    worktree: Option<String>,
    /// The files on the server of a message that the thread goes back to.
    earlier: Option<Vec<Value>>,
}

impl UnderWay {
    fn of(draft: &str, unsent: &Unsent) -> UnderWay {
        UnderWay {
            draft: draft.to_owned(),
            text: unsent.text.clone(),
            files: unsent.files.iter().filter_map(Attached::kept).collect(),
            reply: unsent.reply.clone(),
            records: unsent.records.clone(),
            model: unsent.model.clone(),
            mode: unsent.mode.clone(),
            worktree: unsent.worktree.clone(),
            earlier: None,
        }
    }
}

impl Unsent {
    /// What the agent gets to know besides the text.
    pub fn context(&self) -> Option<Value> {
        let records: Vec<&Value> = self.reply.iter().chain(self.records.iter().map(|(_, record)| record)).collect();
        (!records.is_empty()).then(|| json!({ "version": 1, "records": records }))
    }
}

/// Whether a text names a record by its link.
pub fn names(text: &str, id: &str) -> bool {
    text.contains(&format!("/{id})"))
}

/// Puts one entry of `from` into `to`, or takes it out when it is not there.
fn copy_entry<T: Clone + PartialEq>(to: &mut BTreeMap<String, T>, from: &BTreeMap<String, T>, key: &str) {
    match from.get(key) {
        Some(value) if to.get(key) == Some(value) => {}
        Some(value) => drop(to.insert(key.to_owned(), value.clone())),
        None => drop(to.remove(key)),
    }
}

impl Stored {
    pub fn draft(&self, key: &str) -> &str {
        self.drafts.get(key).map(String::as_str).unwrap_or_default()
    }

    pub fn set_draft(&mut self, key: &str, text: String) {
        if text.is_empty() {
            self.drafts.remove(key);
        } else {
            self.drafts.insert(key.to_owned(), text);
        }
    }

    /// Brings words back into a box. What was typed there meanwhile stays in front of them, as in the web app.
    /// While a waiting message is changed there, they join what comes back after it.
    pub fn put_text(&mut self, key: &str, text: &str) {
        let now = match self.editing.get(key) {
            Some(editing) => &editing.before,
            None => self.draft(key),
        };
        if text.trim().is_empty() || now == text {
            return;
        }
        let both = if now.trim().is_empty() { text.to_owned() } else { format!("{now}\n\n{text}") };
        match self.editing.get_mut(key) {
            Some(editing) => editing.before = both,
            None => self.set_draft(key, both),
        }
    }

    /// Takes over all that was not sent in another window. Nothing of either side is lost.
    pub fn take_unsent(&mut self, other: &mut Stored) {
        self.records.append(&mut other.records);
        self.aside.append(&mut other.aside);
        for (key, answers) in std::mem::take(&mut other.answers) {
            let own = self.answers.entry(key).or_default();
            own.question = own.question.max(answers.question);
            for (question, picked) in answers.picked {
                let known = own.picked.entry(question).or_default();
                if known.is_empty() {
                    *known = picked;
                }
            }
        }
        for (key, files) in std::mem::take(&mut other.restoring) {
            let own = self.restoring.entry(key).or_default();
            for file in files {
                if !own.iter().any(|one| one["id"] == file["id"]) {
                    own.push(file);
                }
            }
        }
        for (key, editing) in std::mem::take(&mut other.editing) {
            if self.draft(&key).trim().is_empty() && !self.editing.contains_key(&key) {
                self.set_draft(&key, other.drafts.remove(&key).unwrap_or_default());
                self.editing.insert(key, editing);
            } else {
                self.put_text(&key, &editing.before);
            }
        }
        for (key, record) in std::mem::take(&mut other.replies) {
            self.put_reply(&key, record);
        }
        for (key, text) in std::mem::take(&mut other.drafts) {
            self.put_text(&key, &text);
        }
    }

    /// The next message of a thread answers this reply. If it answers another one already, the text names this one.
    fn put_reply(&mut self, key: &str, record: Value) {
        match self.replies.get(key) {
            Some(known) if *known != record => {
                let named = crate::replies::with_reference(&record, "");
                let id = record["contextId"].as_str().unwrap_or_default().to_owned();
                self.records.insert(id, record);
                self.put_text(key, &named);
            }
            _ => drop(self.replies.insert(key.to_owned(), record)),
        }
    }

    /// Makes what is not sent in one thread the same as in another state of the window.
    pub fn copy_unsent(&mut self, other: &Stored, key: &str) {
        copy_entry(&mut self.drafts, &other.drafts, key);
        copy_entry(&mut self.replies, &other.replies, key);
        copy_entry(&mut self.editing, &other.editing, key);
        copy_entry(&mut self.restoring, &other.restoring, key);
        let prefix = answers_of(key);
        let keys = self.drafts.keys().chain(self.answers.keys()).chain(other.drafts.keys()).chain(other.answers.keys());
        let keys: BTreeSet<String> = keys.filter(|key| key.starts_with(&prefix)).cloned().collect();
        for key in keys {
            copy_entry(&mut self.drafts, &other.drafts, &key);
            copy_entry(&mut self.answers, &other.answers, &key);
        }
        let before = self.editing.get(key).map(|editing| editing.before.as_str()).unwrap_or_default();
        let text = self.draft(key);
        let named = other.records.iter().filter(|(id, _)| names(text, id) || names(before, id));
        let named: Vec<_> = named.map(|(id, record)| (id.clone(), record.clone())).collect();
        for (id, record) in named {
            self.records.entry(id).or_insert(record);
        }
    }

    /// The records that a text names by their links.
    pub fn named_in(&self, text: &str) -> Vec<(String, Value)> {
        let named = self.records.iter().filter(|(id, _)| names(text, id));
        named.map(|(id, record)| (id.clone(), record.clone())).collect()
    }

    /// Requests that are not open any more need no answers. Words that were typed for them go to the draft.
    pub fn end_answers(&mut self, thread: &str, open: Option<&str>) {
        let prefix = answers_of(thread);
        let over = |key: &String| key.starts_with(&prefix) && Some(key.as_str()) != open;
        self.answers.retain(|key, _| !over(key));
        let words: Vec<String> = self.drafts.keys().filter(|key| over(key)).cloned().collect();
        for key in words {
            let text = self.drafts.remove(&key).unwrap_or_default();
            self.put_text(thread, &text);
        }
    }

    /// Records that no text names any more go.
    pub fn drop_old_records(&mut self) {
        let texts = || self.drafts.values().chain(self.editing.values().map(|editing| &editing.before));
        let unused: Vec<String> =
            self.records.keys().filter(|id| !texts().any(|text| text.contains(id.as_str()))).cloned().collect();
        for id in unused {
            self.records.remove(&id);
        }
    }
}

impl App {
    /// Takes all of a draft out of the box to send it. `text` is the part of it that is sent.
    pub fn take_draft(&mut self, key: &str, text: &str) -> Unsent {
        let whole = self.stored.drafts.remove(key).unwrap_or_default();
        Unsent {
            records: self.stored.named_in(&whole),
            text: text.to_owned(),
            files: self.attachments.take(key),
            reply: self.stored.replies.remove(key),
            ..Unsent::default()
        }
    }

    /// What is in one box goes into another.
    pub fn move_draft(&mut self, from: &str, to: &str) {
        let text = self.stored.drafts.remove(from).unwrap_or_default();
        self.stored.put_text(to, &text);
        if let Some(reply) = self.stored.replies.remove(from) {
            self.stored.put_reply(to, reply);
        }
        let files = self.attachments.take(from);
        self.take_files_over(to, files);
    }

    /// What did not arrive comes back into its box, wherever that is now.
    pub fn put_back(&mut self, key: &str, unsent: Unsent) {
        if let Some(side) = self.sides.get_mut(key) {
            return side.put_back(key, unsent);
        }
        let types_on = !self.stored.draft(key).trim().is_empty();
        self.stored.records.extend(unsent.records);
        if let Some(reply) = unsent.reply {
            if types_on && !self.stored.replies.contains_key(key) {
                // The newer words are no answer to it.
                let named = crate::replies::with_reference(&reply, &unsent.text);
                self.stored.records.insert(reply["contextId"].as_str().unwrap_or_default().to_owned(), reply);
                self.stored.put_text(key, &named);
            } else {
                self.stored.put_text(key, &unsent.text);
                self.stored.put_reply(key, reply);
            }
        } else {
            self.stored.put_text(key, &unsent.text);
        }
        if types_on && self.box_key() == key {
            // The person goes on where they are.
            self.composer.last = self.stored.draft(key).to_owned();
        }
        self.composer.put_choices(key, unsent.model, unsent.mode, unsent.worktree);
        self.send_files_again(key, unsent.files);
    }

    /// All that is out of its box and may still have to come back, the oldest first.
    fn under_way(&self) -> Vec<UnderWay> {
        let mut asked: Vec<_> = self.topics.iter().collect();
        asked.sort_by_key(|(id, _)| **id);
        let asked = asked.into_iter().filter_map(|(_, asked)| match &asked.topic {
            Topic::Sent { draft, unsent, .. } => Some(UnderWay::of(draft, unsent)),
            Topic::Declined { thread, unsent } => Some(UnderWay::of(thread, unsent)),
            Topic::Side { parent, unsent, .. } => Some(UnderWay::of(parent, unsent)),
            Topic::Rewound { thread, text, files, records } => Some(UnderWay {
                draft: thread.clone(),
                text: text.clone(),
                records: records.iter().map(|record| (String::new(), record.clone())).collect(),
                earlier: Some(files.clone()),
                ..UnderWay::default()
            }),
            _ => None,
        });
        let held = self.composer.held().map(|(thread, unsent)| UnderWay::of(thread, unsent));
        let runs = self.runs.typed().map(|(draft, text)| UnderWay { draft, text, ..UnderWay::default() });
        let sides = self.sides.values().flat_map(|side| side.under_way());
        let is_something = |one: &UnderWay| !(one.text.is_empty() && one.files.is_empty() && one.reply.is_none());
        asked.chain(held).chain(runs).chain(sides).filter(is_something).collect()
    }

    /// Writes down what is not sent, also in the side chats, so that the next start has it.
    pub fn note_unsent(&mut self) {
        for (id, side) in &mut self.sides {
            side.note_unsent();
            self.stored.copy_unsent(&side.stored, id);
        }
        // Before that, the notes of the last time are all there is.
        if !self.brought {
            return;
        }
        self.stored.idea.clone_from(&self.idea.text);
        let mut files = self.attachments.kept();
        for side in self.sides.values() {
            files.extend(side.attachments.kept());
        }
        self.stored.files = files;
        self.stored.under_way = self.under_way();
        let changed = self.edits.iter().filter(|(_, edit)| edit.is_changed());
        self.stored.edits = changed.map(|(place, edit)| (place.clone(), edit.unsaved())).collect();
    }

    /// Changed files and attached ones of the last time are there again.
    pub fn bring_unsent(&mut self) {
        if std::mem::replace(&mut self.brought, true) {
            return;
        }
        if self.idea.text.is_empty() {
            self.idea.text.clone_from(&self.stored.idea);
        }
        for (key, files) in std::mem::take(&mut self.stored.files) {
            for Kept { name, path, own } in files {
                self.attach_kept(&key, name, path, own);
            }
        }
        for one in std::mem::take(&mut self.stored.under_way) {
            // Nobody knows whether it arrived.
            self.say("The program ended while a message was on its way. It is in its box again, and may have arrived already.");
            let UnderWay { draft, text, files, reply, records, model, mode, worktree, earlier } = one;
            if let Some(earlier) = earlier {
                self.rewound(&draft, &text, earlier, records.into_iter().map(|(_, record)| record).collect());
                continue;
            }
            self.put_back(&draft, Unsent { text, files: Vec::new(), reply, records, model, mode, worktree });
            for Kept { name, path, own } in files {
                self.attach_kept(&draft, name, path, own);
            }
        }
        let edits = std::mem::take(&mut self.stored.edits).into_iter();
        self.stored.edits = edits.map(|(place, unsaved)| (from_earlier(place), unsaved)).collect();
        for (place, unsaved) in &self.stored.edits {
            self.edits.entry(place.clone()).or_insert_with(|| Edit::from_unsaved(unsaved));
        }
        if let Some(place) = self.stored.edits.keys().next() {
            let name = path_in(place).to_owned();
            let others = match self.stored.edits.len() - 1 {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            self.say(format!("{name}{others} has changes from last time that are not saved. Open it to save them."));
        }
    }

    /// Takes over what was not sent or saved in a window that closes.
    pub fn adopt(&mut self, other: &mut App) {
        // It may have closed before it was connected, with all of the last time still in its notes.
        other.bring_unsent();
        for (place, edit) in std::mem::take(&mut other.edits) {
            match self.edits.get(&place).filter(|own| own.is_changed()).map(Edit::unsaved) {
                Some(own) if edit.is_changed() && own != edit.unsaved() => self.put_aside(&place, &edit),
                None if edit.is_changed() => drop(self.edits.insert(place, edit)),
                _ => {}
            }
        }
        let idea = std::mem::take(&mut other.idea.text);
        if self.idea.text.trim().is_empty() {
            self.idea.text = idea;
        } else if !idea.trim().is_empty() && idea != self.idea.text {
            self.idea.text = format!("{}\n\n{idea}", self.idea.text);
        }
        other.stored.idea.clear();
        other.stored.files.clear();
        other.stored.under_way.clear();
        other.stored.edits.clear();
        // An open side chat has its own state, which is copied over the notes of this window.
        for (id, side) in &mut self.sides {
            let mut part = Stored::default();
            part.copy_unsent(&other.stored, id);
            other.stored.copy_unsent(&Stored::default(), id);
            side.stored.take_unsent(&mut part);
            side.take_files_over(id, other.attachments.take(id));
            side.fetch_restoring();
        }
        for (key, files) in other.attachments.take_all() {
            self.take_files_over(&key, files);
        }
        self.stored.take_unsent(&mut other.stored);
        self.adopt_float(other);
        self.stored.browser.adopt(&mut other.stored.browser);
        self.fetch_restoring();
    }

    /// A file was changed in two windows, and only one text can be in its editor. The other goes into a file.
    fn put_aside(&mut self, place: &str, edit: &Edit) {
        self.stored.aside.push((place.to_owned(), edit.unsaved()));
        self.write_aside();
        if !self.stored.aside.is_empty() {
            let path = path_in(place);
            self.say(format!(
                "{path} was changed in two windows. The text of the closed one could not be written down yet, and it is tried again."
            ));
        }
    }

    /// Writes the texts of closed windows into files of their own. Each stays here until that worked.
    pub fn write_aside(&mut self) {
        let folder = self.stored.folder.join("unsaved");
        for (place, unsaved) in std::mem::take(&mut self.stored.aside) {
            let path = path_in(&place);
            let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
            let file = folder.join(format!("{}-{name}", crate::app::new_id()));
            let contents = Edit::from_unsaved(&unsaved).contents();
            match std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&file, contents)) {
                Ok(()) => self.say(format!(
                    "{path} was changed in two windows. The text of the closed one is in {}.",
                    file.display()
                )),
                Err(_) => {
                    let _ = std::fs::remove_file(&file);
                    self.stored.aside.push((place, unsaved));
                }
            }
        }
    }

    /// Something the person wrote is on its way, and must come back if it does not arrive.
    pub fn waits(&self) -> bool {
        self.topics.values().any(|asked| asked.topic.holds_text())
    }

    /// Waits a moment for the last answers. What gets none counts as not arrived.
    pub fn settle(&mut self) {
        let end = Instant::now() + LAST_ANSWERS;
        while self.waits() {
            let left = end.saturating_duration_since(Instant::now());
            let Some(Ok(event)) = self.client.as_ref().map(|client| client.events.recv_timeout(left)) else { break };
            self.take_event(event);
        }
        self.give_up(Topic::holds_text, crate::client::LOST);
        // Commands end with the window that runs them.
        for (key, text) in self.runs.take_all() {
            self.put_back(&key, Unsent { text, ..Unsent::default() });
        }
    }

    /// Ends requests that nobody will answer any more.
    pub fn give_up(&mut self, which: impl Fn(&Topic) -> bool, why: &str) {
        let waiting: Vec<u64> =
            self.topics.iter().filter(|(_, asked)| which(&asked.topic)).map(|(id, _)| *id).collect();
        for id in waiting {
            self.finish(id, Err(why.to_owned()));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::App;
    use crate::app::fake::window;
    use crate::edit::{Edit, place_of};

    fn changed(text: &str) -> Edit {
        let unsaved = serde_json::json!({ "text": text, "saved": "old" });
        Edit::from_unsaved(&serde_json::from_value(unsaved).unwrap())
    }

    #[test]
    fn a_closed_window_leaves_its_words_to_an_open_side_chat() {
        let (mut first, _one) = window();
        let (mut side, _side) = window();
        side.is_side = true;
        side.stored.set_draft("a", "in the side chat".into());
        first.sides.insert("a".into(), Box::new(side));
        let (mut second, _two) = window();
        second.stored.set_draft("a", "in the other window".into());
        second.stored.set_draft("b", "of b".into());
        second.attach_picture(&eframe::egui::ColorImage::filled([2, 2], eframe::egui::Color32::RED));
        first.adopt(&mut second);
        first.note_unsent();
        let both = "in the side chat\n\nin the other window";
        assert_eq!((first.stored.draft("a"), first.sides["a"].stored.draft("a")), (both, both));
        assert_eq!(first.stored.draft("b"), "of b");
        assert!(first.sides["a"].has_files() && !first.has_files());
    }

    #[test]
    fn a_file_changed_in_two_windows_is_kept_until_it_is_written() {
        let folder = std::env::temp_dir().join(crate::app::new_id());
        // Something with this name is in the way, so the folder cannot be made.
        std::fs::write(&folder, "").unwrap();
        let place = place_of("/p", "a.txt");
        let with = |text: &str| {
            let (mut app, wire) = window();
            app.stored.folder.clone_from(&folder);
            app.edits.insert(place.clone(), changed(text));
            (app, wire)
        };
        let ((mut first, _one), (mut second, _two)) = (with("one"), with("two"));
        first.adopt(&mut second);
        assert_eq!(first.edits[&place].contents(), "one");
        let written = |app: &App| std::fs::read_dir(app.stored.folder.join("unsaved")).unwrap().count();
        first.write_aside();
        assert_eq!(first.stored.aside.len(), 1);
        std::fs::remove_file(&folder).unwrap();
        first.write_aside();
        assert_eq!((first.stored.aside.len(), written(&first)), (0, 1));
        first.write_aside();
        assert_eq!(written(&first), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
