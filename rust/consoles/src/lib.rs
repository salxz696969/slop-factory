#![cfg(windows)]

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, IsWindowVisible};
use windows::core::BOOL;

/// Parts of the names of these windows in Windows, its Terminal and Wine.
const NAMES: [&str; 2] = ["Console", "CASCADIA"];

unsafe extern "system" fn look(window: HWND, count: LPARAM) -> BOOL {
    let mut name = [0; 256];
    // SAFETY: Windows gave the window, and `count` is the number in `on_screen`, which waits for this.
    unsafe {
        let length = GetClassNameW(window, &mut name);
        let name = String::from_utf16_lossy(&name[..length.max(0) as usize]);
        if NAMES.iter().any(|part| name.contains(part)) && IsWindowVisible(window).as_bool() {
            *(count.0 as *mut usize) += 1;
        }
    }
    true.into()
}

/// How many consoles are on the screen.
pub fn on_screen() -> usize {
    let mut count = 0_usize;
    // SAFETY: the number lives until this returns, and only `look` uses it meanwhile.
    unsafe {
        let _ = EnumWindows(Some(look), LPARAM(&raw mut count as isize));
    }
    count
}
