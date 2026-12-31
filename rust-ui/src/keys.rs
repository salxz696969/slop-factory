//! One shortcut: how a person types it as words, how it is written in `keybindings.json`, and how it is shown.

use eframe::egui::{Key, Modifiers};

/// A key with what is held for it. The key has the name that `keybindings.json` has for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chord {
    pub key: String,
    pub modifiers: Modifiers,
}

/// What a key can be called, and its name in the file.
const NAMES: [(&[&str], &str); 32] = [
    (&["esc", "escape"], "escape"),
    (&["up", "arrowup"], "arrowup"),
    (&["down", "arrowdown"], "arrowdown"),
    (&["left", "arrowleft"], "arrowleft"),
    (&["right", "arrowright"], "arrowright"),
    (&["plus", "+"], "+"),
    (&["minus", "-", "hyphen", "dash"], "-"),
    (&["comma", ","], ","),
    (&["period", ".", "dot", "point"], "."),
    (&["slash", "/"], "/"),
    (&["backslash", "\\"], "\\"),
    (&["space", "spacebar"], " "),
    (&["enter", "return"], "enter"),
    (&["tab"], "tab"),
    (&["backspace"], "backspace"),
    (&["delete", "del"], "delete"),
    (&["insert", "ins"], "insert"),
    (&["home"], "home"),
    (&["end"], "end"),
    (&["pageup", "pgup"], "pageup"),
    (&["pagedown", "pgdn", "pgdown"], "pagedown"),
    (&["equals", "equal", "="], "="),
    (&["semicolon", ";"], ";"),
    (&["colon", ":"], ":"),
    (&["quote", "apostrophe", "'"], "'"),
    (&["backtick", "backquote", "grave", "`"], "`"),
    (&["question", "?"], "?"),
    (&["exclamation", "!"], "!"),
    (&["pipe", "|"], "|"),
    (&["["], "["),
    (&["]"], "]"),
    (&["{"], "{"),
];

/// The name of a key in the file, if there is such a key.
fn named(word: &str) -> Option<String> {
    if let Some((_, name)) = NAMES.iter().find(|(words, _)| words.contains(&word)) {
        return Some((*name).to_owned());
    }
    let plain = matches!(word.as_bytes(), [letter] if letter.is_ascii_alphanumeric()) || word == "}";
    let number = word.strip_prefix('f').filter(|number| !number.starts_with(['0', '+']));
    let function = number.and_then(|number| number.parse::<u8>().ok()).is_some_and(|number| (1..=24).contains(&number));
    (plain || function).then(|| word.to_owned())
}

/// The names under which a key of the keyboard can stand in a rule. A key with another letter than in the United
/// States is only known by that letter; signs and digits are also known by their place.
pub fn names(key: Key, place: Option<Key>) -> Vec<String> {
    let name = |key: Key| match key {
        Key::ArrowUp => "arrowup".to_owned(),
        Key::ArrowDown => "arrowdown".to_owned(),
        Key::ArrowLeft => "arrowleft".to_owned(),
        Key::ArrowRight => "arrowright".to_owned(),
        Key::Space => " ".to_owned(),
        Key::Minus => "-".to_owned(),
        Key::Quote => "'".to_owned(),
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

fn held(modifiers: Modifiers) -> (bool, bool, bool) {
    (modifiers.ctrl, modifiers.shift, modifiers.alt)
}

/// On a Mac the Command key does what Ctrl does elsewhere. Ctrl itself goes on working.
pub fn command_as_ctrl(raw: &mut eframe::egui::RawInput) {
    use eframe::egui::Event;
    let add = |modifiers: &mut Modifiers| modifiers.ctrl |= modifiers.mac_cmd;
    for event in &mut raw.events {
        if let Event::ModifiersChanged(modifiers)
        | Event::Key { modifiers, .. }
        | Event::PointerButton { modifiers, .. }
        | Event::MouseWheel { modifiers, .. } = event
        {
            add(modifiers);
        }
    }
}

/// Whether the keys are those of a Mac. The tests are written for a keyboard of Windows.
pub const MAC: bool = cfg!(all(target_os = "macos", not(test)));

/// The signs of a Mac for the keys that are held, and what they do here.
const SIGNS: [(&str, &str); 3] = [("\u{2318}", "Ctrl+"), ("\u{2325}", "Alt+"), ("\u{21e7}", "Shift+")];

/// Keys that stand in words, as the person reads them on this computer: "Ctrl+D" is "\u{2318}D" on a Mac.
pub fn here(words: &str) -> String {
    if MAC { with_signs(words) } else { words.to_owned() }
}

fn with_signs(words: &str) -> String {
    SIGNS.iter().fold(words.to_owned(), |words, (sign, name)| words.replace(name, sign))
}

/// Text fields know Command and Ctrl apart: with Command an arrow goes to the end of the line. So the arrows and the keys
/// that delete lose the Ctrl of `command_as_ctrl` again, once no shortcut wanted them.
pub fn give_back_command(events: &mut [eframe::egui::Event]) {
    for event in events {
        if let eframe::egui::Event::Key { key, modifiers, .. } = event
            && modifiers.mac_cmd
            && matches!(
                key,
                Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown | Key::Backspace | Key::Delete
            )
        {
            modifiers.ctrl = false;
        }
    }
}

impl Chord {
    /// `ctrl`, `shift` and `alt`.
    pub fn new(key: &str, held: [bool; 3]) -> Self {
        let [ctrl, shift, alt] = held;
        Chord { key: key.to_owned(), modifiers: Modifiers { ctrl, shift, alt, command: ctrl, mac_cmd: false } }
    }

    /// The same keys on a keyboard have the same form: most keyboards write a plus with Shift and the equals sign.
    pub fn usual(&self) -> Self {
        let mut usual = self.clone();
        if usual.key == "=" && usual.modifiers.shift {
            usual.key = "+".into();
        }
        if usual.key == "+" {
            usual.modifiers.shift = false;
        }
        usual
    }

    /// Whether these keys were pressed. `names` are those of the key.
    pub fn is_pressed(&self, names: &[String], modifiers: Modifiers) -> bool {
        if !names.contains(&self.key) {
            return false;
        }
        // A sign that has no key of its own is written with Shift, which nobody names for it.
        let writes = names[0] == self.key && (names.len() > 1 || self.key == "+");
        let shift = Modifiers { shift: true, ..self.modifiers };
        held(self.modifiers) == held(modifiers) || (writes && held(shift) == held(modifiers))
    }

    /// The key itself, for those who have to know it before it is pressed.
    pub fn keys(&self) -> impl Iterator<Item = Key> {
        Key::ALL.iter().copied().filter(|key| names(*key, None).contains(&self.key))
    }

    fn with_key(&self, key: &str, names: [&str; 3]) -> String {
        let [ctrl, alt, shift] = names;
        let Modifiers { ctrl: has_ctrl, alt: has_alt, shift: has_shift, .. } = self.modifiers;
        let held = [(has_ctrl, ctrl), (has_alt, alt), (has_shift, shift)];
        let mut text: String = held.into_iter().filter(|(held, _)| *held).flat_map(|(_, name)| [name, "+"]).collect();
        text.push_str(key);
        text
    }

    /// As a person reads it: "Ctrl+Shift+S".
    pub fn label(&self) -> String {
        let key = match &*self.key {
            "escape" => "esc",
            " " => "space",
            key => key.trim_start_matches("arrow"),
        };
        let mut letters = key.chars();
        let first: String = letters.next().map(|first| first.to_uppercase().collect()).unwrap_or_default();
        here(&self.with_key(&format!("{first}{}", letters.as_str()), ["Ctrl", "Alt", "Shift"]))
    }

    /// As it stands in the file: "ctrl+shift+s".
    pub fn text(&self) -> String {
        self.with_key(if self.key == " " { "space" } else { &self.key }, ["ctrl", "alt", "shift"])
    }

    /// Why these keys cannot be used, in a few words. `alone` where a letter needs nothing beside it.
    pub fn problem(&self, alone: bool) -> Option<String> {
        let Modifiers { ctrl, alt, shift, .. } = self.modifiers;
        let (key, label) = (&*self.key, self.label());
        let windows = match key {
            "q" | "h" | "m" if MAC => ctrl && !alt && !shift,
            _ if MAC => matches!(key, " " | "tab") && ctrl && !alt,
            "f4" | " " | "tab" => alt,
            "escape" => alt || ctrl,
            "delete" => ctrl && alt,
            _ => false,
        };
        if windows {
            return Some(format!("{label} belongs to {}.", if MAC { "the Mac" } else { "Windows" }));
        }
        if ctrl && !alt && !shift && matches!(key, "c" | "v" | "x" | "a") {
            return Some(format!("{label} is for text: copy, paste, cut and select all."));
        }
        if key == "enter" && !alt && !(ctrl && shift) && (ctrl || shift) {
            return Some(format!("{label} is fixed in the message box."));
        }
        let moves = ["enter", "tab", "backspace", "delete", "home", "end", "pageup", "pagedown"];
        let writes = key.chars().count() == 1;
        if !ctrl && !alt && ((writes && !alone) || key.starts_with("arrow") || moves.contains(&key)) {
            let held = if MAC { "Command or Option" } else { "Ctrl or Alt" };
            return Some(format!("{label} needs {held} with it, because it is for writing."));
        }
        None
    }

    /// Keys that some laptops or graphics drivers take for themselves, though Windows does not always report them.
    pub fn laptop_note(&self) -> Option<String> {
        let Modifiers { ctrl, alt, shift, .. } = self.modifiers;
        let (key, label) = (&*self.key, self.label());
        if MAC {
            return None;
        }
        if ctrl && !alt && !shift && key == " " {
            return Some(format!("{label} switches the input language on some laptops."));
        }
        if ctrl && alt && !shift && key.starts_with("arrow") {
            return Some(format!("{label} rotates the screen on some Intel graphics drivers."));
        }
        None
    }
}

/// The caps for a label: "Ctrl++" has two.
pub fn caps(label: &str) -> Vec<&str> {
    let mut held = Vec::new();
    let mut label = label;
    while let Some((sign, rest)) =
        SIGNS.iter().find_map(|(sign, _)| Some((*sign, label.strip_prefix(sign)?))).filter(|(_, rest)| !rest.is_empty())
    {
        held.push(sign);
        label = rest;
    }
    let (rest, last) = match label.strip_suffix("++") {
        Some(rest) => (rest, Some("+")),
        None if label == "+" => ("", Some("+")),
        None => (label, None),
    };
    held.extend(rest.split('+').filter(|key| !key.is_empty()).chain(last));
    held
}

/// Several shortcuts as they stand in a text box. Between commas the comma key is a word.
pub fn as_typed(chords: &[Chord]) -> String {
    let one = |chord: &Chord| match &*chord.key {
        "," if chords.len() > 1 => here(&chord.with_key("Comma", ["Ctrl", "Alt", "Shift"])),
        _ => chord.label(),
    };
    chords.iter().map(one).collect::<Vec<_>>().join(", ")
}

/// What was read of one shortcut so far.
#[derive(Default)]
struct Part {
    held: [bool; 3],
    key: Option<String>,
    /// A plus waits for what it joins, and whether a space stood before it.
    joined: Option<bool>,
}

const NO_COMMA: &str = "Put a comma between two shortcuts.";

impl Part {
    fn is_empty(&self) -> bool {
        self.key.is_none() && !self.is_held() && self.joined.is_none()
    }

    fn is_held(&self) -> bool {
        self.held.contains(&true)
    }

    fn word(&mut self, word: &str) -> Result<(), String> {
        let place = match word {
            "ctrl" | "control" | "strg" | "mod" => Some(0),
            "shift" => Some(1),
            "alt" | "option" | "opt" => Some(2),
            "cmd" | "command" if MAC => Some(0),
            "win" | "windows" | "cmd" | "meta" | "super" => {
                return Err("The Windows key belongs to Windows.".into());
            }
            _ => None,
        };
        if self.key.is_some() {
            return Err(NO_COMMA.into());
        }
        match place {
            Some(place) => self.held[place] = true,
            None => self.key = Some(named(word).ok_or_else(|| format!("\"{word}\" is not a key."))?),
        }
        self.joined = None;
        Ok(())
    }

    fn end(self) -> Result<Chord, String> {
        let key = match (self.key, self.joined) {
            (Some(key), None) => key,
            // "Ctrl Shift +" names the plus as one of its words.
            (None, Some(true)) => "+".to_owned(),
            _ => return Err("A key is missing. The plus itself is ctrl++ or ctrl+plus.".into()),
        };
        Ok(Chord::new(&key, self.held))
    }
}

/// Reads what somebody typed: "ctrl+shift+s", "Ctrl Shift S", several with commas between them. Nothing is no keys.
pub fn read(text: &str) -> Result<Vec<Chord>, String> {
    let text = SIGNS.iter().fold(text.to_owned(), |text, (sign, name)| text.replace(sign, name));
    let text = text.trim().to_lowercase();
    if text == "," {
        return Ok(vec![Chord::new(",", [false; 3])]);
    }
    let mut all: Vec<Chord> = Vec::new();
    let mut part = Part::default();
    let mut end = |part: &mut Part| -> Result<(), String> {
        if !part.is_empty() {
            let chord = std::mem::take(part).end()?;
            if !all.contains(&chord) {
                all.push(chord);
            }
        }
        Ok(())
    };
    let mut rest = &*text;
    let mut spaced = false;
    while let Some(letter) = rest.chars().next() {
        let mut size = letter.len_utf8();
        match letter {
            _ if letter.is_whitespace() => {
                (rest, spaced) = (&rest[size..], true);
                continue;
            }
            '+' if part.key.is_some() => part.joined = Some(false),
            '+' if part.joined.is_some() || !part.is_held() => {
                (part.key, part.joined) = (Some("+".into()), None);
            }
            '+' => part.joined = Some(spaced),
            ',' if part.key.is_none() && (part.joined.is_some() || (part.is_held() && spaced)) => {
                (part.key, part.joined) = (Some(",".into()), None);
            }
            ',' => end(&mut part)?,
            _ => {
                size = rest.find(|it: char| it.is_whitespace() || "+,".contains(it)).unwrap_or(rest.len());
                part.word(&rest[..size])?;
            }
        }
        (rest, spaced) = (&rest[size..], false);
    }
    end(&mut part)?;
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str) -> String {
        match read(text) {
            Ok(chords) => chords.iter().map(Chord::text).collect::<Vec<_>>().join(" | "),
            Err(problem) => format!("! {problem}"),
        }
    }

    #[test]
    fn typed_words_become_shortcuts() {
        for (text, wanted) in [
            ("ctrl+shift+s", "ctrl+shift+s"),
            ("Ctrl Shift S", "ctrl+shift+s"),
            ("shift + CONTROL + s", "ctrl+shift+s"),
            ("esc", "escape"),
            ("alt+up, Alt Down", "alt+arrowup | alt+arrowdown"),
            ("ctrl+plus", "ctrl++"),
            ("ctrl++", "ctrl++"),
            ("ctrl + +", "ctrl++"),
            ("ctrl shift +", "ctrl+shift++"),
            ("ctrl+minus, ctrl+-", "ctrl+-"),
            ("ctrl+shift+,", "ctrl+shift+,"),
            ("ctrl+shift+,, ctrl+s", "ctrl+shift+, | ctrl+s"),
            ("ctrl shift ,", "ctrl+shift+,"),
            ("ctrl+comma,ctrl+period", "ctrl+, | ctrl+."),
            ("ctrl+/, ctrl+slash", "ctrl+/"),
            ("alt+shift+space", "alt+shift+space"),
            ("f5, ctrl+f12,", "f5 | ctrl+f12"),
            ("left", "arrowleft"),
            ("+", "+"),
            (",", ","),
            ("  ", ""),
        ] {
            assert_eq!(typed(text), wanted, "{text}");
        }
    }

    #[test]
    fn what_cannot_be_read_is_said_in_words() {
        for (text, problem) in [
            ("ctrl+hello", "\"hello\" is not a key."),
            ("f25", "\"f25\" is not a key."),
            ("ctrl+s ctrl+d", NO_COMMA),
            ("ctrl+a+b", NO_COMMA),
            ("ctrl+s alt", NO_COMMA),
            ("ctrl+shift+, ctrl+s", NO_COMMA),
            ("ctrl", "A key is missing. The plus itself is ctrl++ or ctrl+plus."),
            ("ctrl+", "A key is missing. The plus itself is ctrl++ or ctrl+plus."),
            ("ctrl, alt+s", "A key is missing. The plus itself is ctrl++ or ctrl+plus."),
            ("win+s", "The Windows key belongs to Windows."),
        ] {
            assert_eq!(typed(text), format!("! {problem}"), "{text}");
        }
    }

    #[test]
    fn some_keys_are_taken() {
        let refused = |text: &str, alone: bool| read(text).unwrap()[0].problem(alone).is_some();
        for text in ["s", "shift+s", "5", ",", "space", "enter", "ctrl+c", "ctrl+v", "ctrl+x", "ctrl+a", "ctrl+enter"] {
            assert!(refused(text, false), "{text}");
        }
        for text in ["alt+f4", "alt+tab", "ctrl+alt+tab", "alt+space", "ctrl+esc", "ctrl+shift+esc"] {
            assert!(refused(text, true), "{text}");
        }
        for text in ["ctrl+s", "alt+5", "ctrl+shift+c", "esc", "f5", "shift+f5", "ctrl+tab", "ctrl+shift+enter"] {
            assert!(!refused(text, false), "{text}");
        }
        assert!(!refused("s", true));
        assert!(read("ctrl+space").unwrap()[0].laptop_note().is_some());
        assert!(read("ctrl+alt+down").unwrap()[0].laptop_note().is_some());
        assert!(read("ctrl+s").unwrap()[0].laptop_note().is_none());
    }

    #[test]
    fn every_label_can_be_typed_again() {
        for key in Key::ALL.iter().copied().flat_map(|key| names(key, None)).filter_map(|name| named(&name)) {
            for held in [[true, false, false], [true, true, true], [false, false, false]] {
                let chord = Chord::new(&key, held);
                let more = [chord.clone(), Chord::new("f5", [false; 3])];
                assert_eq!(
                    read(&as_typed(&more)).as_ref().map(Vec::len),
                    Ok(if key == "f5" && !held[0] { 1 } else { 2 })
                );
                assert_eq!(read(&as_typed(&more)).unwrap()[0], chord);
                assert_eq!(read(&chord.label()).unwrap(), [chord]);
            }
        }
        assert_eq!(caps("Ctrl+Shift+S"), ["Ctrl", "Shift", "S"]);
        assert_eq!((caps("Ctrl++"), caps("+"), caps("")), (vec!["Ctrl", "+"], vec!["+"], vec![]));
    }

    #[test]
    fn signs_are_found_by_their_place_and_letters_are_not() {
        assert_eq!(names(Key::Exclamationmark, Some(Key::Num1)), ["!", "1"]);
        assert_eq!(names(Key::A, Some(Key::Q)), ["a"]);
        assert_eq!(names(Key::ArrowUp, Some(Key::ArrowUp)), ["arrowup"]);
        assert_eq!(names(Key::Minus, Some(Key::Minus)), ["-"]);
        // A plus is written with Shift on most keyboards, and an equals sign alone is none.
        let plus = &read("ctrl++").unwrap()[0];
        let (ctrl, both) = (Modifiers::CTRL, Modifiers::CTRL | Modifiers::SHIFT);
        assert!(plus.is_pressed(&names(Key::Plus, Some(Key::Equals)), both));
        assert!(plus.is_pressed(&names(Key::Plus, Some(Key::Plus)), ctrl));
        assert!(!plus.is_pressed(&names(Key::Equals, Some(Key::Equals)), ctrl));
        // The key of the comma is not another one with Shift.
        let comma = &read("ctrl+,").unwrap()[0];
        assert!(!comma.is_pressed(&names(Key::Comma, Some(Key::Comma)), both));
        assert!(read("ctrl+?").unwrap()[0].is_pressed(&names(Key::Questionmark, Some(Key::Slash)), both));
        assert_eq!(read("ctrl+shift+=").unwrap()[0].usual(), plus.usual());
    }

    #[test]
    fn a_mac_has_signs_for_the_keys_that_are_held() {
        assert_eq!(with_signs("Add to Favorites (Ctrl+D)"), "Add to Favorites (\u{2318}D)");
        let signs = with_signs("Ctrl+Alt+Shift+K");
        assert_eq!(caps(&signs), ["\u{2318}", "\u{2325}", "\u{21e7}", "K"]);
        assert_eq!(read(&signs), read("ctrl+alt+shift+k"));
        assert_eq!(caps(&with_signs("Ctrl++")), ["\u{2318}", "+"]);
    }

    #[test]
    fn a_text_field_gets_command_and_no_ctrl_with_an_arrow() {
        use eframe::egui::{Event, RawInput};
        let key = |key| {
            let modifiers = Modifiers { mac_cmd: true, command: true, ..Modifiers::NONE };
            Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
        };
        let mut raw = RawInput { events: vec![key(Key::ArrowLeft), key(Key::B)], ..RawInput::default() };
        command_as_ctrl(&mut raw);
        give_back_command(&mut raw.events);
        let ctrl = |event: &Event| matches!(event, Event::Key { modifiers, .. } if modifiers.ctrl);
        assert_eq!((ctrl(&raw.events[0]), ctrl(&raw.events[1])), (false, true));
    }
}
