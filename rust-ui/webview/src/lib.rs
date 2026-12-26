//! Real web pages in the window of the app, each a WebView2 of its own above what the app draws.
//!
//! WebView2 is part of Windows and is only started with the first page. This is a crate of its own because
//! talking to it needs `unsafe`, which the rest of the app forbids. Everything here belongs to the thread
//! of the windows.

mod desktop;
mod keyboard;
pub mod notices;
pub mod rules;
mod title_bar;
mod wire;

#[cfg(windows)]
mod frame;
#[cfg(windows)]
mod loader;
#[cfg(windows)]
mod owner;
#[cfg(windows)]
#[path = "webview2.rs"]
mod system;
#[cfg(not(windows))]
#[path = "stand_in.rs"]
mod system;

use std::path::PathBuf;

pub use desktop::animations;
#[cfg(windows)]
pub use frame::{caption_height, is_in_front, take_title_bar, takes_title_bar};
#[cfg(windows)]
pub use owner::{Owner, owner};
pub use system::*;
pub use title_bar::{
    Button, Mouse, Spot, TitleBar, begin_title_bar, set_smallest, set_title_bar, smallest, spot, title_bar,
};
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
