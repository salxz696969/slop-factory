//! A message for the person, and links that belong in the system's browser.

use crate::rules;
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

/// Shows a file in the Explorer, chosen in its folder.
#[cfg(windows)]
pub fn reveal(file: &std::path::Path) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};
    // The name of a file has no quotes on Windows.
    let choose = HSTRING::from(format!("/select,\"{}\"", file.display()));
    // SAFETY: the texts live until the call returns.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("explorer.exe"),
            &choose,
            None,
            SW_SHOWNORMAL,
        )
    };
}

/// Only addresses for the browser, as in the Electron version: any other kind starts a program, and
/// a file that the app shows can ask for one without a click.
pub fn open(url: &Url) {
    if !rules::is_web(url) {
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
