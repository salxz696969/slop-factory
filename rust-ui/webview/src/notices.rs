//! Notifications, and bringing a window to the front after a click on one. They are here because
//! that needs `unsafe`. Everything belongs to the thread of the windows; only a click comes on another one.

pub use system::*;

/// The name under which Windows knows the app. Its title and icon stand in the registry.
pub const APP: &str = "SlopFactory";

pub struct Notice<'a> {
    /// A newer notification with the same key takes the place of the older one.
    pub key: &'a str,
    pub title: &'a str,
    pub text: &'a str,
    /// A small line below.
    pub from: &'a str,
    /// Whether it can be answered with Allow or No. Only a Mac has the buttons for it.
    pub asks: bool,
}

/// What the person did with a notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Open,
    Allow,
    No,
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn xml(notice: &Notice) -> String {
    let (title, text, from) = (plain(notice.title), plain(notice.text), plain(notice.from));
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{title}</text><text>{text}</text>\
         <text placement=\"attribution\">{from}</text></binding></visual></toast>"
    )
}

/// Text that means nothing in XML. Most control characters may not stand there at all.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{fffe}' | '\u{ffff}' => {}
            _ if letter.is_control() => out.push(' '),
            _ => out.push(letter),
        }
    }
    out
}

#[cfg(windows)]
mod system {
    use super::{APP, Choice, Notice, xml};
    use crate::wire::Window;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager, ToastNotifier};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};
    use windows::core::{HSTRING, Result};

    thread_local! {
        /// Windows hears a click only as long as these are kept.
        static SHOWN: RefCell<HashMap<String, ToastNotification>> = RefCell::default();
    }

    fn notifier() -> Result<ToastNotifier> {
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP))
    }

    pub fn show(notice: &Notice, clicked: impl Fn(Choice) + Send + 'static) -> std::result::Result<(), String> {
        hide(notice.key);
        let made = || -> Result<ToastNotification> {
            let document = XmlDocument::new()?;
            document.LoadXml(&HSTRING::from(xml(notice)))?;
            let toast = ToastNotification::CreateToastNotification(&document)?;
            toast.Activated(&TypedEventHandler::new(move |_, _| {
                clicked(Choice::Open);
                Ok(())
            }))?;
            notifier()?.Show(&toast)?;
            Ok(toast)
        };
        let toast = made().map_err(|error| error.to_string())?;
        SHOWN.with_borrow_mut(|shown| shown.insert(notice.key.to_owned(), toast));
        Ok(())
    }

    /// Takes it off the screen and out of the notification center.
    pub fn hide(key: &str) {
        let toast = SHOWN.with_borrow_mut(|shown| shown.remove(key));
        if let Some(toast) = toast {
            // One that the person closed is not there any more, which is as good.
            let _ = notifier().and_then(|notifier| notifier.Hide(&toast));
        }
    }

    pub fn clear() {
        let keys: Vec<String> = SHOWN.with_borrow(|shown| shown.keys().cloned().collect());
        keys.iter().for_each(|key| hide(key));
    }

    /// Windows allows this to a program whose notification was just clicked.
    pub fn bring_to_front(window: Window) {
        let window = HWND(window.0 as *mut core::ffi::c_void);
        // SAFETY: these take any handle, also one of a window that is gone.
        unsafe {
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            let _ = SetForegroundWindow(window);
        }
    }
}

/// Keeps what is shown, also for the tests. Only a Mac really shows it.
#[cfg(not(windows))]
mod system {
    use super::{Choice, Notice};
    use crate::wire::Window;
    use std::cell::RefCell;
    use std::sync::{Arc, Mutex, PoisonError};

    /// A Mac tells of a click on any thread.
    pub type Clicked = Arc<Mutex<dyn Fn(Choice) + Send>>;

    thread_local! {
        static SHOWN: RefCell<Vec<(String, String, Clicked)>> = RefCell::default();
    }

    pub fn show(notice: &Notice, clicked: impl Fn(Choice) + Send + 'static) -> Result<(), String> {
        hide(notice.key);
        let clicked: Clicked = Arc::new(Mutex::new(clicked));
        #[cfg(target_os = "macos")]
        crate::mac::show_notice(notice, clicked.clone());
        SHOWN.with_borrow_mut(|shown| shown.push((notice.key.to_owned(), notice.title.to_owned(), clicked)));
        Ok(())
    }

    pub fn hide(key: &str) {
        #[cfg(target_os = "macos")]
        crate::mac::hide_notice(key);
        SHOWN.with_borrow_mut(|shown| shown.retain(|(known, ..)| known != key));
    }

    pub fn clear() {
        let keys: Vec<String> = SHOWN.with_borrow(|shown| shown.iter().map(|(key, ..)| key.clone()).collect());
        keys.iter().for_each(|key| hide(key));
    }

    pub fn bring_to_front(window: Window) {
        #[cfg(target_os = "macos")]
        crate::system::raise(window);
        #[cfg(not(target_os = "macos"))]
        let _ = window;
    }

    /// The keys and titles of what is shown.
    pub fn shown() -> Vec<(String, String)> {
        SHOWN.with_borrow(|shown| shown.iter().map(|(key, title, _)| (key.clone(), title.clone())).collect())
    }

    pub fn click(key: &str, choice: Choice) {
        let found = SHOWN.with_borrow(|shown| shown.iter().find(|(known, ..)| known == key).map(|it| it.2.clone()));
        if let Some(clicked) = found {
            clicked.lock().unwrap_or_else(PoisonError::into_inner)(choice);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_cannot_change_the_notification() {
        let notice =
            Notice { key: "a", title: "Finished", text: "</text><b> & \u{1}ខ្មែរ", from: "p", asks: false };
        assert!(xml(&notice).contains("<text>&lt;/text&gt;&lt;b&gt; &amp;  ខ្មែរ</text>"), "{}", xml(&notice));
    }
}
