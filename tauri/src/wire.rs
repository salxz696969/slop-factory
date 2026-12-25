//! What the app asks of a page and what it hears about it. The other side is
//! `apps/web/src/browser/tauriPages.ts`.

use crate::rules::Press;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

/// In pixels of the screen, from the corner of the window's content.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
pub struct Box {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Place {
    pub area: Box,
    /// Whether the tab is the one that shows.
    pub shown: bool,
    /// A picture stands in for the page. It keeps running, so that it is back at once.
    pub covered: bool,
    /// Where menus of the app are.
    pub holes: Vec<Box>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Action {
    Open {
        url: String,
        profile: String,
        incognito: bool,
        zoom: f64,
    },
    Place {
        place: Place,
    },
    Navigate {
        url: String,
    },
    Back,
    Forward,
    Reload,
    HardReload,
    Stop,
    Zoom {
        factor: f64,
    },
    Mute {
        muted: bool,
    },
    Focus,
    Close,
}

/// What a profile can forget.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Data {
    /// Everything that keeps a person signed in.
    Cookies,
    Cache,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all_fields = "camelCase")]
pub enum Nav {
    Loading {
        url: String,
        title: String,
    },
    Success {
        url: String,
        title: String,
    },
    LoadFailed {
        url: String,
        title: String,
        code: i32,
        description: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub nav_status: Nav,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub zoom_factor: f64,
    pub audio_muted: bool,
    pub audible: bool,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Told<'a> {
    State {
        tab: &'a str,
        state: &'a State,
    },
    /// The page took the keyboard, so menus of the app close.
    Focus {
        tab: &'a str,
    },
    Key {
        press: &'a Press,
    },
    Link {
        tab: &'a str,
        url: &'a str,
    },
}

/// Titles and addresses come from strange pages. As JSON they stay text in the app's page.
pub fn tell(app: &AppHandle, label: &str, told: &Told) {
    let Some(window) = app.get_webview_window(label) else {
        return;
    };
    if let Ok(json) = serde_json::to_string(told) {
        let _ = window.eval(format!("window.slopPages?.({json})"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_and_the_shell_write_the_same() {
        let place = r#"{"do":"place","place":{"area":{"x":1,"y":2,"width":3,"height":4},"shown":true,"covered":false,"holes":[]}}"#;
        assert!(matches!(
            serde_json::from_str(place).unwrap(),
            Action::Place { place } if place.shown && place.area.height == 4
        ));
        assert!(matches!(
            serde_json::from_str(r#"{"do":"hardReload"}"#).unwrap(),
            Action::HardReload
        ));
        let state = State {
            nav_status: Nav::Success {
                url: "u".into(),
                title: "</script>\"".into(),
            },
            can_go_back: true,
            can_go_forward: false,
            zoom_factor: 1.0,
            audio_muted: false,
            audible: false,
        };
        let told = serde_json::to_string(&Told::State {
            tab: "t",
            state: &state,
        })
        .unwrap();
        assert_eq!(
            told,
            r#"{"type":"state","tab":"t","state":{"navStatus":{"kind":"Success","url":"u","title":"</script>\""},"canGoBack":true,"canGoForward":false,"zoomFactor":1.0,"audioMuted":false,"audible":false}}"#
        );
    }
}
