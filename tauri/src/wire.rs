//! What the app asks of a page and what it hears about it. The other side is
//! `apps/web/src/browser/tauriPages.ts`.

use crate::rules::{Press, brief};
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
    /// The part of the page that shows.
    pub area: Box,
    /// The whole page.
    pub page: Box,
    /// Pixels of the screen for one of the page, without its zoom.
    pub scale: f64,
    /// Whether the tab is the one that shows.
    pub shown: bool,
    /// A picture stands in for the page. It keeps running, so that it is back at once.
    pub covered: bool,
    /// Where menus of the app are.
    pub holes: Vec<Hole>,
}

/// The shape of a menu over the page, with round corners.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
pub struct Hole {
    #[serde(flatten)]
    pub area: Box,
    pub radius: i32,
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
    /// Gives the keyboard back to the app.
    Leave,
    /// Takes the page that a page opened as a window of its own.
    Adopt {
        popup: u32,
    },
    Find {
        text: String,
        forward: bool,
        new_session: bool,
    },
    StopFind,
    Close,
}

/// What the app asks of its windows.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowAction {
    /// The next empty window that the app opens belongs to this thread.
    Allow,
    Reveal,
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
        /// It was a file and not a page.
        #[serde(skip_serializing_if = "Option::is_none")]
        download: Option<Download>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub id: String,
    pub file_name: String,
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

impl State {
    /// Titles and addresses belong to strange pages, so they can be of any length.
    pub fn brief(&self, url_length: usize, title_length: usize) -> State {
        let mut state = self.clone();
        let (Nav::Loading { url, title }
        | Nav::Success { url, title }
        | Nav::LoadFailed { url, title, .. }) = &mut state.nav_status;
        *url = brief(url, url_length);
        *title = brief(title, title_length);
        state
    }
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
        tab: &'a str,
        press: &'a Press,
    },
    Link {
        tab: &'a str,
        url: &'a str,
        /// The page is there already and waits for its tab.
        popup: Option<u32>,
    },
    /// A page that was opened by another one closed itself.
    Closed {
        tab: &'a str,
    },
    /// A file that a page sent is in the downloads, or did not get there.
    Downloaded {
        tab: &'a str,
        file: &'a str,
        saved: bool,
    },
    /// The window of a thread is gone.
    WindowClosed {
        name: &'a str,
    },
    Found {
        tab: &'a str,
        active: i32,
        matches: i32,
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
        let place = r#"{"do":"place","place":{"area":{"x":1,"y":2,"width":3,"height":4},"page":{"x":0,"y":2,"width":4,"height":4},"scale":0.5,"shown":true,"covered":false,"holes":[{"x":1,"y":1,"width":2,"height":2,"radius":8}]}}"#;
        assert!(matches!(
            serde_json::from_str(place).unwrap(),
            Action::Place { place } if place.shown && place.area.height == 4 && place.page.width == 4 && place.scale == 0.5 && place.holes[0].radius == 8
        ));
        assert!(matches!(
            serde_json::from_str(r#"{"do":"hardReload"}"#).unwrap(),
            Action::HardReload
        ));
        let find = r#"{"do":"find","text":"a","forward":true,"newSession":true}"#;
        assert!(matches!(
            serde_json::from_str(find).unwrap(),
            Action::Find {
                new_session: true,
                ..
            }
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
