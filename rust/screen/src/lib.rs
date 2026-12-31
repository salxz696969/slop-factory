//! The screen itself, with the calls of Windows or macOS: pictures of it, the windows on it, the mouse and the keyboard.
//! Other systems have none of it, and the tools say so.

#[cfg(not(target_os = "macos"))]
use serde_json::Value;

/// The width of the pictures that agents get. Wider screens are made smaller.
pub const WIDEST: u32 = 1400;

/// A picture of the whole screen, made smaller when it is wide.
pub struct Picture {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Where the screen starts, which is left of 0 with a screen left of the main one.
    pub left: i32,
    pub top: i32,
    /// Pixels of the picture per pixel of the screen.
    pub scale: f64,
}

/// The numbers Windows has for keys, by name, as agents write them: `ctrl+shift+s`, `enter`, `f5`. A Mac takes them from
/// there, with Command in the place of the key of Windows.
pub fn parse_keys(keys: &str) -> Result<Vec<u16>, String> {
    let named: &[(&str, u16)] = &[
        ("ctrl", 0x11),
        ("control", 0x11),
        ("shift", 0x10),
        ("alt", 0x12),
        ("win", 0x5b),
        ("meta", 0x5b),
        ("cmd", 0x5b),
        ("command", 0x5b),
        ("option", 0x12),
        ("enter", 0x0d),
        ("return", 0x0d),
        ("tab", 0x09),
        ("escape", 0x1b),
        ("esc", 0x1b),
        ("backspace", 0x08),
        ("delete", 0x2e),
        ("space", 0x20),
        ("up", 0x26),
        ("down", 0x28),
        ("left", 0x25),
        ("right", 0x27),
        ("arrowup", 0x26),
        ("arrowdown", 0x28),
        ("arrowleft", 0x25),
        ("arrowright", 0x27),
        ("home", 0x24),
        ("end", 0x23),
        ("pageup", 0x21),
        ("pagedown", 0x22),
        ("insert", 0x2d),
    ];
    let mut out = Vec::new();
    for part in keys.split('+').map(|part| part.trim().to_ascii_lowercase()) {
        let key = if let Some((_, number)) = named.iter().find(|(name, _)| *name == part) {
            *number
        } else if let Some(number) = part
            .strip_prefix('f')
            .and_then(|it| it.parse::<u16>().ok())
            .filter(|it| (1..=24).contains(it))
        {
            0x6f + number
        } else if part.len() == 1 && part.as_bytes()[0].is_ascii_alphanumeric() {
            u16::from(part.as_bytes()[0].to_ascii_uppercase())
        } else {
            return Err(format!(
                "Unknown key {part:?}. Write keys as ctrl+s, alt+f4, enter or f5."
            ));
        };
        out.push(key);
    }
    if out.is_empty() {
        return Err("Give the keys to press, such as ctrl+s.".into());
    }
    Ok(out)
}

/// A PNG of pixels in the order of Windows (blue, green, red, unused), made at most `widest` wide.
pub fn encode(
    bgra: &[u8],
    width: u32,
    height: u32,
    widest: u32,
) -> Result<(Vec<u8>, u32, u32, f64), String> {
    let scale = if width > widest {
        f64::from(widest) / f64::from(width)
    } else {
        1.0
    };
    let (out_w, out_h) = (
        ((f64::from(width) * scale).round() as u32).max(1),
        ((f64::from(height) * scale).round() as u32).max(1),
    );
    let mut rgb = Vec::with_capacity((out_w * out_h * 3) as usize);
    for y in 0..out_h {
        let from_y = ((f64::from(y) / scale) as u32).min(height - 1);
        for x in 0..out_w {
            let from_x = ((f64::from(x) / scale) as u32).min(width - 1);
            let at = ((from_y * width + from_x) * 4) as usize;
            let pixel = bgra
                .get(at..at + 3)
                .ok_or("The screenshot was cut short.")?;
            rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
        }
    }
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, out_w, out_h);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
        writer
            .write_image_data(&rgb)
            .map_err(|error| error.to_string())?;
    }
    Ok((png, out_w, out_h, scale))
}

#[cfg(windows)]
pub use windows_screen::*;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::*;

/// Whether this system lets a program use its screen at all.
pub const WORKS: bool = cfg!(any(windows, target_os = "macos"));

#[cfg(not(any(windows, target_os = "macos")))]
mod elsewhere {
    use super::{Picture, Value};

    const ONLY: &str = "Screen control works only on Windows and on a Mac.";

    pub fn picture() -> Result<Picture, String> {
        Err(ONLY.into())
    }
    pub fn windows() -> Result<Vec<Value>, String> {
        Err(ONLY.into())
    }
    pub fn click(_: (i32, i32), _: &str, _: u32) -> Result<(), String> {
        Err(ONLY.into())
    }
    pub fn scroll(_: (i32, i32), _: i32) -> Result<(), String> {
        Err(ONLY.into())
    }
    pub fn type_text(_: &str) -> Result<(), String> {
        Err(ONLY.into())
    }
    pub fn press(_: &[u16]) -> Result<(), String> {
        Err(ONLY.into())
    }
    pub fn focus(_: isize) -> Result<(), String> {
        Err(ONLY.into())
    }
    pub fn stop_asked() -> bool {
        false
    }
    pub fn watch_for_escape() {}
}

#[cfg(not(any(windows, target_os = "macos")))]
pub use elsewhere::*;

#[cfg(windows)]
mod windows_screen {
    use super::{Picture, Value, encode};
    use serde_json::json;
    use std::sync::Once;
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap,
        CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC,
        SRCCOPY, SelectObject,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
        KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN,
        MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN,
        MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput, VIRTUAL_KEY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, EnumWindows, GetMessageW, GetSystemMetrics, GetWindowRect,
        GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
        SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_RESTORE, SetCursorPos, SetForegroundWindow,
        SetWindowsHookExW, ShowWindow, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
    };
    use windows::core::BOOL;

    static STOP: AtomicBool = AtomicBool::new(false);
    const ESCAPE: u32 = 0x1b;

    pub fn picture() -> Result<Picture, String> {
        // SAFETY: plain calls of GDI on the whole screen; every object made here is deleted again.
        unsafe {
            let (left, top) = (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
            );
            let (width, height) = (
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            );
            if width <= 0 || height <= 0 {
                return Err("Windows reports no screen.".into());
            }
            let screen = GetDC(None);
            let memory = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let old = SelectObject(memory, bitmap.into());
            let copied = BitBlt(
                memory,
                0,
                0,
                width,
                height,
                Some(screen),
                left,
                top,
                SRCCOPY | CAPTUREBLT,
            );
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut pixels = vec![0u8; (width * height * 4) as usize];
            let lines = GetDIBits(
                memory,
                bitmap,
                0,
                height as u32,
                Some(pixels.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            );
            SelectObject(memory, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            ReleaseDC(None, screen);
            copied.map_err(|error| format!("The screen could not be copied: {error}"))?;
            if lines == 0 {
                return Err("The screen could not be read.".into());
            }
            let (png, out_w, out_h, scale) =
                encode(&pixels, width as u32, height as u32, crate::WIDEST)?;
            Ok(Picture {
                png,
                width: out_w,
                height: out_h,
                left,
                top,
                scale,
            })
        }
    }

    /// The windows that a person sees, the front one first, with their places in pixels of the screen.
    pub fn windows() -> Result<Vec<Value>, String> {
        let mut found: Vec<Value> = Vec::new();
        unsafe extern "system" fn each(window: HWND, list: LPARAM) -> BOOL {
            // SAFETY: `list` is the vector below, alive during `EnumWindows`.
            unsafe {
                let list = &mut *(list.0 as *mut Vec<Value>);
                if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
                    return true.into();
                }
                let mut cloaked = 0u32;
                let asked = DwmGetWindowAttribute(
                    window,
                    DWMWA_CLOAKED,
                    (&raw mut cloaked).cast(),
                    size_of::<u32>() as u32,
                );
                if asked.is_ok() && cloaked != 0 {
                    return true.into();
                }
                let length = GetWindowTextLengthW(window);
                if length <= 0 {
                    return true.into();
                }
                let mut title = vec![0u16; length as usize + 1];
                let got = GetWindowTextW(window, &mut title);
                let title = String::from_utf16_lossy(&title[..got as usize]);
                let mut rect = RECT::default();
                let _ = GetWindowRect(window, &mut rect);
                if list.len() < 40 {
                    list.push(json!({
                        "windowId": window.0 as isize,
                        "title": title,
                        "program": program_of(window),
                        "x": rect.left, "y": rect.top,
                        "width": rect.right - rect.left, "height": rect.bottom - rect.top,
                    }));
                }
                true.into()
            }
        }
        // SAFETY: the callback only reads windows and writes into `found`.
        unsafe { EnumWindows(Some(each), LPARAM((&raw mut found) as isize)) }
            .map_err(|error| format!("The windows could not be listed: {error}"))?;
        Ok(found)
    }

    unsafe fn program_of(window: HWND) -> String {
        unsafe {
            let mut process = 0u32;
            GetWindowThreadProcessId(window, Some(&mut process));
            let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) else {
                return String::new();
            };
            let mut name = vec![0u16; 1024];
            let mut length = name.len() as u32;
            let read = QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(name.as_mut_ptr()),
                &mut length,
            );
            let _ = CloseHandle(handle);
            if read.is_err() {
                return String::new();
            }
            let path = String::from_utf16_lossy(&name[..length as usize]);
            path.rsplit(['\\', '/'])
                .next()
                .unwrap_or_default()
                .to_owned()
        }
    }

    fn send(inputs: &[INPUT]) -> Result<(), String> {
        // SAFETY: the inputs are complete structures of their kind.
        let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
        if sent as usize == inputs.len() {
            Ok(())
        } else {
            Err("Windows refused the input. A window of an administrator may be in front.".into())
        }
    }

    fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: flags,
                    mouseData: data as u32,
                    ..Default::default()
                },
            },
        }
    }

    fn key(key: u16, flags: KEYBD_EVENT_FLAGS, unicode: u16) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(key),
                    wScan: unicode,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        }
    }

    fn move_to(at: (i32, i32)) -> Result<(), String> {
        // SAFETY: a plain call with numbers.
        unsafe { SetCursorPos(at.0, at.1) }
            .map_err(|error| format!("The mouse could not move: {error}"))
    }

    pub fn click(at: (i32, i32), button: &str, times: u32) -> Result<(), String> {
        move_to(at)?;
        let (down, up) = match button {
            "right" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        };
        let mut inputs = Vec::new();
        for _ in 0..times {
            inputs.extend([mouse(down, 0), mouse(up, 0)]);
        }
        send(&inputs)
    }

    pub fn scroll(at: (i32, i32), down: i32) -> Result<(), String> {
        move_to(at)?;
        send(&[mouse(MOUSEEVENTF_WHEEL, -down * 120)])
    }

    pub fn type_text(text: &str) -> Result<(), String> {
        let mut inputs = Vec::new();
        for unit in text.encode_utf16() {
            inputs.push(key(0, KEYEVENTF_UNICODE, unit));
            inputs.push(key(0, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP, unit));
        }
        send(&inputs)
    }

    pub fn press(keys: &[u16]) -> Result<(), String> {
        let mut inputs: Vec<INPUT> = keys
            .iter()
            .map(|it| key(*it, KEYBD_EVENT_FLAGS(0), 0))
            .collect();
        inputs.extend(keys.iter().rev().map(|it| key(*it, KEYEVENTF_KEYUP, 0)));
        send(&inputs)
    }

    pub fn focus(window: isize) -> Result<(), String> {
        let window = HWND(window as *mut _);
        // SAFETY: plain calls with a handle; a window that is gone makes them fail.
        unsafe {
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            // Windows lets a program bring a window forward right after a key of its own.
            send(&[
                key(0x12, KEYBD_EVENT_FLAGS(0), 0),
                key(0x12, KEYEVENTF_KEYUP, 0),
            ])?;
            if SetForegroundWindow(window).as_bool() {
                Ok(())
            } else {
                Err("Windows did not bring that window forward.".into())
            }
        }
    }

    /// Whether the person pressed Esc on the keyboard since the last question.
    pub fn stop_asked() -> bool {
        STOP.swap(false, Ordering::Relaxed)
    }

    unsafe extern "system" fn heard(code: i32, message: WPARAM, key: LPARAM) -> LRESULT {
        // SAFETY: Windows gives a KBDLLHOOKSTRUCT with every key of this hook.
        unsafe {
            if code >= 0 && (message.0 as u32 == WM_KEYDOWN || message.0 as u32 == WM_SYSKEYDOWN) {
                let key = &*(key.0 as *const KBDLLHOOKSTRUCT);
                // Only a person's Esc counts, not one that an agent sent.
                if key.vkCode == ESCAPE && (key.flags.0 & LLKHF_INJECTED.0) == 0 {
                    STOP.store(true, Ordering::Relaxed);
                }
            }
            CallNextHookEx(None, code, message, key)
        }
    }

    /// Listens for Esc on the keyboard from the first time an agent takes the screen, on a thread of its own.
    pub fn watch_for_escape() {
        static STARTED: Once = Once::new();
        STARTED.call_once(|| {
            std::thread::spawn(|| {
                // SAFETY: the hook lives as long as this thread, which waits for messages forever.
                unsafe {
                    let Ok(_hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(heard), None, 0) else {
                        return;
                    };
                    let mut message = MSG::default();
                    while GetMessageW(&mut message, None, 0, 0).as_bool() {}
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_read_as_agents_write_them() {
        assert_eq!(
            parse_keys("ctrl+shift+s").unwrap(),
            [0x11, 0x10, u16::from(b'S')]
        );
        assert_eq!(parse_keys("Alt+F4").unwrap(), [0x12, 0x73]);
        assert_eq!(parse_keys("enter").unwrap(), [0x0d]);
        assert!(parse_keys("ctrl+banana").is_err());
    }

    #[test]
    fn a_wide_screen_becomes_a_smaller_picture() {
        let (width, height) = (2800, 10);
        let pixels = vec![200u8; (width * height * 4) as usize];
        let (png, w, h, scale) = encode(&pixels, width, height, 1400).unwrap();
        assert_eq!((w, h, scale), (1400, 5, 0.5));
        assert_eq!(&png[1..4], b"PNG");
    }
}
