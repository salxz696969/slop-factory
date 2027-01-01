//! Real web pages in the window of the app, each a WebView2 of its own above what the app draws, or a WKWebView on a Mac.
//!
//! Both are parts of the system and are only started with the first page. This is a crate of its own because
//! talking to it needs `unsafe`, which the rest of the app forbids. Everything here belongs to the thread
//! of the windows.

mod desktop;
#[cfg(target_os = "macos")]
pub mod ears;
mod fingers;
mod keyboard;
#[cfg(target_os = "macos")]
pub mod mac;
pub mod notices;
pub mod rules;
pub mod tray;
mod wire;

#[cfg(windows)]
mod loader;
#[cfg(windows)]
mod owner;
#[cfg(not(windows))]
mod stand_in;
#[cfg(windows)]
#[path = "webview2.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "webkit.rs"]
mod system;
#[cfg(not(any(windows, target_os = "macos")))]
use stand_in as system;
#[cfg(windows)]
mod touchpad;

use std::path::PathBuf;

#[cfg(windows)]
pub use desktop::cursor_position;
pub use desktop::{animations, confirm, create_shortcut, held_elsewhere, notch, open_document, redraw_other_windows};
pub use fingers::Fingers;
#[cfg(windows)]
pub use owner::{Owner, owner};
pub use system::*;
pub use wire::*;

/// What all pages have in common.
pub struct Setup {
    /// Where the data of the pages is kept, apart from every other browser.
    pub folder: PathBuf,
    /// Servers of the app. No page gets to them.
    pub closed: Vec<rules::Closed>,
    /// Called when there is news.
    pub wake: Box<dyn Fn()>,
}

/// Takes a page off the screen. It stays as large as it was.
pub fn hide(page: PageId, window: Window) {
    let area = area_of(page).unwrap_or_default();
    place(page, window, Place { area, ..Place::default() });
}

/// Said in the panel when Windows has no WebView2.
pub const MISSING: &str = "Windows has no WebView2 on this computer, which the browser needs. Install the \
     \"Microsoft Edge WebView2 Runtime\" from Microsoft, then load the page again.";
