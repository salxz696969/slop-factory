//! Live talk: the app says in plain words what the agent of the open chat does while it works, and which other chats
//! need the person. The server makes the lines from short notes (`rust/src/core/narration.rs`); `speech.rs` says them.
//! There is one for all windows, so that two never talk at once.

use crate::app::{App, Topic};
use crate::model::{Conversation, Item, Shell};
use crate::speech::Speech;
use crate::theme::{self, icons, sm, xs};
use eframe::egui::{self, Context, Rect, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};
use std::time::Duration;

pub const COMMAND: &str = "talk.toggle";

/// A line takes about four seconds to make, so the next one is asked for so long before the end of this one. That
/// leaves a pause of some seconds between them.
const AHEAD: i64 = 2_000;
/// So long an agent may work without writing before its actions are told instead.
const SILENT_WORK: i64 = 10_000;
/// A line that takes longer to make is about something old.
const LONGEST_WAIT: i64 = 30_000;
const LOOK_AGAIN: Duration = Duration::from_millis(500);

const ABOUT: &str = "Live says in a sentence what the agent of the open chat is doing, and sums up its reply. When it \
                     matters only says which chat is finished, failed or needs you, as Live does for the other chats. \
                     Each line of Live is a short question to the model for small texts.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Off,
    Matters,
    Live,
}

impl Mode {
    const ALL: [Mode; 3] = [Mode::Off, Mode::Matters, Mode::Live];

    fn name(self) -> &'static str {
        match self {
            Mode::Off => "Off",
            Mode::Matters => "When it matters",
            Mode::Live => "Live",
        }
    }

    /// As it stands in the settings.
    fn key(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Matters => "matters",
            Mode::Live => "live",
        }
    }

    fn of(settings: &Value) -> Mode {
        Mode::ALL.into_iter().find(|mode| settings["liveTalk"] == mode.key()).unwrap_or_default()
    }
}

/// A line that the server is asked for.
struct Asked {
    number: u64,
    at: i64,
    /// It sums up the reply, so it still counts when the run is over.
    last: bool,
}

#[derive(Default)]
pub struct Talk {
    speech: Speech,
    engine: engine::Engine,
    /// About other chats, in their order.
    news: VecDeque<String>,
    /// About the open chat. Only the newest is worth saying.
    line: Option<String>,
    asked: Option<Asked>,
    count: u64,
    thread: Option<String>,
    run: Option<String>,
    /// The entries that a line was asked for, and the failures of those.
    told: HashSet<String>,
    said: Vec<String>,
    quiet_since: i64,
}

/// What is new in a run, up to its last action: text with nothing after it can be the reply, which is summed up at the end.
#[derive(Debug, Default, PartialEq)]
struct Fresh {
    notes: Vec<String>,
    keys: Vec<String>,
    /// It holds words of the agent or a failure, and not only what it started.
    worth: bool,
}

/// Only the name of the program: the rest of a command can hold a secret.
fn program(input: &str) -> &str {
    let first = input.split_whitespace().find(|word| !word.contains('=')).unwrap_or_default();
    let name = first.rsplit(['/', '\\']).next().unwrap_or_default();
    let is_name = !name.is_empty() && name.chars().all(|letter| letter.is_alphanumeric() || "-_.".contains(letter));
    if is_name { name } else { "a command" }
}

fn action(item: &Item) -> Option<String> {
    let or = |text: &str, other: &str| if text.trim().is_empty() { other.to_owned() } else { text.trim().to_owned() };
    let title = item.title.as_deref().unwrap_or_default();
    Some(match item.kind.as_str() {
        "command_execution" => {
            let (about, input) = (item.field("description").trim(), item.field("input"));
            match about {
                // It is still being written, or it is the app that makes a folder ready.
                "" if input.is_empty() || input == "Preparing workspace" => return None,
                "" => format!("running {}", program(input)),
                about => about.to_owned(),
            }
        }
        "file_change" => {
            let name = item.field("fileName").rsplit(['/', '\\']).next().unwrap_or_default();
            format!(
                "{} {name}",
                if item.field("operation") == "create" { "creating the file" } else { "editing the file" }
            )
        }
        "file_search" => or(title, "searching the files"),
        "web_search" => or(title, "searching the web"),
        "dynamic_tool" => or(title, &or(item.field("toolName"), "a tool")),
        "subagent" => format!("a helper agent: {}", or(title, "no name")),
        _ => return None,
    })
}

fn fresh(conversation: &Conversation, run: &str, told: &HashSet<String>) -> Fresh {
    let mine = |item: &&Item| item.run_id.as_deref() == Some(run) && item.parent_item_id.is_none();
    let items: Vec<_> = conversation.items.iter().filter(mine).collect();
    let end = items.iter().rposition(|item| action(item).is_some()).map_or(0, |last| last + 1);
    let mut fresh = Fresh::default();
    for item in &items[..end] {
        let (new, failure) = (!told.contains(&item.id), format!("{} failed", item.id));
        if item.kind == "assistant_message" {
            if new && !item.streaming && !item.text.trim().is_empty() {
                fresh.notes.push(format!("Agent wrote: {}", item.text.trim()));
                fresh.keys.push(item.id.clone());
                fresh.worth = true;
            }
        } else if let Some(what) = action(item) {
            if new {
                fresh.notes.push(format!("Started: {what}"));
                fresh.keys.push(item.id.clone());
            }
            if item.status == "failed" && !told.contains(&failure) {
                fresh.notes.push(format!("FAILED: {what}"));
                fresh.keys.push(failure);
                fresh.worth = true;
            }
        }
    }
    fresh
}

/// The words of a notification as somebody says them.
fn spoken(title: &str, words: &str) -> String {
    let what = match words {
        "Finished" => "is finished",
        "Approval needed" => "needs your okay",
        "Question for you" => "has a question for you",
        "Usage limit reached" => "reached its usage limit",
        "Failed" => "failed",
        "Not finished" => "stopped before it was finished",
        "Plan ready" => "has a plan ready",
        _ => "needs you",
    };
    format!("{title} {what}.")
}

impl Talk {
    /// `app` is the window that the person works in.
    pub fn follow(&mut self, app: &mut App, ctx: &Context) {
        let mode = Mode::of(&app.config.settings);
        if mode == Mode::Off {
            if self.engine.is_kept() || self.speech.is_playing() || self.thread.is_some() {
                *self = Talk { count: self.count, ..Talk::default() };
            }
            return;
        }
        self.engine.keep();
        // Without a sound the words are still on the screen, so nothing is said about it.
        let _ = self.speech.poll(ctx);
        if mode == Mode::Live {
            self.follow_chat(app, ctx);
        }
        if self.speech.is_playing() {
            self.quiet_since = app.now;
            return;
        }
        // The person listens to a whole reply.
        if app.speech.is_playing() {
            return;
        }
        if let Some(line) = self.news.pop_front().or_else(|| self.line.take()) {
            let _ = self.speech.say(&line);
            app.last_spoken = Some(line);
        }
    }

    fn follow_chat(&mut self, app: &mut App, ctx: &Context) {
        if !app.conversation.loaded || app.open.is_none() {
            return;
        }
        if self.thread != app.open {
            // What was there before is known.
            self.told = app.conversation.items.iter().map(|item| item.id.clone()).collect();
            self.thread.clone_from(&app.open);
            self.run = None;
            self.forget_lines();
        }
        self.hear(app);
        let live = app.conversation.live_run().map(|run| run.id.clone());
        if let Some(run) = live {
            if self.run.as_ref() != Some(&run) {
                self.run = Some(run.clone());
                self.said.clear();
                self.forget_lines();
                self.quiet_since = app.now;
            }
            ctx.request_repaint_after(LOOK_AGAIN);
            self.tell(app, &run);
        } else if let Some(run) = self.run.take() {
            self.forget_lines();
            if app.conversation.runs.get(&run).is_some_and(|run| run.status == "completed") {
                self.sum_up(app, &run);
            }
        }
    }

    /// Also stops the line that is being said, because its chat or its work is over.
    fn forget_lines(&mut self) {
        self.asked = None;
        self.line = None;
        self.speech.stop();
    }

    fn hear(&mut self, app: &mut App) {
        if self.asked.as_ref().is_some_and(|asked| app.now - asked.at > LONGEST_WAIT) {
            self.asked = None;
        }
        let Some((number, line)) = app.talk_answer.take() else { return };
        let Some(asked) = self.asked.take_if(|asked| asked.number == number) else { return };
        self.quiet_since = app.now;
        if let Some(line) = line.filter(|_| asked.last || self.run.is_some()) {
            self.said.push(line.clone());
            self.line = Some(line);
        }
    }

    fn tell(&mut self, app: &mut App, run: &str) {
        if self.asked.is_some() || self.line.is_some() || self.speech.left().is_some_and(|left| left > AHEAD) {
            return;
        }
        let fresh = fresh(&app.conversation, run, &self.told);
        if fresh.notes.is_empty() || (!fresh.worth && app.now - self.quiet_since < SILENT_WORK) {
            return;
        }
        self.told.extend(fresh.keys);
        self.ask(app, run, &fresh.notes.join("\n"), false);
    }

    fn sum_up(&mut self, app: &mut App, run: &str) {
        let mine = |item: &&Item| item.run_id.as_deref() == Some(run) && item.kind == "assistant_message";
        let reply = app.conversation.items.iter().rfind(mine).map(|item| item.text.trim().to_owned());
        if let Some(reply) = reply.filter(|reply| !reply.is_empty()) {
            self.ask(app, run, &reply, true);
        }
    }

    fn ask(&mut self, app: &mut App, run: &str, notes: &str, last: bool) {
        let mine = |item: &&Item| item.run_id.as_deref() == Some(run) && item.kind == "user_message";
        let request = app.conversation.items.iter().find(mine).map_or("", |item| &item.text);
        let payload = json!({ "request": request, "said": self.said, "notes": notes, "finished": last });
        self.count += 1;
        self.asked = Some(Asked { number: self.count, at: app.now, last });
        app.ask("slop.sayLine", payload, Topic::Line(self.count));
    }

    /// Chats that are finished or need the person. The reply of the open one is summed up instead.
    pub fn tell_news(&mut self, news: &[(String, &'static str)], shell: &Shell, settings: &Value) {
        let mode = Mode::of(settings);
        if mode == Mode::Off {
            return;
        }
        for (id, words) in news {
            let open = mode == Mode::Live && self.thread.as_ref() == Some(id);
            let Some(thread) = shell.threads.get(id).filter(|_| !(open && *words == "Finished")) else { continue };
            self.news.push_back(spoken(if open { "This chat" } else { &thread.title }, words));
        }
    }
}

impl App {
    fn set_talk(&mut self, mode: Mode) {
        self.change_settings(json!({ "liveTalk": mode.key() }));
    }

    pub fn toggle_talk(&mut self) {
        let on = Mode::of(&self.config.settings) == Mode::Live;
        self.set_talk(if on { Mode::Off } else { Mode::Live });
        self.say(if on { "Live talk is off" } else { "Live talk is on" });
    }

    /// The speaker in the heading of the chat.
    pub fn talk_button(&mut self, ui: &mut Ui, place: Rect) {
        use crate::peek::Keyed;
        let on = Mode::of(&self.config.settings) == Mode::Live;
        let (words, icon, color) = match on {
            true => ("Turn live talk off", icons::VOLUME_2, theme::text()),
            false => ("Turn live talk on", icons::VOLUME_X, theme::muted()),
        };
        if crate::bar::icon_control(ui, place, words, icon, 16.0, color).keys(self, words, COMMAND).clicked() {
            self.log_command(COMMAND, None);
            self.toggle_talk();
        }
    }

    /// The card in the settings. Gives where it ends.
    pub fn talk_card(&mut self, ui: &mut Ui, left: f32, width: f32, top: f32) -> f32 {
        let painter = ui.painter().clone();
        icons::VOLUME_2.at(&painter, pos2(left + 16.0, top + 4.0), 16.0, theme::text());
        sm(theme::text()).size(16.0, 24.0).weight(600.0).label(ui, pos2(left + 40.0, top), "Live talk");
        let card = Rect::from_min_size(pos2(left, top + 36.0), vec2(width, 0.0));
        // The frame lies below the rest, and its height is known at the end.
        let frame = painter.add(egui::Shape::Noop);
        sm(theme::text()).weight(500.0).label(ui, pos2(card.left() + 17.0, card.top() + 12.0), "Say what agents do");
        let words = xs(theme::muted()).size(12.0, 18.0).wrap(&painter, ABOUT, card.width() - 290.0);
        let bottom = card.top() + 48.0 + words.size().y;
        theme::label(ui, pos2(card.left() + 17.0, card.top() + 35.0), words, theme::muted());
        let now = Mode::of(&self.config.settings);
        let place = Mode::ALL.iter().position(|mode| *mode == now).unwrap_or_default();
        let names = Mode::ALL.map(Mode::name);
        let chosen = crate::pages::segments(ui, card.right() - 16.0, card.top() + 12.0, &names, place, &[], &[]);
        if let Some(chosen) = chosen {
            self.set_talk(Mode::ALL[chosen]);
        }
        painter.set(frame, egui::epaint::RectShape::filled(card.with_max_y(bottom), 12.0, theme::popup_card()));
        bottom
    }
}

/// The program that turns words into sound. It takes seconds to start, so it stays while live talk is on. Without it
/// the computer's own voice speaks.
#[cfg(target_os = "macos")]
mod engine {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::process::{Child, Command, Stdio};
    use std::time::Duration;

    const WAIT: Duration = Duration::from_millis(300);

    #[derive(Default)]
    pub struct Engine {
        looked: bool,
        child: Option<Child>,
    }

    impl Engine {
        pub fn is_kept(&self) -> bool {
            self.looked
        }

        /// One that runs already, such as that of a Claude Code plugin, is used as it is.
        pub fn keep(&mut self) {
            if std::mem::replace(&mut self.looked, true) || cfg!(test) {
                return;
            }
            if is_there() {
                return;
            }
            let Some(home) = std::env::home_dir() else { return };
            let mut command = Command::new(home.join(".local/bin/pocket-tts"));
            command.args(["serve", "--host", "localhost", "--port", "8000"]);
            self.child = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok();
        }
    }

    /// Another program can have the same port on all addresses, as Docker does, so the answer has to be the right one.
    fn is_there() -> bool {
        let ask = || -> std::io::Result<String> {
            let mut stream = TcpStream::connect_timeout(&([127, 0, 0, 1], 8000).into(), WAIT)?;
            stream.set_read_timeout(Some(WAIT))?;
            stream.write_all(b"GET /health HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
            let mut answer = String::new();
            // What came before the connection ended or fell silent counts.
            let _ = stream.take(4_096).read_to_string(&mut answer);
            Ok(answer)
        };
        ask().is_ok_and(|answer| answer.contains(r#""status":"healthy""#))
    }

    impl Drop for Engine {
        fn drop(&mut self) {
            if let Some(mut child) = self.child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod engine {
    #[derive(Default)]
    pub struct Engine(bool);

    impl Engine {
        pub fn is_kept(&self) -> bool {
            self.0
        }

        pub fn keep(&mut self) {
            self.0 = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, kind: &str, more: Value) -> Item {
        let mut whole = json!({ "id": id, "runId": "run", "type": kind, "status": "completed" });
        whole.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value(whole).unwrap()
    }

    #[test]
    fn words_count_once_an_action_follows_them() {
        let mut conversation = Conversation::default();
        conversation.items.push(item("a", "assistant_message", json!({ "text": "I look at the tests." })));
        let told = HashSet::new();
        assert_eq!(fresh(&conversation, "run", &told), Fresh::default());
        // It is still being written.
        conversation.items.push(item("b", "command_execution", json!({ "status": "running" })));
        assert_eq!(fresh(&conversation, "run", &told), Fresh::default());
        conversation.items.pop();
        let secret = json!({ "input": "KEY=123 /usr/bin/curl -H 'key: 123'", "status": "failed" });
        conversation.items.push(item("b", "command_execution", secret));
        conversation.items.push(item("c", "assistant_message", json!({ "text": "This may be the reply." })));
        let found = fresh(&conversation, "run", &told);
        assert_eq!(found.notes, ["Agent wrote: I look at the tests.", "Started: running curl", "FAILED: running curl"]);
        assert!(found.worth);
        assert_eq!(fresh(&conversation, "run", &found.keys.into_iter().collect()), Fresh::default());
        assert_eq!(fresh(&conversation, "another", &told), Fresh::default());
    }

    #[test]
    fn a_failure_after_the_start_was_told_is_news() {
        let mut conversation = Conversation::default();
        conversation.items.push(item("b", "command_execution", json!({ "description": "Run the tests" })));
        let started = fresh(&conversation, "run", &HashSet::new());
        assert_eq!((started.notes.as_slice(), started.worth), (&["Started: Run the tests".to_owned()][..], false));
        conversation.items[0].status = "failed".into();
        let failed = fresh(&conversation, "run", &started.keys.into_iter().collect());
        assert_eq!((failed.notes.as_slice(), failed.worth), (&["FAILED: Run the tests".to_owned()][..], true));
    }

    #[test]
    fn the_settings_choose_and_nothing_means_off() {
        let modes = [json!({}), json!({ "liveTalk": "matters" }), json!({ "liveTalk": "live" })];
        assert_eq!(modes.map(|settings| Mode::of(&settings)), Mode::ALL);
    }
}
