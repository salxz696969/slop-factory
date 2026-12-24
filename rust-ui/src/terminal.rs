//! The terminals below a conversation. The server runs the shells; this draws them and sends keys.

use crate::app::{App, Topic};
use crate::bar::icon_button;
use crate::theme::{self, MUTED, TEXT, icons, rgb, sm, tint, xs};
use eframe::egui::{
    self, Color32, Event, EventFilter, Key, Modifiers, Rect, Sense, Ui, pos2,
    text::{LayoutJob, TextFormat},
    vec2,
};
use serde_json::{Value, json};
use std::num::NonZeroU16;

const SIZE: f32 = 13.0;
const LINE: f32 = 18.0;
/// Lines that can be scrolled back to. The server keeps more.
const HISTORY: usize = 2_000;
const CURSOR: Color32 = rgb(0xc0caf5);
const SELECTED: Color32 = rgb(0x33467c);

/// The sixteen colors programs choose by number.
const ANSI: [Color32; 16] = [
    rgb(0x32344a),
    rgb(0xf7768e),
    rgb(0x9ece6a),
    rgb(0xe0af68),
    rgb(0x7aa2f7),
    rgb(0xad8ee6),
    rgb(0x449dab),
    rgb(0xa9b1d6),
    rgb(0x444b6a),
    rgb(0xff7a93),
    rgb(0xb9f27c),
    rgb(0xff9e64),
    rgb(0x7da6ff),
    rgb(0xbb9af7),
    rgb(0x0db9d7),
    rgb(0xffffff),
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
    selection: Option<(Place, Place)>,
}

fn cells(size: u16) -> NonZeroU16 {
    NonZeroU16::new(size).unwrap_or(NonZeroU16::MIN)
}

impl Terminal {
    fn new(id: String) -> Self {
        let parser = vt100::Parser::new_with_callbacks(cells(30), cells(120), HISTORY, Answers::default());
        Terminal { id, label: String::new(), parser, size: (120, 30), ended: None, selection: None }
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
            Some("exited") => self.ended = Some("The shell has ended.".into()),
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

    fn selected_text(&self) -> Option<String> {
        let (from, to) = self.selection.map(|(a, b)| (a.min(b), a.max(b)))?;
        let text = self.parser.screen().contents_between(from.0, from.1, to.0, to.1 + 1);
        (!text.trim().is_empty()).then_some(text)
    }
}

/// The terminals of the open thread and how the strip is shown.
pub struct Terminals {
    pub height: f32,
    pub shown: bool,
    list: Vec<Terminal>,
    active: usize,
    pub focus: bool,
}

impl Default for Terminals {
    fn default() -> Self {
        Terminals { height: 280.0, shown: false, list: Vec::new(), active: 0, focus: false }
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
        vt100::Color::Idx(number @ 0..=15) => ANSI[usize::from(number)],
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
        let mut known: Vec<String> =
            self.known_terminals.iter().filter(|(thread, _)| *thread == owner).map(|(_, id)| id.clone()).collect();
        if known.is_empty() {
            known.push("term-1".into());
        }
        known.sort();
        self.terminals.active = 0;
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
            Ok(_) => {
                let attach = json!({ "threadId": owner, "terminalId": id, "maxHistoryBytes": 524_288 });
                self.ask("terminal.attach", attach, Topic::Terminal(owner, id));
            }
            Err(problem) => {
                if let Some(terminal) = self.terminals.list.iter_mut().find(|terminal| terminal.id == id) {
                    terminal.ended = Some(problem);
                }
            }
        }
    }

    pub fn hear_terminal(&mut self, owner: &str, id: &str, messages: &[Value]) {
        let Some(terminal) = self.terminals.list.iter_mut().find(|terminal| terminal.id == id) else { return };
        let answers: Vec<String> = messages.iter().flat_map(|message| terminal.apply(message)).collect();
        for data in answers {
            let write = json!({ "threadId": owner, "terminalId": id, "data": data, "reply": true });
            self.ask("terminal.write", write, Topic::Quiet);
        }
    }

    pub fn toggle_terminals(&mut self) {
        self.terminals.shown = !self.terminals.shown;
        if self.terminals.shown {
            self.terminals.focus = true;
            if self.terminals.list.is_empty() {
                self.reopen_terminals();
            }
        } else {
            self.composer.focus = true;
        }
    }

    pub fn terminal_strip(&mut self, ui: &mut Ui, area: Rect) {
        let painter = ui.painter().clone();
        theme::fill(&painter, area, 0.0, theme::SURFACE);
        theme::rule(&painter, area.left(), area.right(), area.top(), tint(TEXT, 0.17));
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
        self.terminals.active = self.terminals.active.min(self.terminals.list.len() - 1);
        self.draw_terminal(ui, area.with_min_y(area.top() + 1.0), &owner);

        let tabs = self.terminals.list.len();
        let bar = Rect::from_min_size(pos2(area.right() - 75.0, area.top() + 9.0), vec2(67.0, 23.0));
        theme::fill(&painter, bar, 6.0, theme::CANVAS);
        theme::outline(&painter, bar, 6.0, tint(theme::BORDER, 0.8));
        let place = |number: f32| Rect::from_min_size(bar.min + vec2(1.0 + number * 22.0, 1.0), vec2(21.0, 21.0));
        if icon_button(ui, place(0.0), "New terminal", icons::PLUS, 13.0, TEXT).clicked() {
            let used = |id: &String| self.terminals.list.iter().any(|terminal| terminal.id == *id);
            let id = (1..).map(|number| format!("term-{number}")).find(|id| !used(id)).unwrap_or_default();
            self.terminals.active = tabs;
            self.terminals.focus = true;
            self.open_terminal(&owner, id);
        }
        if icon_button(ui, place(1.0), "Close terminal", icons::TRASH_2, 13.0, TEXT).clicked() {
            self.close_terminal(&owner);
        }
        if icon_button(ui, place(2.0), "Hide terminals", icons::X, 13.0, TEXT).clicked() {
            self.toggle_terminals();
        }
        if tabs > 1 {
            let mut right = bar.left() - 6.0;
            for number in (0..tabs).rev() {
                let Some(terminal) = self.terminals.list.get(number) else { continue };
                let label = if terminal.label.is_empty() { terminal.id.clone() } else { terminal.label.clone() };
                let words = xs(TEXT).lay(&painter, &label, 120.0);
                let tab = Rect::from_min_size(
                    pos2(right - words.size().x - 16.0, bar.top()),
                    vec2(words.size().x + 16.0, 23.0),
                );
                let on = number == self.terminals.active;
                theme::fill(&painter, tab, 6.0, if on { theme::HOVER } else { theme::CANVAS });
                painter.galley(tab.min + vec2(8.0, 3.5), words, TEXT);
                if ui.interact(tab, ui.scope_id().with(("terminal tab", number)), Sense::click()).clicked() {
                    self.terminals.active = number;
                    self.terminals.focus = true;
                }
                right = tab.left() - 4.0;
            }
        }
    }

    fn close_terminal(&mut self, owner: &str) {
        let terminal = self.terminals.list.remove(self.terminals.active);
        self.stop_topics(|topic| matches!(topic, Topic::Terminal(_, id) if *id == terminal.id));
        let close = json!({ "threadId": owner, "terminalId": terminal.id, "deleteHistory": true });
        self.ask("terminal.close", close, Topic::Action("The terminal did not close"));
        self.known_terminals.retain(|(thread, id)| thread != owner || *id != terminal.id);
        if self.terminals.list.is_empty() {
            self.terminals.shown = false;
            self.composer.focus = true;
        }
    }

    fn draw_terminal(&mut self, ui: &mut Ui, area: Rect, owner: &str) {
        let look = sm(TEXT).size(SIZE, LINE).mono();
        let cell = look.lay(ui.painter(), "MMMMMMMMMM", f32::INFINITY).size().x / 10.0;
        let inner = area.shrink2(vec2(4.0, 3.0));
        let size =
            (((inner.width() - 8.0) / cell).floor().max(2.0) as u16, (inner.height() / LINE).floor().max(1.0) as u16);
        let active = self.terminals.active;
        let id = ui.scope_id().with("terminal");
        let response = ui.interact(area, id, Sense::click_and_drag());
        if response.clicked() || response.drag_started() || std::mem::take(&mut self.terminals.focus) {
            response.request_focus();
        }
        let focused = response.has_focus();
        if self.terminals.list[active].size != size {
            let terminal = &mut self.terminals.list[active];
            terminal.size = size;
            terminal.parser.set_size(cells(size.1), cells(size.0));
            let resize = json!({ "threadId": owner, "terminalId": terminal.id, "cols": size.0, "rows": size.1 });
            self.ask("terminal.resize", resize, Topic::Quiet);
        }
        let mut write = String::new();
        let terminal = &mut self.terminals.list[active];
        if response.hovered() {
            let turned = ui.input(|input| input.smooth_scroll_delta().y);
            if turned != 0.0 {
                let lines = (turned / LINE).abs().ceil() as usize;
                if terminal.parser.screen().alternate_screen() {
                    // A program that fills the screen scrolls by itself, with the arrows.
                    write.push_str(&(if turned > 0.0 { "\x1b[A" } else { "\x1b[B" }).repeat(lines.min(5)));
                } else {
                    let now = terminal.parser.screen().scrollback();
                    let next = if turned > 0.0 { now + lines } else { now.saturating_sub(lines) };
                    terminal.parser.screen_mut().set_scrollback(next);
                    terminal.selection = None;
                }
            }
        }
        if let Some(pointer) = response.interact_pointer_pos() {
            let place = pointer - inner.min;
            let column = (place.x / cell).clamp(0.0, f32::from(size.0 - 1)) as u16;
            let row = (place.y / LINE).clamp(0.0, f32::from(size.1 - 1)) as u16;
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
            let write = json!({ "threadId": owner, "terminalId": id, "data": write });
            self.ask("terminal.write", write, Topic::Action("The terminal did not get what you typed"));
        }
    }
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
                    None => out.push('\x03'),
                },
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
    let base = sm(TEXT).size(SIZE, LINE).mono();
    for row in 0..terminal.size.1 {
        let top = area.top() + f32::from(row) * LINE;
        let mut job = LayoutJob::default();
        let mut start = 0u16;
        let mut current: Option<(Color32, Color32, bool, bool)> = None;
        let flush = |job: &mut LayoutJob, start: u16| {
            if !job.text.is_empty() {
                let galley = painter.layout_job(std::mem::take(job));
                painter.galley(pos2(area.left() + f32::from(start) * cell, top), galley, TEXT);
            }
        };
        for column in 0..terminal.size.0 {
            let Some(it) = screen.cell(row, column) else { break };
            if it.is_wide_continuation() {
                continue;
            }
            let (mut front, mut back) = (color(it.fgcolor(), TEXT), color(it.bgcolor(), Color32::TRANSPARENT));
            if it.inverse() {
                (front, back) = (if back == Color32::TRANSPARENT { theme::SURFACE } else { back }, front);
            }
            if it.dim() {
                front = tint(front, 0.6);
            }
            if selection.is_some_and(|(from, to)| (row, column) >= from && (row, column) <= to) {
                back = SELECTED;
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
            painter.rect_filled(place, 0.0, CURSOR);
            if let Some(it) = screen.cell(row, column).filter(|it| it.has_contents()) {
                theme::Type { color: theme::SURFACE, ..base }.at(&painter, at, it.contents());
            }
        } else {
            theme::outline(&painter, place, 0.0, CURSOR);
        }
    }
    if let Some(ended) = &terminal.ended {
        sm(MUTED).at(&painter, pos2(area.left() + 8.0, area.bottom() - 26.0), ended);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn output_is_drawn_and_questions_are_answered_once() {
        let mut terminal = Terminal::new("t".into());
        let history = json!({ "type": "snapshot", "snapshot": { "history": "old\r\n\x1b[6n", "cols": 80, "rows": 24, "status": "running" } });
        assert!(terminal.apply(&history).is_empty());
        let asked = terminal.apply(&json!({ "type": "output", "data": "\x1b[31mred\x1b[0m\x1b[6n" }));
        assert_eq!(asked, ["\x1b[2;4R"]);
        assert_eq!(terminal.parser.screen().contents().trim(), "old\nred");
        terminal.selection = Some(((1, 0), (1, 2)));
        assert_eq!(terminal.selected_text().as_deref(), Some("red"));
    }
}
