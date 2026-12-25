//! The keys that do something everywhere in a window. The usual ones are those of the web app
//! (`packages/shared/src/keybindings.ts`), and the person's own from `keybindings.json` take their place.

use crate::app::App;
use crate::composer::take_events;
use crate::log::Area;
use crate::pages::Sheet;
use crate::viewers::View;
use eframe::egui::{self, Event, Key, Modifiers, Ui};
use serde_json::{Value, json};

const USUAL: [(&str, &str, &str); 54] = [
    ("ctrl+b", "sidebar.toggle", ""),
    ("ctrl+[", "navigation.back", "!terminalFocus"),
    ("ctrl+]", "navigation.forward", "!terminalFocus"),
    ("ctrl+j", "terminal.toggle", ""),
    ("ctrl+alt+b", "rightPanel.toggle", ""),
    ("ctrl+alt+e", "rightPanel.toggleMaximized", ""),
    ("ctrl+w", "rightPanel.close", "!terminalFocus"),
    ("ctrl+shift+t", "view.reopenClosed", ""),
    ("ctrl+d", "diff.toggle", "!terminalFocus"),
    ("ctrl+shift+j", "preview.toggle", ""),
    ("ctrl+shift+p", "commandPalette.toggle", "!terminalFocus"),
    ("ctrl+p", "filePicker.toggle", "!terminalFocus"),
    ("ctrl+shift+f", "projectSearch.toggle", "!terminalFocus"),
    ("ctrl+u", "usage.open", "!terminalFocus"),
    ("escape", "thread.stop", "!terminalFocus && composerEmpty"),
    ("ctrl+shift+enter", "thread.steerQueuedMessage", "!terminalFocus"),
    ("alt+arrowup", "thread.editQueuedMessage", "composerFocus"),
    ("ctrl+n", "chat.new", "!terminalFocus"),
    ("ctrl+shift+o", "chat.new", "!terminalFocus"),
    ("ctrl+alt+n", "chat.newWithoutProject", "!terminalFocus"),
    ("ctrl+f", "chat.find", "!terminalFocus && !previewFocus"),
    ("ctrl+f", "preview.find", "previewFocus"),
    ("ctrl+l", "preview.focusUrl", "previewFocus"),
    ("ctrl+r", "preview.refresh", "previewFocus"),
    ("ctrl+=", "preview.zoomIn", "previewFocus"),
    ("ctrl++", "preview.zoomIn", "previewFocus"),
    ("ctrl+shift++", "preview.zoomIn", "previewFocus"),
    ("ctrl+-", "preview.zoomOut", "previewFocus"),
    ("ctrl+0", "preview.resetZoom", "previewFocus"),
    ("ctrl+shift+m", "modelPicker.toggle", "!terminalFocus"),
    ("ctrl+shift+e", "composer.effort", "!terminalFocus"),
    ("ctrl+shift+,", "composer.decreaseEffort", "!terminalFocus"),
    ("ctrl+shift+.", "composer.increaseEffort", "!terminalFocus"),
    ("ctrl+shift+a", "composer.mode", "!terminalFocus"),
    ("ctrl+shift+x", "composer.workspace", "!terminalFocus"),
    ("ctrl+shift+g", "composer.branch", "!terminalFocus"),
    ("ctrl+tab", "thread.next", ""),
    ("ctrl+shift+tab", "thread.previous", ""),
    ("ctrl+shift+c", "thread.copyReference", "!terminalFocus"),
    ("ctrl+shift+s", "thread.settle", "!terminalFocus"),
    ("ctrl+z", "thread.undo", "!terminalFocus && !editableFocus"),
    ("ctrl+alt+p", "thread.pin", "!terminalFocus"),
    ("c", "usage.cost", "usagePageOpen"),
    ("t", "usage.tokens", "usagePageOpen"),
    ("l", "usage.limits", "usagePageOpen"),
    ("ctrl+shift+1", "usage.period.day", "usagePageOpen"),
    ("ctrl+shift+2", "usage.period.week", "usagePageOpen"),
    ("ctrl+shift+3", "usage.period.month", "usagePageOpen"),
    ("ctrl+shift+4", "usage.period.quarter", "usagePageOpen"),
    // Not in the list of the web app, which has them beside it.
    ("ctrl+shift+n", "window.new", ""),
    // As VS Code opens what was open before, and a folder.
    ("ctrl+r", "project.existing", "!terminalFocus && !previewFocus"),
    ("ctrl+o", "project.folder", "!terminalFocus"),
    ("ctrl+shift+w", "project.close", ""),
    // Always back to the message box of the main chat, so it has no condition. See `App::chat_key`.
    (CHAT_KEYS, CHAT, ""),
];

/// The command that puts the keyboard into the message box of the main chat, from anywhere.
pub const CHAT: &str = "chat.focus";
const CHAT_KEYS: &str = "alt+c";

#[derive(Clone, Debug, PartialEq)]
struct Rule {
    key: String,
    modifiers: Modifiers,
    command: String,
    /// The condition in the form in which the server sends it, or nothing.
    when: Value,
}

pub struct Shortcuts(Vec<Rule>);

impl Default for Shortcuts {
    fn default() -> Self {
        Self(USUAL.iter().map(|usual| usual_rule(*usual)).collect())
    }
}

fn usual_rule((keys, command, when): (&str, &str, &str)) -> Rule {
    // The last key can be the plus itself.
    let (parts, key) = match keys.strip_suffix("++") {
        Some(parts) => (parts, "+"),
        None => keys.rsplit_once('+').unwrap_or(("", keys)),
    };
    let key = key.to_owned();
    let held = |name| parts.split('+').any(|part| part == name);
    let modifiers =
        Modifiers { ctrl: held("ctrl"), shift: held("shift"), alt: held("alt"), command: held("ctrl"), mac_cmd: false };
    let one = |name: &str| match name.strip_prefix('!') {
        Some(name) => json!({ "type": "not", "node": { "type": "identifier", "name": name } }),
        None => json!({ "type": "identifier", "name": name }),
    };
    let both = |left, right| json!({ "type": "and", "left": left, "right": right });
    let when = when.split(" && ").filter(|name| !name.is_empty()).map(one).reduce(both);
    Rule { key, modifiers, command: command.to_owned(), when: when.unwrap_or_default() }
}

fn own_rule(rule: &Value) -> Option<Rule> {
    let shortcut = &rule["shortcut"];
    let held = |name: &str| shortcut[name] == true;
    let ctrl = held("ctrlKey") || held("modKey");
    // The Windows key belongs to Windows.
    (!held("metaKey")).then_some(())?;
    Some(Rule {
        key: shortcut["key"].as_str()?.to_owned(),
        modifiers: Modifiers { ctrl, shift: held("shiftKey"), alt: held("altKey"), command: ctrl, mac_cmd: false },
        command: rule["command"].as_str()?.to_owned(),
        when: rule["whenAst"].clone(),
    })
}

/// The names under which a key can stand in a rule. A key with another letter than in the United
/// States is only known by that letter; signs and digits are also known by their place.
fn names(key: Key, place: Option<Key>) -> Vec<String> {
    let name = |key: Key| match key {
        Key::ArrowUp => "arrowup".to_owned(),
        Key::ArrowDown => "arrowdown".to_owned(),
        Key::ArrowLeft => "arrowleft".to_owned(),
        Key::ArrowRight => "arrowright".to_owned(),
        Key::Space => " ".to_owned(),
        Key::Minus => "-".to_owned(),
        key => key.symbol_or_name().to_lowercase(),
    };
    let mut names = vec![name(key)];
    let is_letter = names[0].chars().all(char::is_alphabetic);
    if let Some(place) = place.map(name).filter(|place| !is_letter && place.chars().count() == 1 && *place != names[0])
        && !place.chars().all(char::is_alphabetic)
    {
        names.push(place);
    }
    names
}

/// Keys that are held with another one also come alone.
fn is_held(key: Key) -> bool {
    use Key::*;
    matches!(key, ShiftLeft | ShiftRight | ControlLeft | ControlRight | AltLeft | AltRight)
}

fn holds(when: &Value, is: &impl Fn(&str) -> bool) -> bool {
    let holds = |part: &str| holds(&when[part], is);
    match when["type"].as_str() {
        Some("identifier") => is(when["name"].as_str().unwrap_or_default()),
        Some("not") => !holds("node"),
        Some("and") => holds("left") && holds("right"),
        Some("or") => holds("left") || holds("right"),
        _ => true,
    }
}

impl Shortcuts {
    /// Takes the rules of the server. Commands that are in them lose their usual keys.
    pub fn learn(&mut self, rules: &Value) {
        let own: Vec<Rule> = rules.as_array().into_iter().flatten().filter_map(own_rule).collect();
        let mut all = Self::default().0;
        all.retain(|usual| own.iter().all(|rule| rule.command != usual.command));
        all.extend(own);
        self.0 = all;
    }

    /// The command of a key. Later rules win, so the person's own come first.
    fn find(&self, names: &[String], modifiers: Modifiers, is: &impl Fn(&str) -> bool) -> Option<&Rule> {
        let same =
            |held: Modifiers| (held.ctrl, held.shift, held.alt) == (modifiers.ctrl, modifiers.shift, modifiers.alt);
        let fits = |rule: &&Rule| same(rule.modifiers) && names.contains(&rule.key) && holds(&rule.when, is);
        self.0.iter().rev().find(fits)
    }

    /// The keys of these commands, for those who have to know them before they are pressed.
    pub fn keys_of(&self, commands: &[&str]) -> Vec<(Key, Modifiers)> {
        let rules = self.0.iter().filter(|rule| commands.contains(&&*rule.command));
        let of = |rule: &Rule| {
            let modifiers = rule.modifiers;
            Key::ALL.iter().filter(|key| names(**key, None).contains(&rule.key)).map(|key| (*key, modifiers)).collect()
        };
        rules.flat_map(|rule| -> Vec<_> { of(rule) }).collect()
    }

    /// The command of a key where only these conditions hold.
    pub fn command_of(&self, key: Key, modifiers: Modifiers, holding: &[&str]) -> Option<String> {
        self.find(&names(key, Some(key)), modifiers, &|name| holding.contains(&name)).map(|rule| rule.command.clone())
    }

    /// The keys of a command as a person reads them, as in "Ctrl+Shift+S".
    pub fn label(&self, command: &str) -> String {
        self.0.iter().find(|rule| rule.command == command).map(Rule::label).unwrap_or_default()
    }
}

impl Rule {
    fn label(&self) -> String {
        let held = [(self.modifiers.ctrl, "Ctrl+"), (self.modifiers.alt, "Alt+"), (self.modifiers.shift, "Shift+")];
        let mut text: String = held.iter().filter(|(held, _)| *held).map(|(_, name)| *name).collect();
        let key = match &*self.key {
            "escape" => "esc",
            " " => "space",
            key => key.trim_start_matches("arrow"),
        };
        let mut letters = key.chars();
        if let Some(first) = letters.next() {
            text.extend(first.to_uppercase());
            text.push_str(letters.as_str());
        }
        text
    }
}

impl App {
    /// The conditions of a rule that do not depend on which field has the keyboard.
    fn is_now(&self, name: &str) -> bool {
        match name {
            "terminalFocus" => self.terminals.shown && self.area == Area::Terminal,
            "terminalOpen" => self.terminals.shown,
            "composerEmpty" => !self.has_text(),
            "turnRunning" => self.ui_busy(),
            "draftThreadRoute" => self.open.is_none(),
            "rightPanelOpen" => self.viewers.shown(),
            "previewFocus" => self.is_in_browser(),
            "previewOpen" => self.front_page().is_some(),
            "usagePageOpen" => self.sheet == Some(Sheet::Usage),
            "isDesktop" | "true" => true,
            "isMac" => cfg!(target_os = "macos"),
            _ => false,
        }
    }

    /// Whether this event is the key that goes to the main chat, with its name.
    fn is_chat_key(&self, event: &Event) -> Option<(Key, String)> {
        let Event::Key { key, physical_key, pressed: true, modifiers, .. } = event else { return None };
        let rule = self.shortcuts.find(&names(*key, *physical_key), *modifiers, &|name| self.is_now(name))?;
        (rule.command == CHAT).then(|| (*key, rule.label()))
    }

    /// The key that goes to the main chat, before anything else in the window hears a key. What was typed before
    /// it in the same picture still belongs to where the person was, so it and what follows wait for the next one.
    pub fn chat_key(&mut self, ui: &Ui) {
        let waited = std::mem::take(&mut self.keyboard.waiting);
        if !waited.is_empty() {
            ui.input_mut(|input| drop(input.events.splice(0..0, waited)));
        }
        let writes = |event: &Event| {
            let presses = matches!(event, Event::Key { pressed: true, key, .. } if !is_held(*key));
            presses || matches!(event, Event::Text(_) | Event::Paste(_) | Event::Ime(_) | Event::Copy | Event::Cut)
        };
        let events = ui.input(|input| input.events.clone());
        let found = events.iter().enumerate().find_map(|(at, event)| Some((at, self.is_chat_key(event)?)));
        let Some((at, (key, label))) = found else { return };
        if events[..at].iter().any(writes) {
            ui.input_mut(|input| {
                let after = input.events.split_off(at);
                let (keys, others) = after.into_iter().partition(|it| writes(it) || matches!(it, Event::Key { .. }));
                input.events.extend::<Vec<Event>>(others);
                self.keyboard.waiting = keys;
            });
            ui.ctx().request_repaint();
            return;
        }
        // The key writes nothing. Some systems send its letter beside it.
        let letter = key.symbol_or_name().to_lowercase();
        ui.input_mut(|input| {
            input.events.remove(at);
            let is_letter = |event: &Event| matches!(event, Event::Text(text) if text.to_lowercase() == letter);
            if input.events.get(at).is_some_and(is_letter) {
                input.events.remove(at);
            }
        });
        if self.go_to_chat(ui) {
            self.log_command(CHAT, Some(&label));
        }
        // It was held down, or pressed twice at once.
        if ui.input(|input| input.events.iter().any(|event| self.is_chat_key(event).is_some())) {
            self.chat_key(ui);
        }
    }

    /// Closes what lies over the main chat and gives its message box the keyboard. The draft and its cursor stay as
    /// they were. A question that needs a yes or no stays, and then nothing happens.
    pub fn go_to_chat(&mut self, ui: &Ui) -> bool {
        if self.question.is_some() || self.rewind.is_some() {
            return false;
        }
        (self.sheet, self.new_account, self.machine.link) = (None, None, None);
        (self.new_project, self.icon_picker, self.enlarged, self.switcher) = (None, None, None, None);
        (self.palette.open, self.file_picker.open, self.idea.open, self.choosing) = (false, false, false, false);
        egui::Popup::close_all(ui.ctx());
        (self.viewers.full, self.terminals.has_keyboard) = (false, false);
        self.area = Area::Chat;
        self.leave_field();
        self.leave_pages();
        self.composer.focus = true;
        self.composer.opens = None;
        // At once, so that the letters after the key arrive in the box.
        let id = self.message_box();
        ui.memory_mut(|memory| memory.request_focus(id));
        true
    }

    #[cfg(test)]
    pub fn go_to_chat_now(&mut self) {
        let ctx = self.ctx.clone();
        ctx.run_ui(egui::RawInput::default(), |ui| assert!(self.go_to_chat(ui))).textures_delta.clear();
    }

    /// Runs the commands of the keys that were pressed since the last picture.
    pub fn run_shortcuts(&mut self, ui: &Ui) {
        let pressed: Vec<(Key, Option<Key>, Modifiers)> = ui.input(|input| {
            let keys = input.events.iter().filter_map(|event| match event {
                Event::Key { key, physical_key, pressed: true, modifiers, .. } => {
                    Some((*key, *physical_key, *modifiers))
                }
                // With Shift this is no copying, but it comes here as if it was.
                Event::Copy if input.modifiers.shift => Some((Key::C, None, Modifiers::CTRL | Modifiers::SHIFT)),
                Event::Cut if input.modifiers.shift => Some((Key::X, None, Modifiers::CTRL | Modifiers::SHIFT)),
                _ => None,
            });
            keys.collect()
        });
        for (key, place, modifiers) in pressed.into_iter().filter(|(key, ..)| !is_held(*key)) {
            let in_box = ui.memory(|memory| memory.has_focus(self.message_box()));
            let typing = ui.ctx().egui_wants_keyboard_input();
            let undoes = std::mem::take(&mut self.undo.has_key);
            let is = |name: &str| match name {
                "editableFocus" => typing && !undoes,
                "composerFocus" => in_box,
                name => self.is_now(name),
            };
            // Escape closes the menu or leaves the field, and stops nothing behind it.
            let elsewhere = self.keyboard.leaves_field || self.choosing || egui::Popup::is_any_open(ui.ctx());
            if !(modifiers.ctrl || modifiers.alt) && elsewhere {
                continue;
            }
            let Some(rule) = self.shortcuts.find(&names(key, place), modifiers, &is) else { continue };
            let (command, label) = (rule.command.clone(), rule.label());
            let on_page = command.starts_with("usage.");
            if (self.sheet.is_none() || on_page) && self.run_command(ui, &command) {
                ui.input_mut(|input| take_events(input, key));
                self.log_command(&command, Some(&label));
            }
        }
    }

    /// Does what the command says. Gives whether there is such a command, and something for it to do.
    pub fn run_command(&mut self, ui: &Ui, command: &str) -> bool {
        match command {
            "sidebar.toggle" => self.stored.sidebar_hidden = !self.stored.sidebar_hidden,
            "navigation.back" | "navigation.forward" => {
                let threads = &self.shell.threads;
                let there = |id: &str| threads.contains_key(id);
                if let Some(thread) = self.visited.step(command == "navigation.back", there) {
                    self.go_to_thread(&thread);
                }
            }
            "terminal.toggle" => self.toggle_terminals(),
            "rightPanel.toggle" if self.viewers.shown() => self.close_views(),
            "rightPanel.toggle" => self.viewers.show_empty_or_again(),
            "rightPanel.toggleMaximized" if self.viewers.shown() => self.viewers.full = !self.viewers.full,
            "rightPanel.close" if self.viewers.shown() => self.close_view(self.viewers.active),
            "view.reopenClosed" => match self.viewers.closed.pop() {
                Some(view) => self.open_view(view),
                None => return false,
            },
            "diff.toggle" if !self.has_git() && !self.viewers.tabs.contains(&View::Changes) => {}
            "diff.toggle" => self.toggle_view(View::Changes),
            "preview.toggle" => self.toggle_view(View::Browser),
            preview if preview.starts_with("preview.") => return self.page_command(preview),
            "commandPalette.toggle" => self.open_palette(),
            "filePicker.toggle" => self.open_file_picker(),
            "projectSearch.toggle" => self.open_contents(false),
            "usage.open" if self.sheet == Some(Sheet::Usage) => self.sheet = None,
            "usage.open" if self.sheet.is_none() => self.open_sheet(Sheet::Usage),
            "usage.limits" | "usage.cost" | "usage.tokens" => {
                self.stored.usage_tab = match command {
                    "usage.limits" => 0,
                    "usage.cost" => 1,
                    _ => 2,
                };
                self.open_sheet(Sheet::Usage);
            }
            "usage.period.day" | "usage.period.week" | "usage.period.month" | "usage.period.quarter" => {
                self.stored.usage_days = match command {
                    "usage.period.day" => 1,
                    "usage.period.week" => 7,
                    "usage.period.month" => 30,
                    _ => 90,
                };
                if self.stored.usage_tab > 0 {
                    self.read_spend(true, false);
                }
            }
            "thread.stop" if self.ui_busy() => self.stop(),
            "thread.steerQueuedMessage" => return self.send_first_waiting(),
            // With words in the box the key is for moving in them.
            "thread.editQueuedMessage" if !self.has_text() => return self.edit_last_waiting(),
            "chat.new" => self.show_draft(),
            "chat.newWithoutProject" => {
                self.stored.active = None;
                self.show_draft();
            }
            "chat.find" => self.open_find(),
            // The effort is chosen beside the model.
            "modelPicker.toggle" | "composer.effort" => self.composer.show_models = true,
            "composer.decreaseEffort" => return self.step_effort(false),
            "composer.increaseEffort" => return self.step_effort(true),
            "composer.mode" => self.composer.opens = Some("mode"),
            "composer.context" => self.composer.opens = Some("context"),
            "composer.workspace" if self.open.is_none() => self.composer.opens = Some("workspace"),
            "composer.branch" if self.open.is_none() => self.composer.opens = Some("branch"),
            "thread.next" | "thread.previous" => return self.switch_threads(ui, command == "thread.previous"),
            "thread.settle" => self.settle_open(),
            "thread.undo" => return self.undo_last(),
            "thread.pin" => self.toggle_pin(),
            "thread.copyReference" => match self.open.clone() {
                Some(thread) => {
                    ui.copy_text(self.thread_link(&thread));
                    self.say("Thread copied");
                }
                None => return false,
            },
            "thread.toggleRead" | "thread.regenerateTitle" => {
                let Some(thread) = self.open.clone() else { return false };
                let regenerates = command == "thread.regenerateTitle";
                let command = if regenerates {
                    json!({ "type": "thread.metadata.update", "threadId": thread, "regenerateTitle": true })
                } else {
                    json!({ "type": "thread.mark-unread", "threadId": thread })
                };
                self.command("The thread was not changed", command);
            }
            CHAT => return self.go_to_chat(ui),
            "window.new" => self.open_window(None),
            "tips.toggle" => self.toggle_tips(),
            "project.existing" => self.open_projects(),
            "project.folder" => self.open_folder(),
            "project.close" => match self.stored.active.clone() {
                Some(project) => self.close_tab(&project),
                None => self.say("Home always stays open."),
            },
            _ => return false,
        }
        true
    }

    /// A link that opens the thread, also on a phone. A message with it opens the thread here.
    pub fn thread_link(&self, thread: &str) -> String {
        format!("{HOSTED}{}/{}", encoded(&self.config.environment), encoded(thread))
    }

    /// Opens a thread that a link names, instead of handing the link to the browser.
    pub fn follow_thread_links(&mut self, ctx: &egui::Context) {
        let mut wanted = None;
        let mut elsewhere = false;
        let (mut file, mut page) = (None, None);
        ctx.output_mut(|output| {
            output.commands.retain(|command| {
                let egui::OutputCommand::OpenUrl(link) = command else { return true };
                if let Some(address) = link.url.strip_prefix(crate::links::FILE) {
                    file = Some(address.to_owned());
                    return false;
                }
                let named = thread_of(&link.url);
                // Another computer can have a copy of a thread here, and the link means that one.
                let here = |computer: &Option<String>| {
                    computer.as_ref().is_none_or(|computer| *computer == self.config.environment)
                };
                elsewhere |= named.as_ref().is_some_and(|(computer, _)| !here(computer));
                let thread = named.filter(|(computer, _)| here(computer)).map(|(_, thread)| thread);
                let thread = thread.filter(|thread| self.shell.threads.contains_key(thread));
                // The browser knows nothing of links that only this app has.
                let mut stays = thread.is_none() && !link.url.starts_with("t3-");
                if stays && !link.new_tab {
                    (page, stays) = (Some(link.url.clone()), false);
                }
                wanted = thread.or(wanted.take());
                stays
            });
        });
        if let Some(file) = file {
            self.open_file_link(&file);
        }
        if let Some(page) = page {
            // Also from a page over the window, which makes room for it.
            self.sheet = None;
            self.open_page_tab(&page, crate::browser::DEFAULT);
        }
        match wanted {
            Some(thread) => self.go_to_thread(&thread),
            None if elsewhere => self.say("This link is for a thread on another computer."),
            None => {}
        }
    }
}

const HOSTED: &str = "https://app.t3.codes/threads/";

fn encoded(text: &str) -> String {
    let safe = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte);
    text.bytes().map(|byte| if safe(byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") }).collect()
}

pub fn decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        rest = after;
        if *first == b'%' {
            let code = std::str::from_utf8(rest.get(..2)?).ok()?;
            bytes.push(u8::from_str_radix(code, 16).ok()?);
            rest = &rest[2..];
        } else {
            bytes.push(*first);
        }
    }
    String::from_utf8(bytes).ok()
}

/// The thread that a link names, and the server it is on if the link says so.
pub fn thread_of(link: &str) -> Option<(Option<String>, String)> {
    if let Some(path) = link.strip_prefix(HOSTED).or_else(|| link.strip_prefix("t3-thread://v2/")) {
        let (computer, thread) = path.split_once('/')?;
        return Some((Some(decoded(computer)?), decoded(thread)?));
    }
    Some((None, decoded(link.strip_prefix("t3-thread://v1/")?)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command<'a>(all: &'a Shortcuts, key: Key, modifiers: Modifiers, now: &[&str]) -> Option<&'a str> {
        all.find(&names(key, Some(key)), modifiers, &|name| now.contains(&name)).map(|rule| &*rule.command)
    }

    #[test]
    fn a_web_link_opens_beside_the_chat_and_with_a_key_held_outside() {
        let (mut app, _wire) = crate::app::fake::window();
        app.sheet = Some(Sheet::Usage);
        let click = |app: &mut App, new_tab: bool| {
            let ctx = app.ctx.clone();
            let out = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.ctx().open_url(egui::OpenUrl { url: "https://example.com/a".into(), new_tab });
                app.follow_thread_links(ui.ctx());
            });
            let mut out = out;
            out.textures_delta.clear();
            out.platform_output.commands.len()
        };
        assert_eq!((click(&mut app, true), app.viewers.tabs.len()), (1, 0));
        assert_eq!((click(&mut app, false), app.viewers.tabs.len(), app.sheet), (0, 1, None));
        let [View::Page(tab)] = app.viewers.tabs.as_slice() else { panic!("no page") };
        assert_eq!(app.browser.tabs[tab].url, "https://example.com/a");
    }

    #[test]
    fn own_keys_take_the_place_of_the_usual_ones() {
        let mut all = Shortcuts::default();
        assert_eq!(command(&all, Key::B, Modifiers::CTRL, &[]), Some("sidebar.toggle"));
        assert_eq!(command(&all, Key::D, Modifiers::CTRL, &["terminalFocus"]), None);
        let shortcut = json!({ "key": "m", "modKey": true, "ctrlKey": false, "shiftKey": false, "altKey": false, "metaKey": false });
        let when = json!({ "type": "not", "node": { "type": "identifier", "name": "terminalFocus" } });
        all.learn(&json!([{ "command": "sidebar.toggle", "shortcut": shortcut, "whenAst": when }]));
        assert_eq!(command(&all, Key::B, Modifiers::CTRL, &[]), None);
        assert_eq!(command(&all, Key::M, Modifiers::CTRL, &[]), Some("sidebar.toggle"));
        assert_eq!(command(&all, Key::M, Modifiers::CTRL, &["terminalFocus"]), None);
        assert_eq!(command(&all, Key::N, Modifiers::CTRL, &[]), Some("chat.new"));
        assert_eq!(all.label("sidebar.toggle"), "Ctrl+M");
        assert_eq!(all.label("thread.settle"), "Ctrl+Shift+S");
    }

    #[test]
    fn signs_are_found_by_their_place_and_letters_are_not() {
        assert_eq!(names(Key::Exclamationmark, Some(Key::Num1)), ["!", "1"]);
        assert_eq!(names(Key::A, Some(Key::Q)), ["a"]);
        assert_eq!(names(Key::ArrowUp, Some(Key::ArrowUp)), ["arrowup"]);
        assert_eq!(names(Key::Minus, Some(Key::Minus)), ["-"]);
    }

    #[test]
    fn links_to_threads_are_read() {
        assert_eq!(encoded("a b/ü"), "a%20b%2F%C3%BC");
        let there = |thread: &str| Some((Some("home".to_owned()), thread.to_owned()));
        assert_eq!(thread_of("https://app.t3.codes/threads/home/a%20b%2F%C3%BC"), there("a b/ü"));
        assert_eq!(thread_of("t3-thread://v1/x"), Some((None, "x".into())));
        assert_eq!(thread_of("t3-thread://v2/home/x"), there("x"));
        assert_eq!(thread_of("https://app.t3.codes/threads/home"), None);
        assert_eq!(thread_of("https://example.com/threads/a/b"), None);
    }
}
