//! What a web page in the browser panel may open, and which keys go to the app while it has the
//! focus. Apart from `pages.rs`, so that it is tested on every system.

use serde::Serialize;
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

/// The keys of the app that also work over a web page: the layout keys, Ctrl+J, Alt+N and those for
/// tabs and windows. Keep it equal to `isAppKeyOverPage` and `ProjectBar.tsx` in `apps/web`.
pub fn app_key(key: u32, held: Held, repeat: bool) -> Option<Press> {
    let arrow = match key {
        0x25 => Some("ArrowLeft"),
        0x26 => Some("ArrowUp"),
        0x27 => Some("ArrowRight"),
        0x28 => Some("ArrowDown"),
        _ => None,
    };
    let letter = char::from_u32(key).filter(char::is_ascii_uppercase);
    let digit = char::from_u32(key).filter(char::is_ascii_digit);
    let wanted = match held {
        Held { windows: true, .. } => false,
        Held {
            alt: true,
            shift: true,
            ..
        } => false,
        Held {
            alt: true,
            ctrl: true,
            ..
        } => arrow.is_some(),
        Held { alt: true, .. } => matches!(digit, Some('0'..='4')) || letter == Some('N'),
        Held {
            ctrl: true,
            shift: true,
            ..
        } => letter == Some('N'),
        Held { ctrl: true, .. } => matches!(letter, Some('J' | 'T')) || matches!(key, 0x25 | 0x27),
        _ => false,
    };
    if !wanted {
        return None;
    }
    let (name, code) = match (arrow, letter, digit) {
        (Some(arrow), _, _) => (arrow.to_owned(), arrow.to_owned()),
        (_, Some(letter), _) if held.shift => (letter.to_string(), format!("Key{letter}")),
        (_, Some(letter), _) => (
            letter.to_ascii_lowercase().to_string(),
            format!("Key{letter}"),
        ),
        (_, _, Some(digit)) => (digit.to_string(), format!("Digit{digit}")),
        _ => return None,
    };
    Some(Press {
        key: name,
        code,
        ctrl_key: held.ctrl,
        alt_key: held.alt,
        shift_key: held.shift,
        repeat,
    })
}

impl Press {
    /// Resizing leaves the focus in the page, so that the key can be held.
    pub fn keeps_page_focus(&self) -> bool {
        self.alt_key && self.code.starts_with("Arrow")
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
        let code = |key: u8, held| app_key(key.into(), held, false).map(|press| press.code);
        assert_eq!(code(b'2', alt).as_deref(), Some("Digit2"));
        assert_eq!(code(b'N', alt).as_deref(), Some("KeyN"));
        assert_eq!(code(b'J', ctrl).as_deref(), Some("KeyJ"));
        assert_eq!(code(b'N', shift).as_deref(), Some("KeyN"));
        assert_eq!(code(0x26, both).as_deref(), Some("ArrowUp"));
        for (key, held) in [
            (b'5', alt),
            (b'F', ctrl),
            (b'C', ctrl),
            (0x25, alt),
            (0x26, ctrl),
            (b'2', both),
            (b'J', Held::default()),
        ] {
            assert_eq!(code(key, held), None);
        }
    }
}
