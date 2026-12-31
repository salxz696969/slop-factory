//! The icon in the notification area of Windows. It lives here because talking to Windows needs `unsafe`.
//! Everything belongs to the thread of the windows.

pub use system::*;

/// What the person chose from the tray icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open,
    Quit,
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn tip(text: &str) -> [u16; 128] {
    let mut out = [0_u16; 128];
    for (slot, unit) in out.iter_mut().take(127).zip(text.encode_utf16()) {
        *slot = unit;
    }
    out
}

#[cfg(windows)]
mod system {
    use super::{Action, tip};
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::rc::Rc;
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow,
        GetCursorPos, GetSystemMetrics, HICON, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, LoadIconW, LoadImageW,
        MF_STRING, PostMessageW, RegisterClassW, RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON, SetForegroundWindow,
        TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx,
        WINDOW_EX_STYLE, WM_APP, WM_CONTEXTMENU, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
        WS_OVERLAPPED,
    };
    use windows::core::{PCWSTR, Result, w};

    const ICON_ID: u32 = 1;
    const TRAY_EVENT: u32 = WM_APP + 1;
    const MENU_OPEN: usize = 1;
    const MENU_QUIT: usize = 2;

    struct Tray {
        window: HWND,
        icon: HICON,
        owned_icon: bool,
        tip: [u16; 128],
        taskbar_created: u32,
        wake: Rc<dyn Fn()>,
        actions: VecDeque<Action>,
    }

    thread_local! {
        static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
        static REGISTERED: Cell<bool> = const { Cell::new(false) };
    }

    /// Shows the icon in the notification area of Windows.
    pub fn show(title: &str, wake: impl Fn() + 'static) -> std::result::Result<(), String> {
        clear();
        let class = w!("SlopFactoryTray");
        let tip = tip(title);
        let made = || -> Result<Tray> {
            // SAFETY: the class name and window procedure live as long as the program.
            unsafe {
                let module: HINSTANCE = GetModuleHandleW(None)?.into();
                if !REGISTERED.replace(true) {
                    RegisterClassW(&WNDCLASSW {
                        lpfnWndProc: Some(tray_procedure),
                        hInstance: module,
                        lpszClassName: class,
                        ..Default::default()
                    });
                }
                let (icon, owned_icon) = load_icon(module)?;
                let window = match CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    class,
                    PCWSTR::null(),
                    WS_OVERLAPPED,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(module),
                    None,
                ) {
                    Ok(window) => window,
                    Err(error) => {
                        if owned_icon {
                            let _ = DestroyIcon(icon);
                        }
                        return Err(error);
                    }
                };
                let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
                add_icon(window, icon, &tip);
                Ok(Tray {
                    window,
                    icon,
                    owned_icon,
                    tip,
                    taskbar_created,
                    wake: Rc::new(wake),
                    actions: VecDeque::new(),
                })
            }
        };
        let tray = made().map_err(|error| error.to_string())?;
        TRAY.with_borrow_mut(|slot| *slot = Some(tray));
        #[cfg(target_os = "macos")]
        crate::mac::show_status(title);
        Ok(())
    }

    /// Takes the icon out of the notification area and frees its window and icon.
    pub fn clear() {
        let Some(tray) = TRAY.with_borrow_mut(Option::take) else { return };
        let data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: tray.window,
            uID: ICON_ID,
            ..Default::default()
        };
        // SAFETY: these handles were created by `show` on this thread and are cleaned up once.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            let _ = DestroyWindow(tray.window);
            if tray.owned_icon {
                let _ = DestroyIcon(tray.icon);
            }
        }
    }

    /// Actions chosen since the last call.
    pub fn take() -> Vec<Action> {
        TRAY.with_borrow_mut(|slot| slot.as_mut().map(|tray| tray.actions.drain(..).collect()).unwrap_or_default())
    }

    unsafe fn load_icon(module: HINSTANCE) -> Result<(HICON, bool)> {
        // SAFETY: loads icon resource 1 embedded by `build.rs`, or falls back to the system default icon.
        unsafe {
            let width = GetSystemMetrics(SM_CXSMICON);
            let height = GetSystemMetrics(SM_CYSMICON);
            let resource = PCWSTR(std::ptr::without_provenance(1));
            if let Ok(handle) = LoadImageW(Some(module), resource, IMAGE_ICON, width, height, LR_DEFAULTCOLOR) {
                return Ok((HICON(handle.0), true));
            }
            Ok((LoadIconW(None, IDI_APPLICATION)?, false))
        }
    }

    unsafe fn add_icon(window: HWND, icon: HICON, tip: &[u16; 128]) {
        let data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: ICON_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY_EVENT,
            hIcon: icon,
            szTip: *tip,
            ..Default::default()
        };
        // SAFETY: `window` and `icon` are live handles on this thread.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &data);
        }
    }

    unsafe fn show_menu(window: HWND) -> Option<Action> {
        // SAFETY: menu handles are created, shown synchronously and destroyed on the same thread.
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return None };
            let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("Open"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit"));
            let mut cursor = POINT::default();
            let _ = GetCursorPos(&mut cursor);
            let _ = SetForegroundWindow(window);
            let flags = (TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_BOTTOMALIGN).0;
            let chosen = TrackPopupMenuEx(menu, flags, cursor.x, cursor.y, window, None);
            let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);
            match chosen.0 as usize {
                MENU_OPEN => Some(Action::Open),
                MENU_QUIT => Some(Action::Quit),
                _ => None,
            }
        }
    }

    fn push(action: Action) {
        let wake = TRAY.with_borrow_mut(|slot| {
            let tray = slot.as_mut()?;
            tray.actions.push_back(action);
            Some(tray.wake.clone())
        });
        if let Some(wake) = wake {
            wake();
        }
    }

    unsafe extern "system" fn tray_procedure(window: HWND, message: u32, word: WPARAM, long: LPARAM) -> LRESULT {
        if message == TRAY_EVENT {
            match long.0 as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => push(Action::Open),
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    // SAFETY: runs on the thread that owns `window`.
                    if let Some(action) = unsafe { show_menu(window) } {
                        push(action);
                    }
                }
                _ => {}
            }
            return LRESULT(0);
        }
        let restore = TRAY.with_borrow(|slot| {
            let tray = slot.as_ref()?;
            (tray.taskbar_created != 0 && message == tray.taskbar_created).then_some((tray.icon, tray.tip))
        });
        if let Some((icon, tip)) = restore {
            // SAFETY: Explorer restarted; re-add the tray icon for this live window and icon.
            unsafe { add_icon(window, icon, &tip) };
            return LRESULT(0);
        }
        // SAFETY: forwards unhandled messages to Windows.
        unsafe { DefWindowProcW(window, message, word, long) }
    }
}

/// Keeps what is shown, also for the tests. On a Mac an item in the menu bar shows it.
#[cfg(not(windows))]
mod system {
    use super::Action;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    struct Tray {
        title: String,
        wake: Rc<dyn Fn()>,
        actions: VecDeque<Action>,
    }

    thread_local! {
        static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
    }

    pub fn show(title: &str, wake: impl Fn() + 'static) -> Result<(), String> {
        let tray = Tray { title: title.to_owned(), wake: Rc::new(wake), actions: VecDeque::new() };
        TRAY.with_borrow_mut(|slot| *slot = Some(tray));
        Ok(())
    }

    pub fn clear() {
        TRAY.with_borrow_mut(Option::take);
        #[cfg(target_os = "macos")]
        crate::mac::clear_status();
    }

    pub fn take() -> Vec<Action> {
        TRAY.with_borrow_mut(|slot| slot.as_mut().map(|tray| tray.actions.drain(..).collect()).unwrap_or_default())
    }

    /// The tooltip of the icon, if one is shown.
    pub fn shown() -> Option<String> {
        TRAY.with_borrow(|slot| slot.as_ref().map(|tray| tray.title.clone()))
    }

    pub fn trigger(action: Action) {
        let wake = TRAY.with_borrow_mut(|slot| {
            let tray = slot.as_mut()?;
            tray.actions.push_back(action);
            Some(tray.wake.clone())
        });
        if let Some(wake) = wake {
            wake();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tip_encodes_and_null_terminates() {
        let short = tip("Slop Factory");
        let end = short.iter().position(|&unit| unit == 0).unwrap();
        assert_eq!(String::from_utf16(&short[..end]).unwrap(), "Slop Factory");
        let long = tip(&"a".repeat(200));
        assert_eq!(long[126], b'a' as u16);
        assert_eq!(long[127], 0);
    }

    #[cfg(windows)]
    #[test]
    fn show_and_clear_clean_up() {
        show("Slop Factory", || {}).unwrap();
        assert_eq!(take(), []);
        clear();
    }

    #[cfg(not(windows))]
    #[test]
    fn trigger_queues_actions_and_wakes() {
        use std::cell::Cell;
        use std::rc::Rc;

        let wakes = Rc::new(Cell::new(0_usize));
        let count = wakes.clone();
        show("Slop Factory", move || count.set(count.get() + 1)).unwrap();
        assert_eq!(shown().as_deref(), Some("Slop Factory"));
        trigger(Action::Open);
        trigger(Action::Quit);
        assert_eq!(wakes.get(), 2);
        assert_eq!(take(), [Action::Open, Action::Quit]);
        assert_eq!(take(), []);
        clear();
        assert_eq!(shown(), None);
    }
}
