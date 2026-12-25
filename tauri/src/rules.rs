//! What a web page in the browser panel may open, and which keys go to the app while it has the
//! focus. Apart from `pages.rs`, so that it is tested on every system.

use serde::Serialize;
use std::collections::HashSet;
use url::Url;

/// Pages from the web and nothing else: no local files, no settings pages, no other programs.
pub fn may_open(address: &str) -> bool {
    Url::parse(address).is_ok_and(|url| match url.scheme() {
        "http" | "https" => url.has_host(),
        "blob" | "data" => true,
        "about" => matches!(url.path(), "blank" | "srcdoc"),
        _ => false,
    })
}

/// A key press as the app page hears it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Press {
    pub key: String,
    pub code: String,
    pub ctrl_key: bool,
    pub alt_key: bool,
    pub shift_key: bool,
    pub repeat: bool,
}

#[derive(Clone, Copy, Default)]
pub struct Held {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub windows: bool,
}

/// The name the app has for a key in `keybindings.json`, and its `code` in the browser.
fn names(key: u32) -> Option<(String, String)> {
    let named = |name: &str, code: &str| Some((name.to_owned(), code.to_owned()));
    let sign = char::from_u32(key)?;
    match key {
        0x41..=0x5a => named(
            &sign.to_ascii_lowercase().to_string(),
            &format!("Key{sign}"),
        ),
        0x30..=0x39 => named(&sign.to_string(), &format!("Digit{sign}")),
        0x70..=0x87 => {
            let name = format!("F{}", key - 0x6f);
            named(&name.to_ascii_lowercase(), &name)
        }
        0x08 => named("backspace", "Backspace"),
        0x09 => named("tab", "Tab"),
        0x0d => named("enter", "Enter"),
        0x1b => named("escape", "Escape"),
        0x20 => named(" ", "Space"),
        0x21 => named("pageup", "PageUp"),
        0x22 => named("pagedown", "PageDown"),
        0x23 => named("end", "End"),
        0x24 => named("home", "Home"),
        0x25 => named("arrowleft", "ArrowLeft"),
        0x26 => named("arrowup", "ArrowUp"),
        0x27 => named("arrowright", "ArrowRight"),
        0x28 => named("arrowdown", "ArrowDown"),
        0x2d => named("insert", "Insert"),
        0x2e => named("delete", "Delete"),
        0xba => named(";", "Semicolon"),
        0xbb => named("=", "Equal"),
        0xbc => named(",", "Comma"),
        0xbd => named("-", "Minus"),
        0xbe => named(".", "Period"),
        0xbf => named("/", "Slash"),
        0xc0 => named("`", "Backquote"),
        0xdb => named("[", "BracketLeft"),
        0xdc => named("\\", "Backslash"),
        0xdd => named("]", "BracketRight"),
        0xde => named("'", "Quote"),
        _ => None,
    }
}

/// The keys of the app that also work over a web page. The layout keys, Ctrl+J, Alt+N and those for
/// tabs and windows are fixed; keep them equal to `isAppKeyOverPage` and `appWindow.ts` in
/// `apps/web`. The app sends the others, as `ctrl+shift+s`, because they can be changed.
pub fn app_key(key: u32, held: Held, repeat: bool, others: &HashSet<String>) -> Option<Press> {
    let (name, code) = names(key)?;
    let Held {
        ctrl,
        alt,
        shift,
        windows,
    } = held;
    let function = matches!(key, 0x70..=0x87);
    // Every other key belongs to the page, whatever the app says.
    if windows || !(ctrl || alt || function) {
        return None;
    }
    let part = |held: bool, name| if held { name } else { "" };
    let chord = format!(
        "{}{}{}{name}",
        part(ctrl, "ctrl+"),
        part(alt, "alt+"),
        part(shift, "shift+")
    );
    let fixed = match (ctrl, alt, shift) {
        (false, true, false) => {
            matches!(code.as_str(), "KeyN" | "Digit0") || matches!(key, 0x31..=0x34)
        }
        (true, true, false) => code.starts_with("Arrow"),
        (true, false, true) => code == "KeyN",
        (true, false, false) => matches!(code.as_str(), "KeyJ" | "KeyT"),
        _ => false,
    };
    if !fixed && !others.contains(&chord) {
        return None;
    }
    // As the browser names them: `Enter`, but `s`, and `S` with Shift.
    let key = match name.chars().count() {
        1 if shift => name.to_ascii_uppercase(),
        1 => name,
        _ => code.clone(),
    };
    Some(Press {
        key,
        code,
        ctrl_key: ctrl,
        alt_key: alt,
        shift_key: shift,
        repeat,
    })
}

impl Press {
    /// Resizing leaves the focus in the page, so that the key can be held.
    pub fn keeps_page_focus(&self) -> bool {
        self.alt_key && self.code.starts_with("Arrow")
    }
}

/// Pages choose their titles and addresses, so they can be megabytes long.
pub fn brief(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => text[..end].to_owned(),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_web_opens() {
        for address in [
            "https://example.com/a?b#c",
            "http://localhost:5173/",
            "about:blank",
            "blob:https://example.com/1",
        ] {
            assert!(may_open(address), "{address}");
        }
        for address in [
            "file:///C:/Users/me/secret.txt",
            "FILE:///etc/passwd",
            "edge://settings",
            "chrome://version",
            "about:version",
            "javascript:alert(1)",
            "ms-settings:network",
            "tauri://localhost/",
            "view-source:https://example.com",
            "",
        ] {
            assert!(!may_open(address), "{address}");
        }
    }

    #[test]
    fn keys_of_the_app_and_keys_of_the_page() {
        let (ctrl, alt, shift) = (
            Held {
                ctrl: true,
                ..Held::default()
            },
            Held {
                alt: true,
                ..Held::default()
            },
            Held {
                ctrl: true,
                shift: true,
                ..Held::default()
            },
        );
        let both = Held {
            ctrl: true,
            alt: true,
            ..Held::default()
        };
        let others: HashSet<String> = ["ctrl+shift+s", "ctrl+f", "ctrl+[", "f6", "c", "ctrl+alt+e"]
            .map(str::to_owned)
            .into();
        let press = |key: u32, held| app_key(key, held, false, &others);
        let code = |key: u8, held| press(key.into(), held).map(|press| press.code);
        assert_eq!(code(b'2', alt).as_deref(), Some("Digit2"));
        assert_eq!(code(b'N', alt).as_deref(), Some("KeyN"));
        assert_eq!(code(b'J', ctrl).as_deref(), Some("KeyJ"));
        assert_eq!(code(b'N', shift).as_deref(), Some("KeyN"));
        assert_eq!(code(0x26, both).as_deref(), Some("ArrowUp"));
        // Those that the app sent.
        let archive = press(b'S'.into(), shift).unwrap();
        assert_eq!((archive.key.as_str(), archive.code.as_str()), ("S", "KeyS"));
        assert_eq!(press(b'F'.into(), ctrl).unwrap().key, "f");
        assert_eq!(press(0xdb, ctrl).unwrap().code, "BracketLeft");
        assert_eq!(press(0x75, Held::default()).unwrap().key, "F6");
        for (key, held) in [
            (b'5', alt),
            (b'S', ctrl),
            (b'C', ctrl),
            (b'C', Held::default()),
            (0x25, alt),
            // Moves by a word in the page.
            (0x25, ctrl),
            (0x27, ctrl),
            (0x26, ctrl),
            (b'2', both),
            (b'J', Held::default()),
        ] {
            assert_eq!(code(key, held), None);
        }
    }

    #[test]
    fn long_texts_are_cut_between_signs() {
        assert_eq!(brief("aé\u{1f600}b", 3), "aé\u{1f600}");
        assert_eq!(brief("ab", 3), "ab");
    }
}
