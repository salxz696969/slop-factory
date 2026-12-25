//! Only WebView2 can hold real pages here. Elsewhere this says what it was asked, for tests of
//! everything around it.

use crate::wire::{Action, Data, Nav, State, Told, tell};
use tauri::AppHandle;

pub fn act(app: &AppHandle, label: &str, tab: &str, action: Action) {
    println!("{label} {tab} {action:?}");
    if let Action::Open { url, .. } | Action::Navigate { url } = action {
        let state = State {
            nav_status: Nav::Success {
                title: "Not a real page".into(),
                url,
            },
            can_go_back: false,
            can_go_forward: false,
            zoom_factor: 1.0,
            audio_muted: false,
            audible: false,
        };
        tell(app, label, &Told::State { tab, state: &state });
    }
}

pub fn set_keys(keys: std::collections::HashSet<String>) {
    println!("keys {}", keys.len());
}

pub fn picture(_label: &str, _tab: &str, _done: impl FnOnce(Vec<u8>) + 'static) {}

pub fn clear(
    _app: &AppHandle,
    profile: String,
    incognito: bool,
    what: Data,
    done: impl FnOnce(Result<(), String>) + 'static,
) {
    println!("clear {profile} {incognito} {what:?}");
    done(Ok(()));
}

pub fn moved(_label: &str) {}

pub fn minimized(_label: &str, _away: bool) {}

pub fn close_all(_label: &str) {}
