//! The list over the message box: files after `@`, skills after `$`, commands after `/`.
//! And commands that the person runs with `!`, whose output goes to the agent.

use crate::app::{App, Topic};
use crate::composer::{button, take_shortcut};
use crate::drafts::Unsent;
use crate::theme::{self, icons, tint, xs};
use eframe::egui::{self, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::mpsc;

const ROW: f32 = 28.0;
const MOST_ROWS: usize = 9;
/// What people use most stands first, before they type a letter.
const OFTEN: [&str; 8] = ["compact", "clear", "context", "usage", "goal", "init", "code-review", "mcp"];
/// How far the list stands in from the sides of the message box.
const INSET: f32 = 22.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Path,
    Skill,
    Command,
}

/// The word at the cursor that opens the list, by its place in the text.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Word {
    kind: Kind,
    query: String,
    from: usize,
    to: usize,
}

struct Choice {
    name: String,
    about: String,
    /// The words that a command takes.
    hint: String,
    /// What replaces the word.
    text: String,
    folder: bool,
}

#[derive(Default)]
pub struct Menu {
    word: Option<Word>,
    choices: Vec<Choice>,
    place: usize,
    /// The word whose list was closed with Escape.
    closed: Option<Word>,
    loading: bool,
    /// A folder and the commands that Claude finds in it.
    in_folder: (String, Vec<Value>),
}

impl Menu {
    pub fn is_open(&self) -> bool {
        self.word.is_some() && self.word != self.closed && !self.choices.is_empty()
    }
}

/// A command started with `!`.
pub struct Run {
    command: String,
    connection: Option<TcpStream>,
    outcome: mpsc::Receiver<Result<Value, String>>,
}

#[derive(Default)]
pub struct Runs(HashMap<String, Run>);

impl Runs {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The commands that run, as they were typed, with the drafts they came from.
    pub fn typed(&self) -> impl Iterator<Item = (String, String)> {
        self.0.iter().map(|(key, run)| (key.clone(), format!("!{}", run.command)))
    }

    /// Ends all commands, and gives them as they were typed with the drafts they came from.
    pub fn take_all(&mut self) -> Vec<(String, String)> {
        self.0.drain().map(|(key, run)| (key, format!("!{}", run.command))).collect()
    }
}

/// `$5` and `$10k` are money, not skills.
fn is_money(query: &str) -> bool {
    query.trim_start_matches('.').starts_with(|letter: char| letter.is_ascii_digit())
}

fn word_at(text: &str, cursor: usize) -> Option<Word> {
    let before = &text[..cursor];
    let from = before.char_indices().rev().find(|(_, letter)| letter.is_whitespace());
    let mut from = from.map_or(0, |(place, letter)| place + letter.len_utf8());
    if before[from..].starts_with("(@") {
        from += 1;
    }
    let word = &before[from..];
    let query = word.get(1..)?.to_owned();
    let kind = match word.chars().next()? {
        '/' => {
            let rest = text[cursor..].split(char::is_whitespace).next().unwrap_or_default();
            let is_path = query.contains(['/', '\\']) || rest.contains(['/', '\\']);
            // Commands work only at the start of a message.
            if is_path || !text[..from].trim().is_empty() {
                return None;
            }
            Kind::Command
        }
        '$' if !is_money(&query) => Kind::Skill,
        '@' => {
            let line =
                query.rsplit_once(':').is_some_and(|(_, line)| line.starts_with(|one: char| one.is_ascii_digit()));
            if line {
                return None;
            }
            Kind::Path
        }
        _ => return None,
    };
    Some(Word { kind, query, from, to: cursor })
}

/// The file as a Markdown link, which is how the other apps write it too.
fn file_link(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let mut label = String::new();
    for letter in name.chars() {
        match letter {
            '[' => label.push_str("&#91;"),
            ']' => label.push_str("&#93;"),
            '\\' | '*' | '_' | '~' | '&' | '`' | '<' => label.extend(['\\', letter]),
            _ => label.push(letter),
        }
    }
    let mut target = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*';/:@=+$,".contains(&byte) {
            target.push(char::from(byte));
        } else {
            target.push_str(&format!("%{byte:02X}"));
        }
    }
    let first = path.split('/').next().unwrap_or_default();
    let dot = if first.contains(':') || !path.contains(['.', '/']) { "./" } else { "" };
    format!("[{label}]({dot}{target})")
}

/// The better, the lower. Nothing if the words do not fit.
fn fit(name: &str, about: &str, query: &str) -> Option<usize> {
    let (name, about, query) = (name.to_lowercase(), about.to_lowercase(), query.to_lowercase());
    match () {
        () if name == query => Some(0),
        () if name.starts_with(&query) => Some(1),
        () if name.contains(&query) => Some(2),
        () if about.contains(&query) => Some(3),
        () => None,
    }
}

fn fence(text: &str) -> String {
    let longest = text.split(|letter| letter != '`').map(str::len).max().unwrap_or(0);
    "`".repeat(longest.max(2) + 1)
}

/// The same words as the web app writes, so that every app and agent can read it.
fn report(command: &str, result: &Value) -> String {
    let output = result["output"].as_str().unwrap_or_default();
    let end = match result["exitCode"].as_i64() {
        None => "It was stopped after 10 minutes".to_owned(),
        Some(0) => "It finished".to_owned(),
        Some(code) => format!("It failed with exit code {code}"),
    };
    let mark = fence(command);
    let start = format!("I ran this command:\n\n{mark}sh\n{command}\n{mark}\n\n{end}");
    if output.is_empty() {
        return format!("{start} without output.");
    }
    let mark = fence(output);
    format!("{start}. Output:\n\n{mark}text\n{output}\n{mark}")
}

/// The command as it was typed, when a message is such a report.
pub fn typed_command(message: &str) -> Option<String> {
    let rest = message.strip_prefix("I ran this command:\n\n")?;
    let (mark, rest) = rest.split_once("sh\n")?;
    let is_mark = mark.len() > 2 && mark.chars().all(|letter| letter == '`');
    let (command, _) = rest.split_once(&format!("\n{mark}\n")).filter(|_| is_mark)?;
    Some(format!("!{command}"))
}

/// The body of a plain HTTP answer.
fn body_of(answer: &[u8]) -> Option<(u16, Vec<u8>)> {
    let end = answer.windows(4).position(|four| four == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&answer[..end]).to_lowercase();
    let status = head.split(' ').nth(1)?.parse().ok()?;
    let mut rest = &answer[end + 4..];
    if !head.contains("transfer-encoding: chunked") {
        return Some((status, rest.to_vec()));
    }
    let mut body = Vec::new();
    loop {
        let line = rest.windows(2).position(|two| two == b"\r\n")?;
        let size = std::str::from_utf8(&rest[..line]).ok()?.split(';').next()?.trim();
        let size = usize::from_str_radix(size, 16).ok()?;
        rest = &rest[line + 2..];
        if size == 0 {
            return Some((status, body));
        }
        body.extend(rest.get(..size)?);
        rest = rest.get(size + 2..)?;
    }
}

fn run(mut connection: TcpStream, host: &str, cookie: &str, body: &Value) -> Result<Value, String> {
    let body = body.to_string();
    let request = format!(
        "POST /api/shell-command HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{host}\r\nCookie: {cookie}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let mut answer = Vec::new();
    let read = connection.write_all(request.as_bytes()).and_then(|()| connection.read_to_end(&mut answer));
    read.map_err(|error| error.to_string())?;
    match body_of(&answer) {
        Some((200, body)) => serde_json::from_slice(&body).map_err(|error| error.to_string()),
        _ => Err("The command could not run. Check that its folder still exists.".into()),
    }
}

impl App {
    fn choices_for(&self, word: &Word) -> Vec<Choice> {
        let model = self.chosen_model();
        let Some(provider) = self.config.provider(&model.instance_id) else { return Vec::new() };
        let list = |name: &str| provider[name].as_array().cloned().unwrap_or_default();
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let mut all = Vec::new();
        if word.kind == Kind::Command {
            let own = |(name, about): &(&str, &str)| Choice {
                text: format!("/{name} "),
                name: format!("/{name}"),
                about: (*about).into(),
                hint: String::new(),
                folder: false,
            };
            // Most of its own stand last, so that those of the agent are seen without scrolling.
            let (first, last) = crate::side::COMMANDS.split_at(crate::side::FIRST);
            all.extend(first.iter().map(own));
            let in_folder =
                if provider["driver"] == "claudeAgent" { self.menu.in_folder.1.clone() } else { Vec::new() };
            let mut commands = list("slashCommands");
            commands.sort_by_key(|it| OFTEN.iter().position(|name| it["name"] == *name).unwrap_or(OFTEN.len()));
            let often = commands.partition_point(|it| OFTEN.iter().any(|name| it["name"] == *name));
            // The ones of the project come after those that everybody uses.
            commands.splice(often..often, in_folder);
            for command in commands {
                let name = format!("/{}", text(&command["name"]));
                if all.iter().any(|one: &Choice| one.name == name) || last.iter().any(|(own, _)| *own == &name[1..]) {
                    continue;
                }
                let (about, hint) = (text(&command["description"]), text(&command["input"]["hint"]));
                all.push(Choice { text: format!("{name} "), name, about, hint, folder: false });
            }
            all.extend(last.iter().map(own));
        }
        for skill in list("skills") {
            if skill["enabled"] == false {
                continue;
            }
            let name = text(&skill["name"]);
            let about =
                skill["shortDescription"].as_str().or(skill["description"].as_str()).unwrap_or_default().to_owned();
            let hint = String::new();
            all.push(Choice { text: format!("${name} "), name: format!("${name}"), about, hint, folder: false });
        }
        let mut all: Vec<_> =
            all.into_iter().filter_map(|one| Some((fit(&one.name[1..], &one.about, &word.query)?, one))).collect();
        all.sort_by_key(|(fit, _)| *fit);
        all.into_iter().map(|(_, one)| one).collect()
    }

    /// This text comes into the box as a whole, so its last word opens no list, as after Escape.
    pub fn leave_list_closed(&mut self, text: &str) {
        (self.menu.closed, self.menu.word) = (word_at(text, text.len()), None);
        self.menu.choices.clear();
    }

    /// Looks at the word before the cursor after each change of the text.
    pub fn find_word(&mut self, text: &str, cursor: usize) {
        let cursor = text.char_indices().nth(cursor).map_or(text.len(), |(place, _)| place);
        let word = word_at(text, cursor);
        if word.is_none() {
            self.menu.closed = None;
        }
        let word = word.filter(|word| {
            !self.menu.closed.as_ref().is_some_and(|closed| closed.from == word.from && closed.kind == word.kind)
        });
        if word == self.menu.word {
            return;
        }
        self.menu.place = 0;
        match &word {
            Some(word) if word.kind == Kind::Path => {
                self.menu.loading = true;
                if !self.menu.word.as_ref().is_some_and(|before| before.kind == Kind::Path) {
                    self.menu.choices.clear();
                }
                let folder = self.view_folder();
                let payload = json!({ "cwd": folder, "query": word.query, "limit": 50 });
                self.ask("projects.searchEntries", payload, Topic::Mention(word.query.clone()));
            }
            Some(word) => {
                self.menu.loading = false;
                let begins = !self.menu.word.as_ref().is_some_and(|before| before.kind == Kind::Command);
                if word.kind == Kind::Command && begins {
                    let folder = self.view_folder();
                    if self.menu.in_folder.0 != folder {
                        self.menu.in_folder = (folder.clone(), Vec::new());
                    }
                    self.ask("projects.listCommands", json!({ "cwd": folder }), Topic::FolderCommands(folder));
                }
                self.menu.choices = self.choices_for(word);
            }
            None => self.menu.choices.clear(),
        }
        self.menu.word = word;
    }

    pub fn hear_folder_commands(&mut self, folder: String, outcome: Result<Value, String>) {
        let Some(found) = outcome.ok().and_then(|answer| answer["commands"].as_array().cloned()) else { return };
        if self.menu.in_folder.0 != folder || self.menu.in_folder.1 == found {
            return;
        }
        self.menu.in_folder.1 = found;
        if let Some(word) = self.menu.word.clone().filter(|word| word.kind == Kind::Command) {
            let marked = self.menu.choices.get(self.menu.place).map(|it| it.name.clone());
            self.menu.choices = self.choices_for(&word);
            let place = self.menu.choices.iter().position(|it| Some(&it.name) == marked.as_ref());
            self.menu.place = place.unwrap_or(0);
        }
    }

    pub fn hear_mention(&mut self, query: &str, outcome: Result<Value, String>) {
        let asked = self.menu.word.as_ref().is_some_and(|word| word.kind == Kind::Path && word.query == query);
        if !asked {
            return;
        }
        self.menu.loading = false;
        let answer = outcome.unwrap_or_default();
        let entries = answer["entries"].as_array().into_iter().flatten();
        self.menu.choices = entries
            .filter_map(|entry| {
                let path = entry["path"].as_str()?;
                let (about, name) = path.rsplit_once('/').unwrap_or(("", path));
                let text = format!("{} ", file_link(path));
                let folder = entry["kind"] == "directory";
                Some(Choice { name: name.into(), about: about.into(), hint: String::new(), text, folder })
            })
            .collect();
    }

    /// Takes the keys of the list before the text gets them. Gives the new place of the cursor
    /// if something was chosen.
    pub fn menu_keys(&mut self, ui: &Ui, text: &mut String) -> Option<usize> {
        self.menu.word.as_ref().filter(|_| !self.is_covered(ui.ctx()))?;
        let key = |key| ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, key));
        if key(Key::Escape) {
            self.menu.closed = self.menu.word.take();
            return None;
        }
        let count = self.menu.choices.len();
        if count == 0 {
            return None;
        }
        if key(Key::ArrowDown) {
            self.menu.place = (self.menu.place + 1) % count;
        }
        if key(Key::ArrowUp) {
            self.menu.place = (self.menu.place + count - 1) % count;
        }
        (key(Key::Enter) || key(Key::Tab)).then(|| self.choose_entry(text, self.menu.place))?
    }

    fn choose_entry(&mut self, text: &mut String, place: usize) -> Option<usize> {
        let (word, choice) = (self.menu.word.take()?, self.menu.choices.get(place)?);
        let valid = word.to <= text.len() && text.is_char_boundary(word.from) && text.is_char_boundary(word.to);
        if !valid {
            return None;
        }
        // These need no more words, so choosing them is enough.
        if word.kind == Kind::Command && crate::side::is_alone(&choice.name[1..]) {
            let name = choice.name.clone();
            if self.run_own_command(&name) {
                text.clear();
                self.menu.choices.clear();
                return Some(0);
            }
            return None;
        }
        text.replace_range(word.from..word.to, &choice.text);
        let cursor = text[..word.from + choice.text.len()].chars().count();
        self.menu.choices.clear();
        Some(cursor)
    }

    /// The list, or the command that runs, right over the message box.
    pub fn menu_list(&mut self, ui: &mut Ui, frame: Rect, text: &mut String) -> Option<usize> {
        self.run_bar(ui, frame);
        // Not over a dialog.
        let word = self.menu.word.clone().filter(|_| !self.is_covered(ui.ctx()))?;
        // Below the heading, and at least two of them.
        let rows = ((frame.top() - 86.0) / ROW).clamp(2.0, MOST_ROWS as f32) as usize;
        let shown = self.menu.choices.len().min(rows);
        let more = self.menu.choices.len() > rows;
        // The next row looks out below when there are more.
        let height = if shown == 0 { 40.0 } else { (shown as f32 * ROW + 16.0) + if more { 20.0 } else { 0.0 } };
        // It grows out of the box, so it has no lower edge of its own.
        let panel = Rect::from_min_max(frame.min + vec2(INSET, -height), pos2(frame.right() - INSET, frame.top()));
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("menu"));
        let mut ui = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(panel));
        ui.set_clip_rect(panel);
        let painter = ui.painter().clone();
        theme::fill(&painter, panel.with_max_y(panel.bottom() + 16.0), 16.0, theme::popup());
        theme::outline(&painter, panel.with_max_y(panel.bottom() + 16.0), 16.0, theme::popup_line());
        ui.interact(panel, ui.scope_id().with("menu panel"), Sense::click());
        if shown == 0 {
            let words = match (self.menu.loading, word.kind) {
                (true, _) => "Searching workspace files...",
                (_, Kind::Path) => "No matching files or folders.",
                (_, Kind::Skill) => "No skills found. Try / to browse provider commands.",
                (_, Kind::Command) => "No matching command.",
            };
            xs(theme::muted()).at(&painter, panel.min + vec2(20.0, 14.0), words);
            return None;
        }
        let first = (self.menu.place + 1).saturating_sub(rows);
        let mut chosen = None;
        for (line, place) in (first..first + shown + usize::from(more)).enumerate() {
            let Some(choice) = self.menu.choices.get(place) else { break };
            let row = Rect::from_min_size(
                pos2(panel.left() + 8.0, panel.top() + 8.0 + line as f32 * ROW),
                vec2(panel.width() - 16.0, ROW),
            );
            let response = ui.interact(row, ui.scope_id().with(("choice", place)), Sense::click());
            if response.hovered() && ui.input(|input| input.pointer.is_moving()) {
                self.menu.place = place;
            }
            let lit = place == self.menu.place;
            theme::row(&painter, row, 8.0, lit);
            let at = row.min + vec2(8.0, 6.0);
            match word.kind {
                Kind::Path if choice.folder => crate::file_icons::draw_folder(&painter, at, 16.0, &choice.name, false),
                Kind::Path => crate::file_icons::draw(&painter, at, 16.0, &choice.name),
                Kind::Skill => icons::PUZZLE.at(&painter, at, 16.0, theme::row_icon(lit)),
                // The slash says enough.
                Kind::Command => {}
            }
            let left = if word.kind == Kind::Command { 8.0 } else { 32.0 };
            let faint = if line == shown { 0.5 } else { 1.0 };
            let look = xs(tint(theme::text(), faint)).weight(500.0);
            let name = look.within(&painter, row.min + vec2(left, 6.0), &choice.name, row.width() * 0.45);
            let mut after = left + 8.0 + name;
            if !choice.hint.is_empty() {
                let look = xs(tint(theme::row_small(lit), 0.7 * faint));
                let hint = look.within(&painter, row.min + vec2(after, 6.0), &choice.hint, row.width() * 0.25);
                after += hint + 8.0;
            }
            let about = xs(tint(theme::row_small(lit), faint));
            about.within(&painter, row.min + vec2(after, 6.0), &choice.about, row.width() - 8.0 - after);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                chosen = Some(place);
            }
        }
        chosen.and_then(|place| self.choose_entry(text, place))
    }

    pub fn start_command(&mut self, command: &str) {
        let key = self.draft_key();
        if command.is_empty() {
            return;
        }
        if self.runs.0.contains_key(&key) {
            return self.say("Wait for the running command, or stop it first.");
        }
        let host = self.address.trim_start_matches("http://").trim_end_matches('/').to_owned();
        let connection = match TcpStream::connect(&host) {
            Ok(connection) => connection,
            Err(error) => return self.say(format!("The command could not run. {error}")),
        };
        let cookie = self.stored.sessions.get(&self.address).cloned().unwrap_or_default();
        let body = json!({ "cwd": self.view_folder(), "command": command });
        let (send, outcome) = mpsc::channel();
        let (kept, wake) = (connection.try_clone().ok(), crate::windows::waker(&self.ctx));
        std::thread::spawn(move || {
            let _ = send.send(run(connection, &host, &cookie, &body));
            wake();
        });
        self.stored.drafts.remove(&key);
        self.log(json!({ "type": "command", "name": "shell-command" }));
        self.runs.0.insert(key, Run { command: command.to_owned(), connection: kept, outcome });
    }

    /// Sends the output of commands that ended, to the thread they were started in.
    pub fn take_commands(&mut self) {
        let done: Vec<_> =
            self.runs.0.iter().filter_map(|(key, run)| Some((key.clone(), run.outcome.try_recv().ok()?))).collect();
        for (key, outcome) in done {
            let Some(run) = self.runs.0.remove(&key) else { continue };
            match outcome {
                Ok(result) => self.send_text_to(&key, report(&run.command, &result)),
                Err(problem) => {
                    let text = format!("!{}", run.command);
                    self.put_back(&key, Unsent { text, ..Unsent::default() });
                    if run.connection.is_some() {
                        self.say(problem);
                    }
                }
            }
        }
    }

    fn run_bar(&mut self, ui: &mut Ui, frame: Rect) {
        let key = self.draft_key();
        let Some(run) = self.runs.0.get_mut(&key) else { return };
        let bar = Rect::from_min_max(frame.left_top() + vec2(16.0, -36.0), frame.right_top() - vec2(16.0, 0.0));
        let painter = ui.painter().clone();
        theme::fill(&painter, bar, 10.0, theme::panel());
        icons::TERMINAL.at(&painter, bar.min + vec2(12.0, 11.0), 14.0, theme::muted());
        let line = format!("$ {}", run.command);
        xs(theme::text()).mono().within(&painter, bar.min + vec2(34.0, 9.0), &line, bar.width() - 110.0);
        let stop = Rect::from_min_size(pos2(bar.right() - 56.0, bar.top() + 6.0), vec2(48.0, 24.0));
        if button(ui, stop, "Stop", "Stop the command", false).clicked()
            // The server ends the command when nobody waits for it any more.
            && let Some(connection) = run.connection.take()
        {
            let _ = connection.shutdown(Shutdown::Both);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Option<(Kind, String)> {
        word_at(text, text.len()).map(|word| (word.kind, word.query))
    }

    #[test]
    fn finds_what_the_person_begins_to_name() {
        assert_eq!(found("look at @src/ma"), Some((Kind::Path, "src/ma".into())));
        assert_eq!(found("(@a"), Some((Kind::Path, "a".into())));
        assert_eq!(found("/com"), Some((Kind::Command, "com".into())));
        assert_eq!(found("use $rev"), Some((Kind::Skill, "rev".into())));
        for text in ["", "costs $10k", "a@b.example", "/usr/bin", "then /compact", "@main.rs:12", "done @a "] {
            assert_eq!(found(text), None, "{text}");
        }
    }

    #[test]
    fn the_commands_of_the_project_stand_after_those_that_everybody_uses() {
        let (mut app, mut wire) = crate::app::fake::window();
        app.config.providers = vec![json!({ "instanceId": app.chosen_model().instance_id, "driver": "claudeAgent",
            "enabled": true, "slashCommands": [{ "name": "zebra" }, { "name": "compact" }] })];
        app.find_word("/", 1);
        let (id, asked) = wire.asked("projects.listCommands");
        assert_eq!(asked["cwd"], app.view_folder());
        app.finish(id, Ok(json!({ "commands": [{ "name": "ship", "input": { "hint": "[version]" } }] })));
        let names: Vec<_> = app.menu.choices.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(names[..7], ["/model", "/login", "/fork", "/side", "/compact", "/ship", "/zebra"]);
        assert!(names.contains(&"/logout"));
    }

    #[test]
    fn writes_links_and_reports_as_the_web_app() {
        assert_eq!(file_link("src/my file(1).rs"), "[my file(1).rs](src/my%20file%281%29.rs)");
        let told = report("ls", &json!({ "output": "a ``` b", "exitCode": 2 }));
        let wanted =
            "I ran this command:\n\n```sh\nls\n```\n\nIt failed with exit code 2. Output:\n\n````text\na ``` b\n````";
        assert_eq!(told, wanted);
    }

    #[test]
    fn reads_answers_in_pieces() {
        let answer = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n";
        assert_eq!(body_of(answer), Some((200, b"abcde".to_vec())));
        assert_eq!(body_of(b"HTTP/1.1 404 Not Found\r\nA: b\r\n\r\nx"), Some((404, b"x".to_vec())));
    }
}
