//! A message for the person, and links that belong in the system's browser.

use tauri::Url;

pub fn say(message: &str) {
    eprintln!("{message}");
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        use windows::core::{HSTRING, w};
        // SAFETY: both texts live until the call returns.
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(message),
                w!("Slop Factory"),
                MB_OK | MB_ICONERROR,
            )
        };
    }
}

/// Only addresses for a browser or a mail program: any other kind could start a program.
pub fn open(url: &Url) {
    if !matches!(url.scheme(), "http" | "https" | "mailto") {
        return;
    }
    #[cfg(windows)]
    {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::{HSTRING, w};
        let address = HSTRING::from(url.as_str());
        // SAFETY: the texts live until the call returns, and nothing else is passed.
        unsafe { ShellExecuteW(None, w!("open"), &address, None, None, SW_SHOWNORMAL) };
    }
    #[cfg(not(windows))]
    eprintln!("This would open in the browser: {url}");
}
