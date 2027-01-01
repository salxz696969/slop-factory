//! The keys that do something everywhere in a window. The usual ones stand in the table of `commands.rs`, and the person's
//! own from `keybindings.json` take their place.

use crate::app::App;
use crate::commands::{ACTIONS, FIRST, find};
use crate::composer::take_events;
use crate::keys::{Chord, names, read};
use crate::log::Area;
use crate::pages::Sheet;
use crate::panes::Wish;
use crate::viewers::View;
use eframe::egui::{self, Event, Key, Modifiers, Ui};
use serde_json::{Value, json};
use std::collections::HashMap;

/// The web app writes its usual keys into the file, so they are no choice of the person. Where this app has other usual
/// keys for the same command, such entries do not count. The settings write "ctrl" and never "mod", so what is chosen
/// there always counts. Nor can Ctrl+Enter be chosen there, which the message box has for itself.
const OF_WEB_APP: [(&str, &[&str]); 15] = [
    ("chat.new", &["ctrl+n", "ctrl+shift+o"]),
    ("composer.effort", &["ctrl+shift+e"]),
    ("navigation.back", &["ctrl+["]),
    ("navigation.forward", &["ctrl+]"]),
    ("terminal.toggle", &["ctrl+j"]),
    ("usage.open", &["ctrl+u"]),
    ("chat.newWithoutProject", &["ctrl+alt+n"]),
    ("diff.toggle", &["ctrl+d"]),
    ("preview.refresh", &["ctrl+r"]),
    ("preview.toggle", &["ctrl+shift+j"]),
    ("preview.zoomIn", &["ctrl+=", "ctrl++"]),
    ("rightPanel.toggleMaximized", &["ctrl+alt+e"]),
    ("thread.steerQueuedMessage", &["ctrl+shift+enter", "ctrl+enter"]),
    ("thread.next", &["ctrl+tab"]),
    ("thread.previous", &["ctrl+shift+tab"]),
];

/// The condition of an entry that takes all keys from its command. The web app knows it too.
const NEVER: &str = "false";

#[derive(Clone, Debug, PartialEq)]
struct Rule {
    chord: Chord,
    command: String,
    /// The condition in the form in which the server sends it, or nothing.
    when: Value,
    /// Written with "mod", as the web app does it.
    is_mod: bool,
    is_own: bool,
}

/// Keys that two actions have in the same place.
#[derive(Clone, Debug, PartialEq)]
pub struct Clash {
    pub keys: String,
    pub other: &'static str,
    /// This action gets the keys, and not the other one.
    pub wins: bool,
}

/// What an entry of the file says for one key of a command.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub key: String,
    pub when: String,
}

pub struct Shortcuts {
    rules: Vec<Rule>,
    /// What is asked for in each picture, worked out when the rules change.
    labels: HashMap<String, Vec<String>>,
    clashes: HashMap<String, Vec<Clash>>,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self::of(usual_rules().collect())
    }
}

/// A condition as the server sends it, from the few signs that the table uses.
fn condition(text: &str) -> Value {
    let one = |name: &str| match name.strip_prefix('!') {
        Some(name) => json!({ "type": "not", "node": { "type": "identifier", "name": name } }),
        None => json!({ "type": "identifier", "name": name }),
    };
    let both = |left, right| json!({ "type": "and", "left": left, "right": right });
    text.split(" && ").filter(|name| !name.is_empty()).map(one).reduce(both).unwrap_or_default()
}

/// The words of such a condition, for the file.
fn words_of(when: &Value) -> String {
    let part = |name: &str| words_of(&when[name]);
    match when["type"].as_str() {
        Some("identifier") => when["name"].as_str().unwrap_or_default().to_owned(),
        Some("not") if when["node"]["type"] == "identifier" => format!("!{}", part("node")),
        Some("not") => format!("!({})", part("node")),
        Some(kind) => {
            let side = |name: &str| match when[name]["type"].as_str() {
                Some("and" | "or") if when[name]["type"] != kind => format!("({})", part(name)),
                _ => part(name),
            };
            format!("{} {} {}", side("left"), if kind == "and" { "&&" } else { "||" }, side("right"))
        }
        None => String::new(),
    }
}

fn usual_rules() -> impl Iterator<Item = Rule> {
    let rule = |id: &str, keys: &str, when: &str| Rule {
        chord: read(keys).ok().and_then(|mut all| all.pop()).expect("the table has keys that can be read"),
        command: id.to_owned(),
        when: condition(when),
        is_mod: false,
        is_own: false,
    };
    ACTIONS.iter().flat_map(move |action| action.keys.iter().map(move |(keys, when)| rule(action.id, keys, when)))
}

fn own_rule(rule: &Value) -> Option<Rule> {
    let shortcut = &rule["shortcut"];
    let held = |name: &str| shortcut[name] == true;
    // The Windows key belongs to Windows.
    (!held("metaKey")).then_some(())?;
    let held = [held("ctrlKey") || held("modKey"), held("shiftKey"), held("altKey")];
    // What another app does with a key says nothing about this one.
    let command = rule["command"].as_str().filter(|command| find(command).is_some())?.to_owned();
    let (chord, when) = (Chord::new(shortcut["key"].as_str()?, held), rule["whenAst"].clone());
    // Older keybindings files still assign plain Escape to Stop.
    if command == "thread.stop" && chord.text() == "escape" {
        return None;
    }
    Some(Rule { chord, command, when, is_mod: shortcut["modKey"] == true, is_own: true })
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

/// What is always so, or never.
fn constant(name: &str) -> Option<bool> {
    match name {
        "true" | "isDesktop" => Some(true),
        "isMac" => Some(crate::keys::MAC),
        NEVER => Some(false),
        _ => None,
    }
}

/// The place where a rule works: the fewest things that must be so. Nothing when it never works.
fn place_of(when: &Value) -> Option<Vec<&str>> {
    fn collect<'a>(when: &'a Value, all: &mut Vec<&'a str>) {
        if let Some(name) = when["name"].as_str().filter(|name| constant(name).is_none() && !all.contains(name)) {
            all.push(name);
        }
        ["node", "left", "right"].iter().filter_map(|part| when.get(part)).for_each(|part| collect(part, all));
    }
    let mut names = Vec::new();
    collect(when, &mut names);
    names.truncate(8);
    let mut masks: Vec<u32> = (0..1 << names.len()).collect();
    masks.sort_by_key(|mask| mask.count_ones());
    masks.into_iter().find_map(|mask| {
        let there: Vec<&str> =
            names.iter().enumerate().filter(|(place, _)| mask & (1 << place) != 0).map(|(_, name)| *name).collect();
        holds(when, &|name| is_in(&there, name)).then_some(there)
    })
}

fn is_in(place: &[&str], name: &str) -> bool {
    constant(name).unwrap_or_else(|| place.contains(&name))
}

/// Where the keys of a command work when that is not everywhere, in words.
fn place_name(when: &Value) -> &'static str {
    let place = place_of(when).unwrap_or_default();
    let is = |name: &str| place.contains(&name);
    match () {
        () if is("usagePageOpen") => "on the usage page",
        () if is("previewFocus") => "in a page of the browser",
        () if is("fileEditorFocus") => "in the file editor",
        () if is("filesFocus") => "in the files",
        () if is("terminalFocus") => "in the terminal",
        () if is("composerFocus") => "in the message box",
        () if is("composerEmpty") => "with an empty message box",
        () => "",
    }
}

fn is_usage(command: &str) -> bool {
    command.starts_with("usage.")
}

impl Rule {
    fn works(&self) -> bool {
        place_of(&self.when).is_some()
    }

    fn has(&self, chord: &Chord) -> bool {
        self.chord.usual() == chord.usual()
    }

    /// Whether there is a place where both rules work.
    fn meets(&self, other: &Rule) -> bool {
        let (Some(own), Some(theirs)) = (place_of(&self.when), place_of(&other.when)) else { return false };
        // Over the usage page only its own keys work.
        let on_usage = |place: &[&str]| place.contains(&"usagePageOpen");
        if on_usage(&own) != on_usage(&theirs) && !(is_usage(&self.command) && is_usage(&other.command)) {
            return false;
        }
        holds(&other.when, &|name| is_in(&own, name)) || holds(&self.when, &|name| is_in(&theirs, name))
    }
}

impl Shortcuts {
    fn of(rules: Vec<Rule>) -> Self {
        let mut all = Self { rules, labels: HashMap::new(), clashes: HashMap::new() };
        for action in ACTIONS {
            let labels = all.find_labels(action.id);
            let clashes = all.find_clashes(action.id);
            all.labels.insert(action.id.to_owned(), labels);
            if !clashes.is_empty() {
                all.clashes.insert(action.id.to_owned(), clashes);
            }
        }
        all
    }

    /// Takes the rules of the server. Commands that are in them lose their usual keys.
    pub fn learn(&mut self, rules: &Value) {
        let mut own: Vec<Rule> = rules.as_array().into_iter().flatten().filter_map(own_rule).collect();
        let from_web = |rule: &Rule| {
            let known = OF_WEB_APP.iter().find(|(command, _)| *command == rule.command);
            let from_web = rule.is_mod || matches!(&*rule.chord.text(), "ctrl+enter" | "ctrl+tab" | "ctrl+shift+tab");
            from_web && known.is_some_and(|(_, keys)| keys.contains(&&*rule.chord.text()))
        };
        let chosen: Vec<String> = own.iter().filter(|rule| !from_web(rule)).map(|rule| rule.command.clone()).collect();
        own.retain(|rule| chosen.contains(&rule.command));
        let mut all: Vec<Rule> = usual_rules().collect();
        all.retain(|usual| own.iter().all(|rule| rule.command != usual.command));
        all.extend(own);
        *self = Self::of(all);
    }

    /// The command of a key. Later rules win, so the person's own come first.
    fn find(&self, names: &[String], modifiers: Modifiers, is: &impl Fn(&str) -> bool) -> Option<&Rule> {
        let fits = |rule: &&Rule| rule.chord.is_pressed(names, modifiers) && holds(&rule.when, is);
        self.rules.iter().rev().find(fits)
    }

    fn rules_of<'a>(&'a self, command: &'a str) -> impl Iterator<Item = &'a Rule> {
        self.rules.iter().filter(move |rule| rule.command == command && rule.works())
    }

    /// The keys that run a command in its place. Keys that another action takes there are left out.
    fn find_labels(&self, command: &str) -> Vec<String> {
        let runs = |rule: &&Rule| {
            let place = place_of(&rule.when).unwrap_or_default();
            let fits = |other: &&Rule| other.has(&rule.chord) && holds(&other.when, &|name| is_in(&place, name));
            self.rules.iter().rev().find(fits).is_some_and(|first| first.command == command)
        };
        let mut labels: Vec<String> = Vec::new();
        for label in self.rules_of(command).filter(runs).map(|rule| rule.chord.usual().label()) {
            if !labels.contains(&label) {
                labels.push(label);
            }
        }
        labels
    }

    fn find_clashes(&self, command: &str) -> Vec<Clash> {
        let mut all: Vec<Clash> = Vec::new();
        for (place, rule) in self.rules.iter().enumerate().filter(|(_, rule)| rule.command == command) {
            for (other, its) in self.rules.iter().enumerate() {
                if its.command == command || !its.has(&rule.chord) || !rule.meets(its) {
                    continue;
                }
                let Some(name) = crate::commands::name_of(&its.command) else { continue };
                let clash = Clash { keys: rule.chord.usual().label(), other: name, wins: place > other };
                if !all.contains(&clash) {
                    all.push(clash);
                }
            }
        }
        all
    }

    /// How a key is called when it is one of this command now.
    pub fn keys_for(
        &self,
        command: &str,
        key: Key,
        place: Option<Key>,
        modifiers: Modifiers,
        is: &impl Fn(&str) -> bool,
    ) -> Option<String> {
        let rule = self.find(&names(key, place), modifiers, is).filter(|rule| rule.command == command);
        rule.map(|rule| rule.chord.usual().label())
    }

    /// The keys of these commands, for those who have to know them before they are pressed.
    pub fn keys_of(&self, commands: &[&str]) -> Vec<(Key, Modifiers)> {
        let rules = self.rules.iter().filter(|rule| commands.contains(&&*rule.command) && rule.works());
        let of = |rule: &Rule| {
            let chord = rule.chord.usual();
            let modifiers = chord.modifiers;
            chord.keys().map(|key| (key, modifiers)).collect::<Vec<_>>()
        };
        rules.flat_map(of).collect()
    }

    /// The command of a key where only these conditions hold.
    pub fn command_of(&self, key: Key, modifiers: Modifiers, holding: &[&str]) -> Option<String> {
        self.find(&names(key, Some(key)), modifiers, &|name| is_in(holding, name)).map(|rule| rule.command.clone())
    }

    /// The keys of a command as a person reads them, as in "Ctrl+Shift+S". Nothing when it has none that work.
    pub fn label(&self, command: &str) -> String {
        self.labels(command).first().cloned().unwrap_or_default()
    }

    pub fn labels(&self, command: &str) -> &[String] {
        self.labels.get(command).map(Vec::as_slice).unwrap_or_default()
    }

    // --- For the page of the settings ---

    /// All keys that a command was given, also those that another action takes.
    pub fn chords(&self, command: &str) -> Vec<Chord> {
        let mut all: Vec<Chord> = Vec::new();
        for rule in self.rules_of(command) {
            let chord = rule.chord.usual();
            if !all.contains(&chord) {
                all.push(chord);
            }
        }
        all
    }

    pub fn clashes(&self, command: &str) -> &[Clash] {
        self.clashes.get(command).map(Vec::as_slice).unwrap_or_default()
    }

    /// Clashes that `chords` would have if given to `command` now, before saving.
    pub fn clashes_for(&self, command: &str, chords: &[Chord]) -> Vec<Clash> {
        if is_same(chords, &self.chords(command)) {
            return self.clashes(command).to_vec();
        }
        let usual: Vec<Rule> = usual_rules().filter(|rule| rule.command == command).collect();
        let known: Vec<&Rule> = self.rules_of(command).chain(&usual).collect();
        let fallback = find(command).map_or("", |action| action.part.when());
        let mut all: Vec<Clash> = Vec::new();
        for chord in chords {
            let when = known
                .iter()
                .find(|rule| rule.has(chord))
                .or(known.first())
                .map_or_else(|| condition(fallback), |rule| rule.when.clone());
            let candidate =
                Rule { chord: chord.usual(), command: command.to_owned(), when, is_mod: false, is_own: true };
            for its in &self.rules {
                if its.command == command || !its.has(chord) || !candidate.meets(its) {
                    continue;
                }
                let Some(name) = crate::commands::name_of(&its.command) else { continue };
                let clash = Clash { keys: chord.usual().label(), other: name, wins: true };
                if !all.contains(&clash) {
                    all.push(clash);
                }
            }
        }
        all
    }

    /// Whether a command has other keys than the usual ones.
    pub fn is_changed(&self, command: &str) -> bool {
        let is_own = self.rules.iter().any(|rule| rule.is_own && rule.command == command);
        is_own && !is_same(&self.chords(command), &usual_chords(command))
    }

    /// Where the keys of a command work, when that is not everywhere.
    pub fn place(&self, command: &str) -> &'static str {
        let action = find(command);
        // The usual keys say it best: Alt+Shift+4 works in more places than Ctrl+D.
        let usual = action.map_or("", |action| action.keys.last().map_or(action.part.when(), |(_, when)| when));
        place_name(&condition(usual))
    }

    /// Whether a letter alone can be a shortcut of this command.
    pub fn is_alone(&self, command: &str) -> bool {
        self.place(command) == "on the usage page"
    }

    /// The entries for the file that give a command these keys. None when they are the usual ones, because then no entry
    /// is needed. A key that the command had keeps its condition, and a new one gets that of the first.
    pub fn entries(&self, command: &str, chords: &[Chord]) -> Vec<Entry> {
        let usual = usual_chords(command);
        if is_same(chords, &usual) {
            return Vec::new();
        }
        if chords.is_empty() {
            let key = usual.first().map_or_else(|| "f24".to_owned(), Chord::text);
            return vec![Entry { key, when: NEVER.into() }];
        }
        let usual: Vec<Rule> = usual_rules().filter(|rule| rule.command == command).collect();
        let known: Vec<&Rule> = self.rules_of(command).chain(&usual).collect();
        let when = |chord: &Chord| {
            let same = known.iter().find(|rule| rule.has(chord)).or(known.first());
            same.map_or_else(
                || find(command).map_or("", |action| action.part.when()).into(),
                |rule| words_of(&rule.when),
            )
        };
        chords.iter().map(|chord| Entry { key: chord.text(), when: when(chord) }).collect()
    }
}

fn is_same(some: &[Chord], others: &[Chord]) -> bool {
    let within = |some: &[Chord], others: &[Chord]| {
        some.iter().all(|chord| others.iter().any(|other| other.usual() == chord.usual()))
    };
    within(some, others) && within(others, some)
}

pub fn usual_chords(command: &str) -> Vec<Chord> {
    usual_rules().filter(|rule| rule.command == command).map(|rule| rule.chord).collect()
}

/// Keys that are held with another one also come alone.
pub fn is_held(key: Key) -> bool {
    use Key::*;
    matches!(key, ShiftLeft | ShiftRight | ControlLeft | ControlRight | AltLeft | AltRight)
}

fn is_digit(key: Key, place: Option<Key>) -> bool {
    names(key, place).iter().any(|name| matches!(name.as_bytes(), [digit] if (b'1'..=b'9').contains(digit)))
}

pub fn key_hint(words: &str, keys: &str) -> String {
    if keys.is_empty() { words.to_owned() } else { format!("{words} ({keys})") }
}

impl App {
    /// Whether a condition of a rule holds. `undoes` when Ctrl+Z is for the thread list now.
    pub fn holds_now(&self, ui: &Ui, name: &str, undoes: bool) -> bool {
        match name {
            "fileEditorFocus" => self.focused_editor(),
            "filesFocus" => self.is_in_files(),
            "terminalFocus" => self.terminals.shown && self.area == Area::Terminal,
            "terminalOpen" => self.terminals.shown,
            "editableFocus" => ui.ctx().egui_wants_keyboard_input() && !undoes,
            "composerFocus" => ui.memory(|m| m.focused()).is_some_and(|id| self.is_any_message_box(ui.ctx(), id)),
            "composerEmpty" => self.is_box_empty(ui.ctx()),
            "turnRunning" => self.ui_busy(),
            "draftThreadRoute" => self.open.is_none(),
            "rightPanelOpen" => self.viewers.shown() || self.column().is_some() || self.browser_shown(),
            "previewFocus" => self.is_in_browser(),
            "previewOpen" => self.front_page().is_some(),
            "usagePageOpen" => self.sheet == Some(Sheet::Usage),
            "otherFieldFocus" => self.is_in_other_field(ui),
            _ => constant(name).unwrap_or(false),
        }
    }

    /// The command of a key as things are now, and its keys as a person reads them.
    pub fn command_for(&self, ui: &Ui, key: Key, place: Option<Key>, modifiers: Modifiers) -> Option<(String, String)> {
        let rule = self.shortcuts.find(&names(key, place), modifiers, &|name| self.holds_now(ui, name, false))?;
        Some((rule.command.clone(), rule.chord.usual().label()))
    }

    /// Words with the keys of a command behind them, as hovers have them. Without keys only the words.
    pub fn with_keys(&self, words: &str, command: &str) -> String {
        key_hint(words, self.shortcuts.labels(command).first().map_or("", String::as_str))
    }

    /// Runs the commands of the keys that were pressed since the last picture.
    pub fn run_shortcuts(&mut self, ui: &Ui) {
        let asks = self.sheet.is_none() && self.asks_question();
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
            let undoes = std::mem::take(&mut self.undo.has_key);
            let is = |name: &str| self.holds_now(ui, name, undoes);
            // Escape closes the menu or leaves the field, and stops nothing behind it.
            let elsewhere = self.keyboard.leaves_field || self.choosing || egui::Popup::is_any_open(ui.ctx());
            if !(modifiers.ctrl || modifiers.alt) && elsewhere {
                continue;
            }
            // While a question is open these keys choose its answers.
            if asks && modifiers.alt && !modifiers.ctrl && !modifiers.shift && is_digit(key, place) {
                continue;
            }
            let Some(rule) = self.shortcuts.find(&names(key, place), modifiers, &is) else { continue };
            let (command, label) = (rule.command.clone(), rule.chord.usual().label());
            let on_page = is_usage(&command) || command == "idea.write";
            if (self.sheet.is_none() || on_page) && self.run_command(ui, &command) {
                ui.input_mut(|input| take_events(input, key));
                self.log_command(&command, Some(&label));
            }
        }
        let in_terminal = self.terminals.shown && self.area == Area::Terminal;
        if cfg!(target_os = "macos") && !in_terminal {
            ui.input_mut(|input| crate::keys::give_back_command(&mut input.events));
        }
    }

    /// An agent waits for one of several answers.
    pub fn asks_question(&self) -> bool {
        self.conversation.open_request().is_some_and(|request| request.kind == "user_input")
    }

    /// Does what the command says. Gives whether there is such a command, and something for it to do.
    pub fn run_command(&mut self, ui: &Ui, command: &str) -> bool {
        // These open something in the chat, so it has to be seen.
        let in_chat = ["chat.find", "modelPicker.toggle"].contains(&command) || command.starts_with("composer.");
        if in_chat && self.views_cover_chat() {
            self.uncover_chat();
        }
        if let Some((_, group)) = FIRST.iter().find(|(id, _)| *id == command) {
            let first = self.listed(*group).first().map(|thread| thread.id.clone());
            match first {
                Some(first) => self.go_to_thread(&first),
                None => self.say(format!("No threads in {}.", group.name())),
            }
            return true;
        }
        match command {
            crate::to_box::COMMAND => self.go_to_box(ui.ctx()),
            crate::floating::COMMAND => self.toggle_float(ui.ctx()),
            "sidebar.toggle" => self.toggle_list(),
            crate::talk::COMMAND => self.toggle_talk(),
            crate::outside::COMMAND => self.toggle_outside(),
            "navigation.back" | "navigation.forward" => {
                let threads = &self.shell.threads;
                let there = |id: &str| threads.contains_key(id);
                if let Some(thread) = self.visited.step(command == "navigation.back", there) {
                    self.go_to_thread(&thread);
                }
            }
            "terminal.toggle" => self.toggle_terminals(),
            "rightPanel.toggle" => self.toggle_panel(),
            "rightPanel.toggleMaximized" if self.viewers.shown() || self.browser_shown() => self.toggle_full_views(),
            "rightPanel.close" if self.open_float().is_some() && self.has_keyboard_in_float(ui.ctx()) => {
                let id = self.open_float().unwrap_or_default().to_owned();
                self.end_side(&id);
            }
            "rightPanel.close" if self.is_in_browser() => self.close_browser_tab(self.browser.active_tab),
            "rightPanel.close" if self.viewers.shown() => self.close_tab_of_view(self.viewers.active),
            "rightPanel.close" if self.column().is_some() => {
                let id = self.column().unwrap_or_default().to_owned();
                self.end_side(&id);
            }
            "rightPanel.close" if self.browser_shown() => self.close_browser_tab(self.browser.active_tab),
            "rightPanel.close" if self.open_float().is_some() => {
                let id = self.open_float().unwrap_or_default().to_owned();
                self.end_side(&id);
            }
            "view.reopenClosed" => return self.reopen_closed(),
            "diff.toggle" => self.toggle_view(View::Changes),
            "repo.toggle" => self.toggle_view(View::Repo),
            "layout.files" => self.toggle_view(View::Files),
            "layout.chat" => {
                self.uncover_chat();
                self.composer.focus = true;
            }
            "layout.chatWider" => self.widen_chat(40.0),
            "layout.chatNarrower" => self.widen_chat(-40.0),
            "layout.terminalTaller" | "layout.terminalShorter" => {
                let step = if command == "layout.terminalTaller" { 40.0 } else { -40.0 };
                self.terminals.height = (self.terminals.height + step).clamp(80.0, 700.0);
            }
            "side.toggle" => self.toggle_side(),
            "terminal.new" => return self.wish_for_terminal(Wish::New),
            "terminal.split" => return self.wish_for_terminal(Wish::Split { stacked: false }),
            "terminal.splitVertical" => return self.wish_for_terminal(Wish::Split { stacked: true }),
            "terminal.close" => return self.wish_for_terminal(Wish::Close),
            "terminal.previous" => return self.wish_for_terminal(Wish::Step(-1)),
            "terminal.next" => return self.wish_for_terminal(Wish::Step(1)),
            "preview.toggle" => self.toggle_view(View::Browser),
            crate::commands::FOCUS_PAGE => self.move_into_or_out_of_page(ui.ctx()),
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
                if self.sheet != Some(Sheet::Usage) {
                    // The limits have no period, so from elsewhere the costs show it.
                    self.stored.usage_tab = self.stored.usage_tab.max(1);
                    self.open_sheet(Sheet::Usage);
                }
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
            // In a side chat it stops the reply there, and never the one of the main chat.
            "thread.stop" if self.side_has_keyboard(ui.ctx()) => return self.stop_side(ui.ctx()),
            "thread.stop" if self.ui_busy() => self.stop(),
            "thread.steerQueuedMessage" => return self.send_first_waiting(),
            // With words in the box the key is for moving in them.
            "thread.editQueuedMessage" if !self.has_text() => return self.edit_last_waiting(),
            "thread.cancelQueuedMessage" => return self.cancel_last_waiting(),
            "thread.approve" => return self.decide_open_approval("accept"),
            "thread.decline" => return self.decide_open_approval("decline"),
            "chat.new" => self.new_agent(),
            "chat.newWithoutProject" => {
                self.stored.active = None;
                self.show_draft();
            }
            "chat.find" => self.open_find(),
            "threadSearch.focus" => self.open_search(),
            "modelPicker.toggle" => self.composer.show_models = true,
            "composer.effort" => {
                if !self.has_effort() {
                    return false;
                }
                self.composer.opens = Some("effort");
            }
            "composer.decreaseEffort" => return self.step_effort(false),
            "composer.increaseEffort" => return self.step_effort(true),
            "composer.mode" => self.composer.opens = Some("mode"),
            "composer.context" => self.composer.opens = Some("context"),
            "composer.compact" => return self.compact(),
            "composer.workspace" if self.open.is_none() => self.composer.opens = Some("workspace"),
            "composer.branch" if self.open.is_none() => self.composer.opens = Some("branch"),
            "thread.next" | "thread.previous" => return self.switch_threads(ui, command == "thread.previous"),
            "thread.settle" => self.settle_open(),
            "thread.undo" => return self.undo_last(),
            "thread.pin" => self.toggle_pin(),
            "thread.export" => match self.open.clone() {
                Some(id) => self.save_chat(&id),
                None => return false,
            },
            "thread.copyReference" => match self.open.clone() {
                Some(thread) => {
                    ui.copy_text(self.thread_link(&thread));
                    self.say("Thread copied");
                }
                None => return false,
            },
            "thread.toggleRead" => {
                let Some(thread) = self.open.clone() else { return false };
                self.mark_unread(&thread);
            }
            "thread.regenerateTitle" => {
                let Some(thread) = self.open.clone() else { return false };
                let command = json!({ "type": "thread.metadata.update", "threadId": thread, "regenerateTitle": true });
                self.command("The thread was not changed", command);
            }
            "thread.copyId" | "thread.copyBranch" | "thread.copyPath" => {
                let Some(text) = self.text_to_copy(command) else { return false };
                ui.copy_text(text);
            }
            "thread.newBeside" => {
                let Some(thread) = self.open_thread().cloned() else { return false };
                self.draft_beside(&thread);
            }
            "thread.rename" if self.open.is_some() => self.rename_open(),
            "thread.move" => {
                let Some(thread) = self.open_thread().filter(|it| it.can_move()) else { return false };
                let thread = thread.id.clone();
                self.choose_project_for(&thread);
            }
            "thread.restart" => {
                let Some(thread) = self.open.clone() else { return false };
                self.restart_agent(&thread);
            }
            "thread.delete" => {
                let Some(thread) = self.open_thread() else { return false };
                let (id, title) = (thread.id.clone(), thread.title.clone());
                self.question = Some(crate::actions::Question::DeleteThread { id, title });
            }
            "composer.attach" => self.choose_files(),
            crate::dictation::COMMAND => self.toggle_dictation(),
            "file.selectNext" | "file.selectAllMatches" => {
                return self.select_matches(command == "file.selectAllMatches");
            }
            "file.next" | "file.previous" | "file.right" | "file.left" => return self.step_file(command),
            "file.save" => return self.save_front_file(),
            "file.toggleWrap" => return self.toggle_view_wrap(),
            "file.toggleTree" => return self.toggle_view_tree(),
            "file.togglePreview" => return self.toggle_markdown_source(),
            "file.toggleSplitPreview" => return self.toggle_markdown_split(),
            "file.copyContents" => return self.copy_open_file(ui),
            "file.refresh" => return self.refresh_active_view(),
            "diff.toggleSplit" => return self.toggle_diff_split(),
            "diff.toggleWhitespace" => return self.toggle_diff_whitespace(),
            "diff.toggleFoldAll" => return self.toggle_fold_all(),
            "chat.newIn" => self.choose_project_for_new(),
            "project.new" if !self.config.new_projects.is_empty() => self.open_new_project(),
            "project.add" => self.open_add_project(),
            "tab.new" => self.new_tab(),
            "tab.duplicate" => match self.stored.active.clone() {
                Some(tab_id) => {
                    self.duplicate_tab(&tab_id);
                }
                None => self.say("Home cannot be duplicated."),
            },
            "project.next" => self.step_tab(1),
            "project.previous" => self.step_tab(-1),
            "idea.write" => self.open_idea_box(),
            "activity.open" => self.open_sheet(Sheet::Activity),
            "settings.open" => self.open_sheet(Sheet::Settings),
            "look.open" => self.open_look_page(),
            "welcome.open" => self.open_welcome(),
            "look.light" => self.turn_light(ui.ctx()),
            "shortcuts.open" => self.open_shortcut_page(),
            "upstream.open" => self.open_sheet(Sheet::Upstream),
            "update.open" if self.update.is_able() => self.open_update(),
            "window.new" => self.open_window(None),
            zoom if zoom.starts_with("zoom.") => self.zoom_by(ui.ctx(), crate::zoom::step_of(zoom), None),
            "tips.toggle" => self.toggle_tips(),
            "project.existing" => self.open_projects(),
            "project.folder" => self.open_folder(),
            "project.close" => match self.stored.active.clone() {
                Some(tab_id) => self.close_tab_by_id(&tab_id),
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
        assert_eq!((click(&mut app, true), app.browser.order.len()), (1, 0));
        assert_eq!((click(&mut app, false), app.browser.order.len(), app.sheet), (0, 1, None));
        assert!(app.viewers.tabs.is_empty());
        let tab = &app.browser.order[0];
        assert_eq!(app.browser.tabs[tab].url, "https://example.com/a");
    }

    #[test]
    fn own_keys_take_the_place_of_the_usual_ones() {
        let mut all = Shortcuts::default();
        assert_eq!(command(&all, Key::B, Modifiers::CTRL, &[]), Some("sidebar.toggle"));
        assert_eq!(command(&all, Key::D, Modifiers::CTRL, &["terminalFocus"]), Some("terminal.split"));
        let shortcut = json!({ "key": "m", "modKey": true, "ctrlKey": false, "shiftKey": false, "altKey": false, "metaKey": false });
        let when = json!({ "type": "not", "node": { "type": "identifier", "name": "terminalFocus" } });
        all.learn(&json!([{ "command": "sidebar.toggle", "shortcut": shortcut, "whenAst": when }]));
        assert_eq!(command(&all, Key::B, Modifiers::CTRL, &[]), None);
        assert_eq!(command(&all, Key::M, Modifiers::CTRL, &[]), Some("sidebar.toggle"));
        assert_eq!(command(&all, Key::M, Modifiers::CTRL, &["terminalFocus"]), None);
        assert_eq!(command(&all, Key::O, Modifiers::CTRL, &[]), Some("project.folder"));
        assert_eq!(all.label("sidebar.toggle"), "Ctrl+M");
        assert_eq!(all.label("thread.settle"), "Ctrl+Shift+S");
    }

    /// A rule as the server sends it.
    fn rule(command: &str, keys: &str, when: &str) -> Value {
        let is_mod = keys.contains("mod+");
        let chord = read(keys).unwrap().remove(0);
        let Modifiers { ctrl, shift, alt, .. } = chord.modifiers;
        let shortcut = json!({ "key": chord.key, "modKey": is_mod, "ctrlKey": ctrl && !is_mod, "shiftKey": shift, "altKey": alt, "metaKey": false });
        let mut rule = json!({ "command": command, "shortcut": shortcut });
        if !when.is_empty() {
            rule["whenAst"] = condition(when);
        }
        rule
    }

    fn with(rules: &[Value]) -> Shortcuts {
        let mut all = Shortcuts::default();
        all.learn(&json!(rules));
        all
    }

    #[test]
    fn the_usual_keys_do_not_take_each_other_away() {
        let all = Shortcuts::default();
        for action in ACTIONS {
            assert_eq!(all.clashes(action.id), [], "{}", action.id);
            assert_eq!(all.labels(action.id).len(), action.keys.len(), "{}", action.id);
            assert!(!all.is_changed(action.id));
        }
        let label = |command| all.label(command);
        assert_eq!((label("chat.new"), label("chat.newWithoutProject")), ("Ctrl+N".into(), "Ctrl+Alt+N".into()));
        assert_eq!((label("window.new"), label("layout.files")), ("Ctrl+Shift+N".into(), "Ctrl+Shift+E".into()));
        assert_eq!((label(crate::commands::FOCUS_PAGE), label("navigation.back")), ("F6".into(), "Alt+Left".into()));
        assert_eq!((label("thread.first.input"), label("idea.write")), ("Alt+2".into(), "Alt+Shift+N".into()));
        assert_eq!(all.labels("diff.toggle"), ["Ctrl+D", "Alt+Shift+4"]);
        assert_eq!(command(&all, Key::Equals, Modifiers::CTRL, &[]), None);
        assert_eq!(command(&all, Key::Equals, Modifiers::CTRL, &["previewFocus"]), None);
        let both = Modifiers::CTRL | Modifiers::SHIFT;
        let plus = |is: &[&str]| all.find(&names(Key::Plus, Some(Key::Equals)), both, &|it| is.contains(&it)).unwrap();
        assert_eq!((&*plus(&[]).command, &*plus(&["previewFocus"]).command), (crate::zoom::IN, "preview.zoomIn"));
    }

    #[test]
    fn every_default_shortcut_reaches_its_action_in_its_own_context() {
        let all = Shortcuts::default();
        for rule in usual_rules() {
            let context = place_of(&rule.when).unwrap();
            let key = rule.chord.keys().next().unwrap_or_else(|| panic!("No key for {}", rule.command));
            let mut modifiers = rule.chord.modifiers;
            let physical = match key {
                Key::Questionmark => Key::Slash,
                Key::Plus => Key::Equals,
                _ => key,
            };
            modifiers.shift |= physical != key;
            let pressed = names(key, Some(physical));
            let found = all.find(&pressed, modifiers, &|name| is_in(&context, name));
            assert_eq!(found.map(|it| &it.command), Some(&rule.command), "{pressed:?} {context:?}");
        }
    }

    #[test]
    fn new_shortcuts_work_in_their_own_surfaces() {
        let all = Shortcuts::default();
        let page = &["previewFocus"];
        assert_eq!(command(&all, Key::E, Modifiers::CTRL, &[]), Some("threadSearch.focus"));
        assert_eq!(command(&all, Key::Comma, Modifiers::CTRL, &[]), Some("settings.open"));
        assert_eq!(command(&all, Key::F2, Modifiers::NONE, &[]), Some("thread.rename"));
        assert_eq!(command(&all, Key::F2, Modifiers::NONE, &["otherFieldFocus"]), None);
        assert_eq!(command(&all, Key::ArrowLeft, Modifiers::ALT, page), Some("preview.back"));
        assert_eq!(command(&all, Key::ArrowRight, Modifiers::ALT, page), Some("preview.forward"));
        assert_eq!(command(&all, Key::F5, Modifiers::NONE, &[]), None);
        assert_eq!(command(&all, Key::F5, Modifiers::NONE, page), Some("preview.refresh"));
        assert_eq!(command(&all, Key::F5, Modifiers::CTRL, page), Some("preview.hardReload"));
    }

    #[test]
    fn question_mark_opens_shortcuts_unless_it_belongs_to_another_surface() {
        let all = Shortcuts::default();
        let names = names(Key::Questionmark, Some(Key::Slash));
        let get = |active: &str| all.find(&names, Modifiers::SHIFT, &|flag| flag == active);
        assert_eq!(get("").map(|rule| rule.command.as_str()), Some("shortcuts.open"));
        for active in ["editableFocus", "terminalFocus", "previewFocus"] {
            assert!(get(active).is_none(), "{active}");
        }
    }

    #[test]
    fn a_rule_for_a_command_that_is_not_here_takes_no_key() {
        let all = with(&[rule("theme.select", "ctrl+b", ""), rule("composer.stash", "mod+shift+s", "!terminalFocus")]);
        assert_eq!(command(&all, Key::B, Modifiers::CTRL, &[]), Some("sidebar.toggle"));
        assert_eq!(all.label("thread.settle"), "Ctrl+Shift+S");
        assert_eq!(all.clashes("sidebar.toggle"), []);
    }

    #[test]
    fn keys_that_another_action_took_are_not_shown() {
        let all = with(&[rule("chat.find", "ctrl+b", ""), rule("terminal.new", "ctrl+j", "terminalFocus")]);
        assert_eq!((all.label("sidebar.toggle"), all.label("chat.find")), (String::new(), "Ctrl+B".into()));
        let clash = |keys: &str, other, wins| Clash { keys: keys.into(), other, wins };
        assert_eq!(all.clashes("chat.find"), [clash("Ctrl+B", "Show or hide the thread list", true)]);
        assert_eq!(all.clashes("sidebar.toggle"), [clash("Ctrl+B", "Find in thread", false)]);
        // In the terminal another action has them, and everywhere else they still work.
        assert_eq!(all.label("terminal.toggle"), "Ctrl+J");
        assert_eq!(all.clashes("terminal.toggle"), [clash("Ctrl+J", "New terminal", false)]);
        // Two actions in different places can have the same keys.
        let all = with(&[rule("chat.new", "ctrl+n", "!terminalFocus")]);
        assert_eq!((all.clashes("chat.new"), all.label("terminal.new")), (&[][..], "Ctrl+N".into()));
    }

    #[test]
    fn a_command_can_have_no_keys() {
        let mut all = Shortcuts::default();
        let none = all.entries("sidebar.toggle", &[]);
        assert_eq!(none, [Entry { key: "ctrl+b".into(), when: "false".into() }]);
        all.learn(&json!([rule("sidebar.toggle", "ctrl+b", "false")]));
        assert_eq!(command(&all, Key::B, Modifiers::CTRL, &[]), None);
        assert_eq!((all.label("sidebar.toggle"), all.chords("sidebar.toggle").len()), (String::new(), 0));
        assert!(all.is_changed("sidebar.toggle"));
        assert_eq!(all.keys_of(&["sidebar.toggle"]), []);
        // Another action can have the keys then, without a word about it.
        all.learn(&json!([rule("sidebar.toggle", "ctrl+b", "false"), rule("chat.find", "ctrl+b", "")]));
        assert_eq!((all.clashes("chat.find"), all.label("chat.find")), (&[][..], "Ctrl+B".into()));
        // The usual keys need no entry, and neither do none for an action that has none.
        assert_eq!(all.entries("sidebar.toggle", &read("ctrl+b").unwrap()), []);
        assert_eq!(all.entries("thread.copyId", &[]), []);
    }

    #[test]
    fn new_keys_keep_the_condition_of_their_command() {
        let all = Shortcuts::default();
        let entry = |key: &str, when: &str| Entry { key: key.into(), when: when.into() };
        let typed = read("alt+shift+4, ctrl+shift+d, ctrl++").unwrap();
        let wanted = [
            entry("alt+shift+4", ""),
            entry("ctrl+shift+d", "!terminalFocus && !fileEditorFocus"),
            entry("ctrl++", "!terminalFocus && !fileEditorFocus"),
        ];
        assert_eq!(all.entries("diff.toggle", &typed), wanted);
        assert_eq!(all.entries("preview.hardReload", &read("ctrl+f6").unwrap()), [entry("ctrl+f6", "previewFocus")]);
        assert_eq!(all.entries("thread.delete", &read("alt+d").unwrap()), [entry("alt+d", HERE)]);
        let own = "rightPanelOpen && !(terminalFocus || isMac)";
        let mut mine = rule("diff.toggle", "alt+g", "");
        mine["whenAst"] = json!({ "type": "and", "left": condition("rightPanelOpen"), "right": { "type": "not", "node": {
            "type": "or", "left": condition("terminalFocus"), "right": condition("isMac") } } });
        let all = with(&[mine]);
        assert_eq!(all.entries("diff.toggle", &read("alt+h").unwrap()), [entry("alt+h", own)]);
        // What it lost gets its usual condition back.
        assert_eq!(all.entries("diff.toggle", &read("alt+shift+4, alt+h").unwrap())[0], entry("alt+shift+4", ""));
        let all = with(&[rule("sidebar.toggle", "ctrl+b", "false")]);
        assert_eq!(all.entries("sidebar.toggle", &read("alt+b").unwrap()), [entry("alt+b", "")]);
    }

    const HERE: &str = "!terminalFocus";

    #[test]
    fn the_whole_table_of_the_web_app_changes_nothing() {
        let table = include_str!("../assets/web-app-keybindings.ts");
        let table = &table[..table.find("\n];").unwrap()];
        let entry = regex::Regex::new(r#"key: "([^"]+)",\s*command: "([^"]+)",?(?:\s*when: "([^"]+)")?"#).unwrap();
        let parts = |one: regex::Captures| {
            let part = |place: usize| one.get(place).map_or("", |part| part.as_str()).to_owned();
            (part(1), part(2), part(3))
        };
        let all: Vec<_> = entry.captures_iter(table).map(parts).collect();
        assert!(all.len() > 60);
        // The keys of a Mac have the Windows key.
        let rules = all.iter().filter(|(keys, ..)| !keys.contains("cmd+"));
        let rules: Vec<Value> = rules.map(|(keys, command, when)| rule(command, keys, when)).collect();
        let changed = with(&rules);
        for action in ACTIONS {
            let usual = Shortcuts::default();
            assert!(!changed.is_changed(action.id), "{}", action.id);
            assert_eq!(changed.labels(action.id), usual.labels(action.id), "{}", action.id);
            assert_eq!(changed.clashes(action.id), [], "{}", action.id);
        }
    }

    #[test]
    fn what_the_web_app_wrote_is_no_choice_of_the_person() {
        let web = [
            rule("chat.new", "mod+n", HERE),
            rule("chat.new", "mod+shift+o", HERE),
            rule("chat.newWithoutProject", "mod+alt+n", HERE),
            rule("preview.toggle", "mod+shift+j", ""),
            rule("diff.toggle", "mod+d", HERE),
            rule("sidebar.toggle", "mod+b", ""),
        ];
        let all = with(&web);
        assert_eq!(
            (all.labels("chat.new"), all.label("window.new")),
            (&["Ctrl+N".to_owned()][..], "Ctrl+Shift+N".into())
        );
        assert_eq!(all.labels("diff.toggle").len(), 2);
        assert_eq!(ACTIONS.iter().filter(|action| all.is_changed(action.id)).count(), 0);
        // With a key of one's own beside them they all count, and so does what the settings wrote.
        let all = with(&[web[0].clone(), rule("chat.new", "mod+alt+m", HERE)]);
        assert_eq!(all.labels("chat.new"), ["Ctrl+N", "Ctrl+Alt+M"]);
        let all = with(&[rule("chat.new", "ctrl+shift+o", HERE)]);
        assert!(all.is_changed("chat.new"));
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
