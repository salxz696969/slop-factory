//! What the person chose in the settings of Windows about how things look.

/// Desktop pixels, including when a drag has left the source window.
#[cfg(windows)]
pub fn cursor_position() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut point = POINT::default();
    // SAFETY: Windows writes one POINT into the supplied local variable.
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some((point.x, point.y))
}

/// Prompts unfocused windows of this process to repaint (e.g. to update a remote tab drop line during a drag).
#[cfg(windows)]
pub fn redraw_other_windows() {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::Graphics::Gdi::InvalidateRect;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindowThreadProcessId, IsWindowVisible,
    };
    use windows::core::BOOL;

    struct State {
        pid: u32,
        front: HWND,
    }

    unsafe extern "system" fn visit(hwnd: HWND, state: LPARAM) -> BOOL {
        // SAFETY: `state` points to the `State` struct living on the stack for the duration of `EnumWindows`.
        unsafe {
            let state = &*(state.0 as *const State);
            if hwnd != state.front && IsWindowVisible(hwnd).as_bool() {
                let mut pid = 0_u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid == state.pid {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
        }
        BOOL(1)
    }

    // SAFETY: `state` lives through the synchronous `EnumWindows` call.
    unsafe {
        let state = State { pid: std::process::id(), front: GetForegroundWindow() };
        let _ = EnumWindows(Some(visit), LPARAM(std::ptr::from_ref(&state) as isize));
    }
}

#[cfg(target_os = "macos")]
pub use crate::mac::redraw_other_windows;

#[cfg(not(any(windows, target_os = "macos")))]
pub fn redraw_other_windows() {}

/// Use the file association without interpreting a command line.
#[cfg(windows)]
pub fn open_document(path: &std::path::Path) -> bool {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};
    let file = HSTRING::from(path.as_os_str());
    // SAFETY: the strings live through the call. No arguments or working directory are supplied.
    let result = unsafe { ShellExecuteW(None, w!("open"), &file, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    result.0 as isize > 32
}

#[cfg(not(windows))]
pub fn open_document(path: &std::path::Path) -> bool {
    let program = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let Ok(mut child) = std::process::Command::new(program).arg(path).spawn() else { return false };
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    true
}

/// Whether things may move: "Animation effects", which a browser gives to pages as `prefers-reduced-motion`.
#[cfg(windows)]
pub fn animations() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
    let mut on = windows::core::BOOL(1);
    let place = std::ptr::from_mut(&mut on).cast();
    // SAFETY: this question writes one BOOL to the place it is given.
    let asked = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(place), Default::default()) };
    asked.is_err() || on.as_bool()
}

/// How far one notch of the wheel goes, in points: as in Chrome, where a line is a third of 100.
#[cfg(windows)]
pub fn notch() -> f32 {
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETWHEELSCROLLLINES, SystemParametersInfoW};
    let mut lines = 3_u32;
    let place = std::ptr::from_mut(&mut lines).cast();
    // SAFETY: this question writes one number to the place it is given, and leaves it when it fails.
    let _ = unsafe { SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, Some(place), Default::default()) };
    // The largest number means a whole page.
    lines.min(20) as f32 * 100.0 / 3.0
}

#[cfg(not(windows))]
pub fn notch() -> f32 {
    100.0
}

/// Whether things may move: not with "Reduce motion".
#[cfg(target_os = "macos")]
pub fn animations() -> bool {
    !objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn animations() -> bool {
    true
}

/// Writes a Windows `.lnk` shortcut pointing at `target` with its embedded icon.
#[cfg(windows)]
pub fn create_shortcut(link: &std::path::Path, target: &std::path::Path, description: &str) -> Result<(), String> {
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{HSTRING, Interface, Result};

    if let Some(parent) = link.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    // SAFETY: COM is initialized on this thread when needed, and every string lives through its call.
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let uninit = init == S_OK || init == S_FALSE;
        if !uninit && init != RPC_E_CHANGED_MODE {
            return init.ok().map_err(|error| error.to_string());
        }
        let saved = (|| -> Result<()> {
            let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let target_wide = HSTRING::from(target.as_os_str());
            shortcut.SetPath(&target_wide)?;
            if let Some(folder) = target.parent() {
                let folder_wide = HSTRING::from(folder.as_os_str());
                shortcut.SetWorkingDirectory(&folder_wide)?;
            }
            let words = HSTRING::from(description);
            shortcut.SetDescription(&words)?;
            shortcut.SetIconLocation(&target_wide, 0)?;
            let file: IPersistFile = shortcut.cast()?;
            let link_wide = HSTRING::from(link.as_os_str());
            file.Save(&link_wide, true)?;
            Ok(())
        })();
        if uninit {
            CoUninitialize();
        }
        saved.map_err(|error| error.to_string())
    }
}

#[cfg(not(windows))]
pub fn create_shortcut(_link: &std::path::Path, _target: &std::path::Path, _description: &str) -> Result<(), String> {
    Ok(())
}

/// Asks a yes/no question in a native Windows dialog, defaulting to No.
#[cfg(windows)]
pub fn confirm(title: &str, message: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_YESNO, MessageBoxW};
    use windows::core::HSTRING;
    let (title, message) = (HSTRING::from(title), HSTRING::from(message));
    // SAFETY: both strings live through the modal dialog call.
    unsafe { MessageBoxW(None, &message, &title, MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES }
}

#[cfg(not(windows))]
pub fn confirm(_title: &str, _message: &str) -> bool {
    false
}

/// Whether Windows or another program holds these keys for the whole system, so that they never reach this window. Windows
/// lists no such keys, so they are tried: keys that another program holds cannot be taken, and those that could are given
/// back at once. Keys that a program only watches with a keyboard hook, and the keys with the Windows key, are not found.
#[cfg(windows)]
pub fn held_elsewhere(chord: crate::Chord) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
    };
    const TRIED: i32 = 0xbf7e;
    let mut held = MOD_NOREPEAT;
    for (on, modifier) in [(chord.ctrl, MOD_CONTROL), (chord.alt, MOD_ALT), (chord.shift, MOD_SHIFT)] {
        if on {
            held |= modifier;
        }
    }
    // SAFETY: the keys belong to this thread only between the two calls, and no window is named.
    unsafe {
        if RegisterHotKey(None, TRIED, held, chord.key).is_ok() {
            let _ = UnregisterHotKey(None, TRIED);
            false
        } else {
            true
        }
    }
}

#[cfg(target_os = "macos")]
pub use crate::mac::held_elsewhere;

#[cfg(not(any(windows, target_os = "macos")))]
pub fn held_elsewhere(_chord: crate::Chord) -> bool {
    false
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn shortcut_is_written_on_windows() {
        let exe = std::env::current_exe().unwrap();
        let link = std::env::temp_dir().join(format!("slop-factory-test-{}.lnk", std::process::id()));
        let _ = std::fs::remove_file(&link);
        create_shortcut(&link, &exe, "Slop Factory").unwrap();
        assert!(std::fs::metadata(&link).unwrap().len() > 0);
        let _ = std::fs::remove_file(&link);
    }
}
