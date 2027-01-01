//! The terminals below a conversation. The server runs the shells; this draws them and sends keys.

use crate::app::{App, Topic};
use crate::log::Area;
use crate::mouse::{self, Mouse};
use crate::panes::{self, Click, Wish};
use crate::theme::{self, rgb, sm, tint};
use eframe::egui::{
    self, Color32, Event, EventFilter, Key, Modifiers, Rect, Sense, Ui, pos2,
    text::{LayoutJob, TextFormat},
    vec2,
};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::num::NonZeroU16;

const SIZE: f32 = 13.0;
const LINE: f32 = 18.0;
/// The server takes no longer text at once, in UTF-16 units.
const MOST_AT_ONCE: usize = 65_536;
const PASTE: [&str; 2] = ["\x1b[200~", "\x1b[201~"];
/// Lines that can be scrolled back to. The server keeps more.
const HISTORY: usize = 2_000;
fn cursor() -> Color32 {
    theme::primary()
}
fn selected() -> Color32 {
    theme::canvas().blend(tint(theme::primary(), 0.35))
}

/// The sixteen colors programs choose by number.
const ANSI: [Color32; 16] = [
    rgb(0x000000),
    rgb(0xcd3131),
    rgb(0x0dbc79),
    rgb(0xe5e510),
    rgb(0x2472c8),
    rgb(0xbc3fbc),
    rgb(0x11a8cd),
    rgb(0xe5e5e5),
    rgb(0x666666),
    rgb(0xf14c4c),
    rgb(0x23d18b),
    rgb(0xf5f543),
    rgb(0x3b8eea),
    rgb(0xd670d6),
    rgb(0x29b8db),
    rgb(0xe5e5e5),
];

/// The same on a light window, where bright colors could not be read.
const ANSI_LIGHT: [Color32; 16] = [
    rgb(0x1b2130),
    rgb(0xb3261e),
    rgb(0x0a7a4a),
    rgb(0x8a6200),
    rgb(0x1c55bd),
    rgb(0x9a2f96),
    rgb(0x0a6f86),
    rgb(0x5f6780),
    rgb(0x747c94),
    rgb(0xcc3b31),
    rgb(0x0c8a55),
    rgb(0x9a6d00),
    rgb(0x2f6fe0),
    rgb(0xb144ac),
    rgb(0x0d829c),
    rgb(0x2f3648),
];

/// Programs ask the terminal some questions and wait for the answer.
#[derive(Default)]
struct Answers(Vec<String>);

impl vt100::Callbacks for Answers {
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        first: Option<u8>,
        _: Option<u8>,
        parameters: &[&[u16]],
        name: char,
    ) {
        let parameter = parameters.first().and_then(|one| one.first()).copied().unwrap_or(0);
        match (name, first, parameter) {
            ('n', None, 5) => self.0.push("\x1b[0n".into()),
            ('n', None, 6) => {
                let (row, column) = screen.cursor_position();
                self.0.push(format!("\x1b[{};{}R", row + 1, column + 1));
            }
            ('c', None, 0) => self.0.push("\x1b[?62;22c".into()),
            ('c', Some(b'>'), 0) => self.0.push("\x1b[>0;0;0c".into()),
            _ => {}
        }
    }
}

type Place = (u16, u16);

pub struct Terminal {
    pub id: String,
    label: String,
    parser: vt100::Parser<Answers>,
    size: (u16, u16),
    /// Why there is no shell, once it ended or could not start.
    ended: Option<String>,
    /// The shell ended by itself, so the terminal closes as in the web app.
    over: bool,
    selection: Option<(Place, Place)>,
    mouse: Mouse,
    /// The part of a line that the wheel was turned already.
    turned: f32,
}

fn cells(size: u16) -> NonZeroU16 {
    NonZeroU16::new(size).unwrap_or(NonZeroU16::MIN)
}

impl Terminal {
    fn new(id: String) -> Self {
        let parser = vt100::Parser::new_with_callbacks(cells(30), cells(120), HISTORY, Answers::default());
        Terminal {
            id,
            label: String::new(),
            parser,
            size: (120, 30),
            ended: None,
            over: false,
            selection: None,
            mouse: Mouse::default(),
            turned: 0.0,
        }
    }

    /// The same as `apply` for what a program can print: anything. If the reader fails at it, the terminal
    /// goes on empty.
    fn take_in(&mut self, message: &Value) -> Vec<String> {
        crate::safe::tried(|| self.apply(message)).unwrap_or_else(|| {
            let (label, size, ended) = (std::mem::take(&mut self.label), self.size, self.ended.take());
            *self = Terminal { label, size, ended, over: self.over, ..Terminal::new(self.id.clone()) };
            self.parser.set_size(cells(size.1), cells(size.0));
            Vec::new()
        })
    }

    /// Takes a message of the server, and gives what the shell must be told.
    fn apply(&mut self, message: &Value) -> Vec<String> {
        match message["type"].as_str() {
            Some("snapshot" | "started" | "restarted") => {
                let snapshot = &message["snapshot"];
                let side =
                    |name: &str, usual| snapshot[name].as_u64().and_then(|it| u16::try_from(it).ok()).unwrap_or(usual);
                let size = (side("cols", self.size.0).max(2), side("rows", self.size.1).max(1));
                *self = Terminal { label: self.label.clone(), size: self.size, ..Terminal::new(self.id.clone()) };
                self.parser.set_size(cells(size.1), cells(size.0));
                self.parser.process(snapshot["history"].as_str().unwrap_or_default().as_bytes());
                // Questions in the history were answered when they were asked.
                self.parser.callbacks_mut().0.clear();
                self.parser.set_size(cells(self.size.1), cells(self.size.0));
                self.rename(snapshot);
                if matches!(snapshot["status"].as_str(), Some("exited" | "error")) {
                    self.ended = Some("The shell has ended.".into());
                }
            }
            Some("output") => {
                self.parser.process(message["data"].as_str().unwrap_or_default().as_bytes());
                return std::mem::take(&mut self.parser.callbacks_mut().0);
            }
            Some("cleared") => self.parser.process(b"\x1b[2J\x1b[3J\x1b[H"),
            Some("activity") => self.rename(message),
            Some("exited") => self.over = true,
            Some("error") => {
                let why = message["message"].as_str().unwrap_or("The terminal stopped.");
                self.ended = Some(why.to_owned());
            }
            _ => {}
        }
        Vec::new()
    }

    fn rename(&mut self, from: &Value) {
        if let Some(label) = from["label"].as_str() {
            self.label = label.to_owned();
        }
    }

    /// How many lines can be scrolled back to. The reader only tells by going there.
    fn lines_above(&mut self) -> usize {
        let screen = self.parser.screen_mut();
        let now = screen.scrollback();
        screen.set_scrollback(usize::MAX);
        let all = screen.scrollback();
        screen.set_scrollback(now);
        all
    }

    fn selected_text(&self) -> Option<String> {
        let (from, to) = self.selection.map(|(a, b)| (a.min(b), a.max(b)))?;
        let text = self.parser.screen().contents_between(from.0, from.1, to.0, to.1 + 1);
        (!text.trim().is_empty()).then_some(text)
    }
}

/// A text for a terminal that is too long for one request. Its pieces go one after another, and what is
/// typed meanwhile waits behind them.
#[derive(Default)]
pub struct Writes {
    waiting: VecDeque<(String, Option<&'static str>, &'static str)>,
    /// The kind of the text whose first piece went and whose last one did not arrive.
    open: Option<&'static str>,
    /// That last one is on its way.
    ends: bool,
}

/// Cuts a text where the server's limit is, never inside a letter.
fn pieces(text: &str, most: usize) -> Vec<&str> {
    let mut found = Vec::new();
    let (mut start, mut units) = (0, 0);
    for (place, letter) in text.char_indices() {
        if units + letter.len_utf16() > most {
            found.push(&text[start..place]);
            (start, units) = (place, 0);
        }
        units += letter.len_utf16();
    }
    found.push(&text[start..]);
    found
}

impl Writes {
    fn add(&mut self, text: &str, most: usize) {
        let pasted = text.starts_with(PASTE[0]) && text.ends_with(PASTE[1]);
        let kind = if pasted { "bracketedPaste" } else { "plainWrite" };
        let all = pieces(text, most);
        let last = all.len() - 1;
        for (place, piece) in all.into_iter().enumerate() {
            let phase = match place {
                _ if last == 0 => None,
                0 => Some("start"),
                place if place == last => Some("end"),
                _ => Some("continue"),
            };
            self.waiting.push_back((piece.to_owned(), phase, kind));
        }
    }

    /// The piece after the one that arrived.
    fn next(&mut self) -> Option<Value> {
        if std::mem::take(&mut self.ends) {
            self.open = None;
        }
        let (data, phase, kind) = self.waiting.pop_front()?;
        let mut write = json!({ "data": data });
        if let Some(phase) = phase {
            write[kind] = phase.into();
            (self.open, self.ends) = (Some(kind), phase == "end");
        }
        Some(write)
    }

    /// Forgets what waits. Gives what tells the shell that a paste ends here.
    fn stop(&mut self) -> Option<Value> {
        self.waiting.clear();
        let ends = std::mem::take(&mut self.ends);
        let kind = self.open.take().filter(|_| !ends)?;
        let data = if kind == "bracketedPaste" { PASTE[1] } else { "" };
        Some(json!({ "data": data, kind: "abort" }))
    }
}

/// The terminals of the open thread and how the strip is shown.
pub struct Terminals {
    pub height: f32,
    pub shown: bool,
    list: Vec<Terminal>,
    /// The thread they belong to. Every thread has a `term-1`.
    owner: String,
    /// The one that gets the keys.
    active: String,
    pub focus: bool,
    /// The active terminal had the keyboard in the last picture.
    pub has_keyboard: bool,
    pub wish: Option<Wish>,
    /// What a new terminal runs as soon as its shell is there.
    command: Option<(String, String)>,
}

/// The name in the list: what the server calls it, or its number.
pub fn name_of(terminals: &Terminals, id: &str) -> String {
    let label = terminals.list.iter().find(|terminal| terminal.id == id).map(|terminal| terminal.label.clone());
    let number = || format!("Terminal {}", id.trim_start_matches("term-"));
    label.filter(|label| !label.is_empty()).unwrap_or_else(number)
}

const ACTION: Topic = Topic::Action("The terminal did not get what you typed");

impl Terminals {
    pub fn forget(&mut self) {
        self.list.clear();
    }
}

impl Default for Terminals {
    fn default() -> Self {
        Terminals {
            height: 280.0,
            shown: false,
            list: Vec::new(),
            owner: String::new(),
            active: String::new(),
            focus: false,
            has_keyboard: false,
            wish: None,
            command: None,
        }
    }
}

/// What a key sends, as xterm does it.
fn key_bytes(key: Key, modifiers: Modifiers, application: bool) -> Option<String> {
    let extra = 1 + u8::from(modifiers.shift) + 2 * u8::from(modifiers.alt) + 4 * u8::from(modifiers.ctrl);
    let arrow = |letter: char| match (extra, application) {
        (1, true) => format!("\x1bO{letter}"),
        (1, false) => format!("\x1b[{letter}"),
        _ => format!("\x1b[1;{extra}{letter}"),
    };
    let tilde = |number: u8| if extra == 1 { format!("\x1b[{number}~") } else { format!("\x1b[{number};{extra}~") };
    let alt = if modifiers.alt { "\x1b" } else { "" };
    let bytes = match key {
        Key::ArrowUp => arrow('A'),
        Key::ArrowDown => arrow('B'),
        Key::ArrowRight => arrow('C'),
        Key::ArrowLeft => arrow('D'),
        Key::Home => arrow('H'),
        Key::End => arrow('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::Enter => format!("{alt}\r"),
        Key::Backspace => {
            if modifiers.ctrl {
                "\x17".into()
            } else {
                format!("{alt}\x7f")
            }
        }
        Key::Tab => {
            if modifiers.shift {
                "\x1b[Z".into()
            } else {
                "\t".into()
            }
        }
        Key::Escape => "\x1b".into(),
        Key::F1 => "\x1bOP".into(),
        Key::F2 => "\x1bOQ".into(),
        Key::F3 => "\x1bOR".into(),
        Key::F4 => "\x1bOS".into(),
        Key::F5 => tilde(15),
        Key::F6 => tilde(17),
        Key::F7 => tilde(18),
        Key::F8 => tilde(19),
        Key::F9 => tilde(20),
        Key::F10 => tilde(21),
        Key::F11 => tilde(23),
        Key::F12 => tilde(24),
        _ if modifiers.ctrl => {
            let name = key.name();
            let letter = name.chars().next().filter(|letter| name.len() == 1 && letter.is_ascii_alphabetic())?;
            format!("{alt}{}", char::from(letter.to_ascii_uppercase() as u8 - b'@'))
        }
        _ => return None,
    };
    Some(bytes)
}

fn color(color: vt100::Color, usual: Color32) -> Color32 {
    match color {
        vt100::Color::Default => usual,
        vt100::Color::Rgb(red, green, blue) => Color32::from_rgb(red, green, blue),
        vt100::Color::Idx(number @ 0..=15) => {
            if crate::look::is_dark() {
                ANSI[usize::from(number)]
            } else {
                ANSI_LIGHT[usize::from(number)]
            }
        }
        vt100::Color::Idx(number @ 16..=231) => {
            let level = |value: u8| if value == 0 { 0 } else { 55 + value * 40 };
            let number = number - 16;
            Color32::from_rgb(level(number / 36), level(number / 6 % 6), level(number % 6))
        }
        vt100::Color::Idx(number) => Color32::from_gray(8 + (number - 232) * 10),
    }
}

impl App {
    /// The thread the terminals belong to. A new thread has its number before it starts.
    pub fn terminal_owner(&mut self) -> Option<String> {
        if let Some(open) = &self.open {
            return Some(open.clone());
        }
        let project = self.project_id()?;
        Some(self.next_threads.entry(project).or_insert_with(crate::app::new_id).clone())
    }

    fn folder(&self) -> String {
        let own = self.open_thread().and_then(|thread| thread.worktree_path.clone());
        let project = || self.shell.project(&self.project_id()?).map(|project| project.workspace_root.clone());
        own.or_else(project).unwrap_or_default()
    }

    /// Called when another thread is shown: its terminals are not those of the last one.
    pub fn leave_terminals(&mut self) {
        let old = std::mem::take(&mut self.terminals);
        self.stop_topics(|topic| matches!(topic, Topic::Terminal(..)));
        self.terminals.height = old.height;
        self.terminals.shown = old.shown;
        if old.shown {
            self.reopen_terminals();
        }
    }

    /// Shows the terminals the server has for this thread, or starts the first one.
    pub fn reopen_terminals(&mut self) {
        let Some(owner) = self.terminal_owner() else { return };
        self.terminals.list.clear();
        self.terminals.owner.clone_from(&owner);
        let mut known: Vec<String> =
            self.known_terminals.iter().filter(|(thread, _)| *thread == owner).map(|(_, id)| id.clone()).collect();
        if known.is_empty() {
            known.push("term-1".into());
        }
        known.sort();
        self.terminals.active = known[0].clone();
        for id in known {
            self.open_terminal(&owner, id);
        }
    }

    fn open_terminal(&mut self, owner: &str, id: String) {
        let folder = self.folder();
        let env = json!({ "T3CODE_PROJECT_ROOT": folder });
        let open = json!({ "threadId": owner, "terminalId": id, "cwd": folder, "env": env });
        self.ask("terminal.open", open, Topic::OpenTerminal(owner.to_owned(), id.clone()));
        self.terminals.list.push(Terminal::new(id));
    }

    /// The shell runs, so its output can be followed.
    pub fn attach_terminal(&mut self, owner: String, id: String, outcome: Result<Value, String>) {
        match outcome {
            // Another thread is on the screen, or its output comes already.
            Ok(_) if !self.has_terminal(&owner, &id) || self.follows(&owner, &id) => {}
            Ok(_) => {
                let attach = json!({ "threadId": owner, "terminalId": id, "maxHistoryBytes": 524_288 });
                self.ask("terminal.attach", attach, Topic::Terminal(owner.clone(), id.clone()));
                if let Some((_, command)) = self.terminals.command.take_if(|(wanted, _)| *wanted == id) {
                    self.write_terminal(&owner, &id, &format!("{command}\r"));
                }
            }
            Err(problem) => {
                let shown = self.terminals.owner == owner;
                let terminal = self.terminals.list.iter_mut().find(|terminal| shown && terminal.id == id);
                if let Some(terminal) = terminal {
                    terminal.ended = Some(problem);
                }
            }
        }
    }

    fn has_terminal(&self, owner: &str, id: &str) -> bool {
        self.terminals.owner == owner && self.terminals.list.iter().any(|terminal| terminal.id == id)
    }

    fn follows(&self, owner: &str, id: &str) -> bool {
        let same = |topic: &Topic| matches!(topic, Topic::Terminal(thread, known) if thread == owner && known == id);
        self.topics.values().any(|asked| same(&asked.topic))
    }

    /// Hands what was typed or pasted to the shell, in the order it came.
    fn write_terminal(&mut self, owner: &str, id: &str, text: &str) {
        let key = (owner.to_owned(), id.to_owned());
        let busy = self.writes.contains_key(&key);
        // Ctrl+C and Ctrl+D do not wait for a paste. They end it.
        if text.contains(['\x03', '\x04']) && text.len() <= MOST_AT_ONCE {
            if let Some(end) = self.writes.get_mut(&key).and_then(Writes::stop) {
                self.write_piece(&key, end, Topic::Quiet);
            }
            return self.write_piece(&key, json!({ "data": text }), ACTION);
        }
        if !busy && text.encode_utf16().count() <= MOST_AT_ONCE {
            return self.write_piece(&key, json!({ "data": text }), ACTION);
        }
        self.writes.entry(key.clone()).or_default().add(text, MOST_AT_ONCE);
        if !busy {
            self.write_next(key);
        }
    }

    fn write_piece(&mut self, (owner, id): &(String, String), mut write: Value, topic: Topic) {
        (write["threadId"], write["terminalId"]) = (owner.as_str().into(), id.as_str().into());
        self.ask("terminal.write", write, topic);
    }

    fn write_next(&mut self, key: (String, String)) {
        match self.writes.get_mut(&key).and_then(Writes::next) {
            Some(write) => {
                let topic = Topic::Written(key.0.clone(), key.1.clone());
                self.write_piece(&key, write, topic);
            }
            None => drop(self.writes.remove(&key)),
        }
    }

    pub fn hear_written(&mut self, owner: String, id: String, outcome: Result<Value, String>) {
        let key = (owner, id);
        if let Err(problem) = outcome {
            let end = self.writes.remove(&key).and_then(|mut writes| {
                writes.ends = false;
                writes.stop()
            });
            if let Some(end) = end {
                self.write_piece(&key, end, Topic::Quiet);
            }
            return self.say(format!("The terminal did not get all of what you pasted. {problem}"));
        }
        self.write_next(key);
    }

    pub fn hear_terminal(&mut self, owner: &str, id: &str, messages: &[Value]) {
        if self.terminals.owner != owner {
            return;
        }
        let Some(terminal) = self.terminals.list.iter_mut().find(|terminal| terminal.id == id) else { return };
        let answers: Vec<String> = messages.iter().flat_map(|message| terminal.take_in(message)).collect();
        for data in answers {
            let write = json!({ "threadId": owner, "terminalId": id, "data": data, "reply": true });
            self.ask("terminal.write", write, Topic::Quiet);
        }
        if self.terminals.list.iter().any(|terminal| terminal.id == id && terminal.over) {
            let left = self.stored.terminals.get(owner).and_then(|groups| panes::beside(groups, id));
            self.close_terminal(owner, id, left);
        }
    }

    /// Runs a command of a reply that the person clicked, in a new terminal, so that it does not end up in
    /// a program that waits for something else.
    pub fn run_clicked(&mut self) {
        let command = self.ctx.data_mut(|data| data.remove_temp::<String>(crate::markdown::clicked_command()));
        let Some((command, owner)) = command.zip(self.terminal_owner()) else { return };
        if self.terminals.list.is_empty() && self.known_terminals.iter().any(|(thread, _)| *thread == owner) {
            self.reopen_terminals();
        }
        self.terminals.owner.clone_from(&owner);
        (self.terminals.shown, self.area) = (true, Area::Terminal);
        self.add_terminal(&owner);
        self.terminals.command = Some((self.terminals.active.clone(), command));
    }

    pub fn toggle_terminals(&mut self) {
        self.terminals.shown = !self.terminals.shown;
        if self.terminals.shown {
            self.terminals.focus = true;
            self.area = Area::Terminal;
            if self.terminals.list.is_empty() {
                self.reopen_terminals();
            }
        } else {
            self.composer.focus = true;
            self.area = Area::Chat;
        }
    }

    pub fn terminal_strip(&mut self, ui: &mut Ui, area: Rect) {
        let painter = ui.painter().clone();
        // The picture behind the chat goes on here. Without one it is the color of the theme.
        crate::scene::page(&painter, area);
        theme::rule(&painter, area.left(), area.right(), area.top(), tint(theme::text(), 0.17));
        let edge = Rect::from_min_max(area.min - vec2(0.0, 3.0), pos2(area.right(), area.top() + 3.0));
        let edge = ui.interact(edge, ui.scope_id().with("terminal edge"), Sense::drag());
        if edge.dragged() {
            self.terminals.height = (self.terminals.height - edge.drag_delta().y).clamp(80.0, 700.0);
        }
        edge.on_hover_and_drag_cursor(egui::CursorIcon::ResizeVertical);
        let Some(owner) = self.terminal_owner() else { return };
        if self.terminals.list.is_empty() {
            if self.connected {
                self.reopen_terminals();
            }
            return;
        }
        let there: Vec<String> = self.terminals.list.iter().map(|terminal| terminal.id.clone()).collect();
        let mut groups = self.stored.terminals.remove(&owner).unwrap_or_default();
        panes::settle(&mut groups, &there);
        if !there.contains(&self.terminals.active) {
            self.terminals.active.clone_from(&groups[0].ids[0]);
        }
        let (body, list) = panes::with_list(area.with_min_y(area.top() + 1.0), there.len());
        let active = self.terminals.active.clone();
        let shown = groups.iter().find(|group| group.ids.contains(&active)).cloned().unwrap_or_default();
        self.terminals.has_keyboard = false;
        for (place, id) in panes::parts(body, shown.ids.len(), shown.stacked).into_iter().zip(&shown.ids) {
            let line = tint(theme::border(), if *id == active { 1.0 } else { 0.7 });
            let mut inner = place;
            if shown.stacked && place.top() > body.top() {
                theme::rule(&painter, place.left(), place.right(), place.top(), line);
                inner = place.with_min_y(place.top() + 1.0);
            } else if place.left() > body.left() {
                theme::fill(&painter, place.with_max_x(place.left() + 1.0), 0.0, line);
                inner = place.with_min_x(place.left() + 1.0);
            }
            self.draw_terminal(ui, inner, &owner, id);
        }
        let (wish, click) = match list {
            Some(list) => self.terminal_list(ui, list, &groups, &active),
            None => (panes::toolbar(self, ui, area), Click::None),
        };
        match click {
            Click::Show(id) => (self.terminals.active, self.terminals.focus) = (id, true),
            Click::Close(id) => self.close_terminal(&owner, &id, panes::beside(&groups, &id)),
            Click::None => {}
        }
        match wish.or(self.terminals.wish.take()) {
            Some(Wish::New) => self.add_terminal(&owner),
            Some(Wish::Split { stacked }) => {
                let new = self.free_name();
                if panes::split(&mut groups, &active, &new, stacked) {
                    self.add_terminal(&owner);
                } else {
                    self.say("Four terminals fit side by side. Open a new one instead.");
                }
            }
            Some(Wish::Close) => self.close_terminal(&owner, &active, panes::beside(&groups, &active)),
            Some(Wish::Hide) => {
                self.log_command("terminal.toggle", None);
                self.toggle_terminals();
            }
            Some(Wish::Step(step)) => {
                let all: Vec<&String> = groups.iter().flat_map(|group| &group.ids).collect();
                let place = all.iter().position(|id| **id == active).unwrap_or(0) as isize;
                let next = all[(place + step).rem_euclid(all.len() as isize) as usize].clone();
                (self.terminals.active, self.terminals.focus) = (next, true);
            }
            None => {}
        }
        // One terminal alone is what there is without a note.
        if groups.len() > 1 || groups.iter().any(|group| group.ids.len() > 1) {
            self.stored.terminals.insert(owner, groups);
        }
    }

    fn free_name(&self) -> String {
        let used = |id: &String| self.terminals.list.iter().any(|terminal| terminal.id == *id);
        (1..).map(|number| format!("term-{number}")).find(|id| !used(id)).unwrap_or_default()
    }

    fn add_terminal(&mut self, owner: &str) {
        let id = self.free_name();
        self.terminals.active.clone_from(&id);
        self.terminals.focus = true;
        self.open_terminal(owner, id);
    }

    fn close_terminal(&mut self, owner: &str, id: &str, left: Option<String>) {
        let Some(place) = self.terminals.list.iter().position(|terminal| terminal.id == id) else { return };
        self.terminals.list.remove(place);
        self.stop_topics(|topic| matches!(topic, Topic::Terminal(thread, known) if thread == owner && known == id));
        self.writes.remove(&(owner.to_owned(), id.to_owned()));
        let close = json!({ "threadId": owner, "terminalId": id, "deleteHistory": true });
        self.ask("terminal.close", close, Topic::Action("The terminal did not close"));
        self.known_terminals.retain(|(thread, known)| thread != owner || known != id);
        if self.terminals.active == id {
            self.terminals.active = left.unwrap_or_default();
            self.terminals.focus = true;
        }
        if self.terminals.list.is_empty() {
            self.terminals.shown = false;
            self.composer.focus = true;
        }
    }

    fn draw_terminal(&mut self, ui: &mut Ui, area: Rect, owner: &str, name: &str) {
        let Some(active) = self.terminals.list.iter().position(|terminal| terminal.id == name) else { return };
        let look = sm(theme::text()).size(SIZE, LINE).mono();
        let cell = look.lay(ui.painter(), "MMMMMMMMMM", f32::INFINITY).size().x / 10.0;
        let inner = area.shrink2(vec2(4.0, 3.0));
        let size =
            (((inner.width() - 8.0) / cell).floor().max(2.0) as u16, (inner.height() / LINE).floor().max(1.0) as u16);
        let id = ui.scope_id().with(("terminal", owner, name));
        let response = ui.interact(area, id, Sense::click_and_drag());
        if response.clicked() || response.drag_started() {
            name.clone_into(&mut self.terminals.active);
            self.terminals.focus = true;
        }
        if self.terminals.active == name && std::mem::take(&mut self.terminals.focus) {
            response.request_focus();
        }
        let focused = response.has_focus();
        self.terminals.has_keyboard |= focused;
        if self.terminals.list[active].size != size {
            let terminal = &mut self.terminals.list[active];
            terminal.size = size;
            terminal.parser.set_size(cells(size.1), cells(size.0));
            let resize = json!({ "threadId": owner, "terminalId": terminal.id, "cols": size.0, "rows": size.1 });
            self.ask("terminal.resize", resize, Topic::Quiet);
        }
        let mut write = String::new();
        let terminal = &mut self.terminals.list[active];
        let cell_at = |at: egui::Pos2| {
            let place = at - inner.min;
            let column = (place.x / cell).clamp(0.0, f32::from(size.0 - 1)) as u16;
            (column, (place.y / LINE).clamp(0.0, f32::from(size.1 - 1)) as u16)
        };
        let (modifiers, pointer) = ui.input(|input| (input.modifiers, input.pointer.hover_pos()));
        let gives = mouse::wants(terminal.parser.screen(), modifiers);
        if response.hovered() {
            // A turn of the wheel comes in small parts, which are counted until they are whole lines.
            terminal.turned += ui.input_mut(|input| std::mem::take(&mut input.smooth_scroll_delta.y));
            let (lines, up) = ((terminal.turned / LINE).abs() as usize, terminal.turned > 0.0);
            terminal.turned %= LINE;
            if lines > 0 && gives {
                let at = pointer.map_or((0, 0), cell_at);
                write.push_str(&mouse::wheel(terminal.parser.screen(), up, lines, at, modifiers));
            } else if lines > 0 && terminal.parser.screen().alternate_screen() {
                // A program that fills the screen scrolls by itself, with the arrows.
                write.push_str(&(if up { "\x1b[A" } else { "\x1b[B" }).repeat(lines.min(5)));
            } else if lines > 0 {
                let now = terminal.parser.screen().scrollback();
                let next = if up { now + lines } else { now.saturating_sub(lines) };
                terminal.parser.screen_mut().set_scrollback(next);
                terminal.selection = None;
            }
        }
        if gives {
            write.push_str(&terminal.mouse.follow(ui, &response, inner, terminal.parser.screen(), cell_at));
        } else if let Some(pointer) = response.interact_pointer_pos() {
            let (column, row) = cell_at(pointer);
            if response.drag_started() {
                terminal.selection = Some(((row, column), (row, column)));
            } else if response.dragged() {
                if let Some(selection) = &mut terminal.selection {
                    selection.1 = (row, column);
                }
            } else if response.clicked() {
                terminal.selection = None;
            }
        }
        if focused {
            write.push_str(&typed(ui, id, terminal));
        }
        scroll_bar(ui, area, id, terminal);
        paint(ui, inner, cell, terminal, focused);
        let cursor = terminal.parser.screen().cursor_position();
        if focused {
            let at = inner.min + vec2(f32::from(cursor.1) * cell, f32::from(cursor.0) * LINE);
            let place = Rect::from_min_size(at, vec2(cell, LINE));
            ui.output_mut(|output| {
                output.ime = Some(egui::output::IMEOutput {
                    rect: inner,
                    cursor_rect: place,
                    purpose: egui::IMEPurpose::Terminal,
                    should_interrupt_composition: false,
                });
            });
        }
        let id = terminal.id.clone();
        if !write.is_empty() {
            terminal.parser.screen_mut().set_scrollback(0);
            terminal.selection = None;
            if terminal.ended.is_some() {
                return;
            }
            self.write_terminal(owner, &id, &write);
        }
    }
}

/// The bar at the right edge, which is there while something is above or below the screen.
fn scroll_bar(ui: &Ui, area: Rect, id: egui::Id, terminal: &mut Terminal) {
    let above = terminal.lines_above();
    if above == 0 {
        return;
    }
    let lane = area.with_min_x(area.right() - 8.0).shrink2(vec2(0.0, 2.0));
    let shown = f32::from(terminal.size.1);
    let high = (lane.height() * shown / (shown + above as f32)).max(24.0).min(lane.height());
    let way = lane.height() - high;
    let response = ui.interact(lane, id.with("scroll bar"), Sense::click_and_drag());
    if let Some(pointer) = response.interact_pointer_pos().filter(|_| way > 0.0) {
        let share = ((pointer.y - lane.top() - high / 2.0) / way).clamp(0.0, 1.0);
        terminal.parser.screen_mut().set_scrollback(((1.0 - share) * above as f32).round() as usize);
        terminal.selection = None;
    }
    let back = terminal.parser.screen().scrollback() as f32 / above as f32;
    let top = lane.top() + way * (1.0 - back);
    let bar = Rect::from_min_size(pos2(lane.left() + 1.0, top), vec2(6.0, high));
    let lit = response.hovered() || response.dragged();
    theme::fill(ui.painter(), bar, 3.0, tint(Color32::WHITE, if lit { 0.45 } else { 0.36 }));
}

/// What the person typed since the last picture, in the form the shell reads.
fn typed(ui: &Ui, id: egui::Id, terminal: &mut Terminal) -> String {
    let filter = EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
    let screen = terminal.parser.screen();
    let (application, pastes) = (screen.application_cursor(), screen.bracketed_paste());
    let mut out = String::new();
    let mut copy = None;
    ui.input_mut(|input| {
        input.events.retain(|event| {
            match event {
                Event::Text(text) if !input.modifiers.ctrl => out.push_str(text),
                Event::Ime(egui::ImeEvent::Commit(text)) => out.push_str(text),
                Event::Paste(text) => {
                    // Without the marks, each line end would run a command.
                    let text = text.replace("\r\n", "\r").replace('\n', "\r").replace('\x1b', "");
                    if pastes {
                        out.push_str("\x1b[200~");
                        out.push_str(&text);
                        out.push_str("\x1b[201~");
                    } else {
                        out.push_str(&text);
                    }
                }
                Event::Copy => match terminal.selected_text() {
                    Some(text) => copy = Some(text),
                    // On a Mac this is the Command key. Ctrl comes as a key of its own.
                    None if cfg!(target_os = "macos") => {}
                    None => out.push('\x03'),
                },
                Event::Cut if cfg!(target_os = "macos") => {}
                Event::Cut => out.push('\x18'),
                // The keys of the window work here too.
                Event::Key { key: Key::J | Key::B, modifiers, .. } if modifiers.ctrl && !modifiers.shift => {
                    return true;
                }
                Event::Key { modifiers, .. } if modifiers.ctrl && (modifiers.alt || modifiers.shift) => return true,
                Event::Key { key, modifiers, .. } if modifiers.alt && !modifiers.ctrl && key.name().len() == 1 => {
                    return true;
                }
                Event::Key { key, pressed: true, modifiers, .. } => match key_bytes(*key, *modifiers, application) {
                    Some(bytes) => out.push_str(&bytes),
                    None => return true,
                },
                _ => return true,
            }
            false
        });
    });
    if let Some(text) = copy {
        ui.copy_text(text);
    }
    out
}

fn paint(ui: &Ui, area: Rect, cell: f32, terminal: &Terminal, focused: bool) {
    let painter = ui.painter().with_clip_rect(area.expand(2.0));
    let screen = terminal.parser.screen();
    let selection = terminal.selection.map(|(a, b)| (a.min(b), a.max(b)));
    let base = sm(theme::text()).size(SIZE, LINE).mono();
    for row in 0..terminal.size.1 {
        let top = area.top() + f32::from(row) * LINE;
        let mut job = LayoutJob::default();
        let mut start = 0u16;
        let mut current: Option<(Color32, Color32, bool, bool)> = None;
        let flush = |job: &mut LayoutJob, start: u16| {
            if !job.text.is_empty() {
                let galley = painter.layout_job(std::mem::take(job));
                painter.galley(pos2(area.left() + f32::from(start) * cell, top), galley, theme::text());
            }
        };
        for column in 0..terminal.size.0 {
            let Some(it) = screen.cell(row, column) else { break };
            if it.is_wide_continuation() {
                continue;
            }
            let (mut front, mut back) = (color(it.fgcolor(), theme::text()), color(it.bgcolor(), Color32::TRANSPARENT));
            if it.inverse() {
                (front, back) = (if back == Color32::TRANSPARENT { theme::surface() } else { back }, front);
            }
            if it.dim() {
                front = tint(front, 0.6);
            }
            if selection.is_some_and(|(from, to)| (row, column) >= from && (row, column) <= to) {
                back = selected();
            }
            let wide = if it.is_wide() { 2.0 } else { 1.0 };
            let left = area.left() + f32::from(column) * cell;
            if back != Color32::TRANSPARENT {
                let place = Rect::from_min_size(pos2(left, top), vec2(cell * wide + 0.5, LINE));
                painter.rect_filled(place, 0.0, back);
            }
            let look = (front, Color32::TRANSPARENT, it.bold(), it.underline());
            let text = if it.has_contents() { it.contents() } else { " " };
            // Letters of other fonts have another width, so each of them starts at its own cell.
            let plain = text.is_ascii();
            if current != Some(look) || !plain {
                flush(&mut job, start);
                start = column;
                current = Some(look);
            }
            let kind = if it.bold() { base.weight(700.0) } else { base };
            let mut format: TextFormat = theme::Type { color: front, ..kind }.format();
            if it.underline() {
                format.underline = egui::Stroke::new(1.0, front);
            }
            job.append(text, 0.0, format);
            if !plain {
                flush(&mut job, start);
                current = None;
                start = column + 1;
            }
        }
        flush(&mut job, start);
    }
    if !screen.hide_cursor() && screen.scrollback() == 0 {
        let (row, column) = screen.cursor_position();
        let at = pos2(area.left() + f32::from(column) * cell, area.top() + f32::from(row) * LINE);
        let place = Rect::from_min_size(at, vec2(cell, LINE));
        if focused {
            painter.rect_filled(place, 0.0, cursor());
            if let Some(it) = screen.cell(row, column).filter(|it| it.has_contents()) {
                theme::Type { color: theme::surface(), ..base }.at(&painter, at, it.contents());
            }
        } else {
            theme::outline(&painter, place, 0.0, cursor());
        }
    }
    if let Some(ended) = &terminal.ended {
        sm(theme::muted()).at(&painter, pos2(area.left() + 8.0, area.bottom() - 26.0), ended);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paste_whose_last_piece_failed_is_ended() {
        let (mut app, mut wire) = crate::app::fake::window();
        let paste = format!("{}{}{}", PASTE[0], "x".repeat(MOST_AT_ONCE + 10), PASTE[1]);
        app.write_terminal("a", "term-1", &paste);
        let (id, _) = wire.asked("terminal.write");
        app.finish(id, Ok(Value::Null));
        let (id, sent) = wire.asked("terminal.write");
        assert_eq!(sent["bracketedPaste"], "end");
        app.finish(id, Err("Busy.".into()));
        assert_eq!(wire.asked("terminal.write").1["bracketedPaste"], "abort");
        // One that arrived whole needs no end.
        app.write_terminal("a", "term-1", &paste);
        for _ in 0..2 {
            let (id, _) = wire.asked("terminal.write");
            app.finish(id, Ok(Value::Null));
        }
        assert!(app.writes.is_empty());
    }

    #[test]
    fn keys_send_what_xterm_sends() {
        let (none, ctrl) = (Modifiers::NONE, Modifiers::CTRL);
        assert_eq!(key_bytes(Key::ArrowUp, none, false).as_deref(), Some("\x1b[A"));
        assert_eq!(key_bytes(Key::ArrowUp, none, true).as_deref(), Some("\x1bOA"));
        assert_eq!(key_bytes(Key::ArrowLeft, ctrl, false).as_deref(), Some("\x1b[1;5D"));
        assert_eq!(key_bytes(Key::C, ctrl, false).as_deref(), Some("\x03"));
        assert_eq!(key_bytes(Key::Enter, none, false).as_deref(), Some("\r"));
        assert_eq!(key_bytes(Key::A, none, false), None);
    }

    #[test]
    fn output_goes_only_to_the_terminal_of_its_thread() {
        let (mut app, mut wire) = crate::app::fake::window();
        app.toggle_terminals();
        let (first, asked) = wire.asked("terminal.open");
        assert_eq!((asked["threadId"].as_str(), asked["terminalId"].as_str()), (Some("a"), Some("term-1")));
        app.show_thread("b");
        let (second, _) = wire.asked("terminal.open");
        app.finish(first, Ok(Value::Null));
        app.finish(second, Ok(Value::Null));
        assert_eq!(wire.asked("terminal.attach").1["threadId"], "b");
        assert!(!wire.open.iter().any(|(_, tag, _)| *tag == "terminal.attach"));
        let said = |app: &App| app.terminals.list[0].parser.screen().contents().trim().to_owned();
        app.hear_terminal("a", "term-1", &[json!({ "type": "output", "data": "of a" })]);
        assert_eq!(said(&app), "");
        app.hear_terminal("b", "term-1", &[json!({ "type": "output", "data": "of b" })]);
        assert_eq!(said(&app), "of b");
    }

    #[test]
    fn a_long_paste_goes_in_pieces_and_in_order() {
        assert_eq!(pieces("a😀b", 2), ["a", "😀", "b"]);
        let (mut app, mut wire) = crate::app::fake::window();
        let paste = format!("{}{}{}", PASTE[0], "x".repeat(MOST_AT_ONCE * 2), PASTE[1]);
        app.write_terminal("a", "term-1", &paste);
        // What is typed meanwhile waits, also when another thread is on the screen.
        app.write_terminal("a", "term-1", "y");
        app.show_thread("b");
        let mut all = String::new();
        let mut phases = Vec::new();
        for _ in 0..4 {
            let (id, write) = wire.asked("terminal.write");
            assert!(wire.open.iter().all(|(_, tag, _)| *tag != "terminal.write"));
            all.push_str(write["data"].as_str().unwrap());
            phases.push(write["bracketedPaste"].as_str().map(str::to_owned));
            app.finish(id, Ok(Value::Null));
        }
        assert_eq!(all, format!("{paste}y"));
        assert_eq!(
            phases,
            ["start", "continue", "end"]
                .map(|phase| Some(phase.to_owned()))
                .into_iter()
                .chain([None])
                .collect::<Vec<_>>()
        );
        assert!(app.writes.is_empty());
        // Ctrl+C ends a paste that is under way.
        app.write_terminal("a", "term-1", &paste);
        app.write_terminal("a", "term-1", "\x03");
        wire.asked("terminal.write");
        assert_eq!(wire.asked("terminal.write").1["bracketedPaste"], "abort");
        assert_eq!(wire.asked("terminal.write").1["data"], "\x03");
    }

    #[test]
    fn output_is_drawn_and_questions_are_answered_once() {
        let mut terminal = Terminal::new("t".into());
        let history = json!({ "type": "snapshot", "snapshot": { "history": "old\r\n\x1b[6n", "cols": 80, "rows": 24, "status": "running" } });
        assert!(terminal.apply(&history).is_empty());
        let asked = terminal.apply(&json!({ "type": "output", "data": "\x1b[31mred\x1b[0m\x1b[6n" }));
        assert_eq!(asked, ["\x1b[2;4R"]);
        assert_eq!(terminal.parser.screen().contents().trim(), "old\nred");
        terminal.selection = Some(((1, 0), (1, 2)));
        assert_eq!(terminal.selected_text().as_deref(), Some("red"));
        assert_eq!(terminal.lines_above(), 0);
        terminal.apply(&json!({ "type": "output", "data": "\r\n".repeat(60) }));
        terminal.parser.screen_mut().set_scrollback(5);
        let above = terminal.lines_above();
        assert!(above > 20, "{above}");
        assert_eq!(terminal.parser.screen().scrollback(), 5, "looking does not scroll");
    }
}
