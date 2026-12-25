//! Takes the title bar of Windows away and keeps all else of the frame: its edges, its shadow, moving, and the choice of
//! places that Windows 11 shows at the button to maximize. For that the window says what is under the mouse with the
//! names of Windows (`WM_NCHITTEST`), so the mouse never gets to the app there and the buttons are pressed here.

use crate::system::watch;
use crate::title_bar::{Button, Spot, begin_title_bar, forget, mouse, spot, title_bar};
use crate::wire::Window;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect, ScreenToClient,
};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETAUTOHIDEBAREX, ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA,
    DefSubclassProc, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, HTCAPTION, HTCLIENT, HTCLOSE, HTMAXBUTTON, HTMINBUTTON, HTTOP, IsZoomed, NCCALCSIZE_PARAMS,
    PostMessageW, SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE, SM_CXPADDEDBORDER, SM_CYSIZEFRAME, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WINDOW_EX_STYLE,
    WM_DPICHANGED, WM_MOUSEMOVE, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN,
    WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_SYSCOMMAND, WS_OVERLAPPEDWINDOW,
};

/// A taskbar that hides comes back when the mouse touches the edge of the screen, but not where a window without a title bar
/// covers that edge. So many pixels stay free.
const FOR_TASKBAR: i32 = 2;

/// The app draws the bar of this window from now on.
pub fn take_title_bar(window: Window) {
    if title_bar(window).is_some() {
        return;
    }
    if let Err(error) = watch(window) {
        // The bar of Windows stays, and all works as before.
        eprintln!("title bar: {error}");
        return;
    }
    begin_title_bar(window);
    let same = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE;
    // SAFETY: the window is being drawn, so it is there. It keeps its place and only measures its frame again.
    let _ = unsafe { SetWindowPos(handle(window), None, 0, 0, 0, 0, SWP_FRAMECHANGED | same) };
}

pub fn takes_title_bar() -> bool {
    true
}

/// How much of a new window the bar of Windows takes, in points. The window library adds it to the size it is asked for.
pub fn caption_height() -> f32 {
    // SAFETY: this only looks something up.
    let dpi = unsafe { GetDpiForSystem() };
    caption(dpi) as f32 * 96.0 / dpi as f32
}

fn caption(dpi: u32) -> i32 {
    let mut frame = RECT::default();
    // SAFETY: `frame` is there for the answer.
    let _ = unsafe { AdjustWindowRectExForDpi(&mut frame, WS_OVERLAPPEDWINDOW, false, WINDOW_EX_STYLE::default(), dpi) };
    -frame.top
}

fn handle(window: Window) -> HWND {
    HWND(window.0 as *mut core::ffi::c_void)
}

fn is_large(window: HWND) -> bool {
    // SAFETY: this only looks something up.
    unsafe { IsZoomed(window) }.as_bool()
}

/// How thick the edge is that changes the size. A maximized window has it outside of the screen.
fn edge(window: HWND) -> i32 {
    // SAFETY: these only look something up.
    unsafe {
        let dpi = GetDpiForWindow(window);
        GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

fn draw_again(window: HWND) {
    // SAFETY: the window is there, because it got a message.
    let _ = unsafe { InvalidateRect(Some(window), None, false) };
}

fn button_of(word: WPARAM) -> Option<Button> {
    match word.0 as u32 {
        HTMINBUTTON => Some(Button::Minimize),
        HTMAXBUTTON => Some(Button::Maximize),
        HTCLOSE => Some(Button::Close),
        _ => None,
    }
}

/// Leaves the edges free at which a taskbar hides.
fn leave_taskbar(window: &RECT, content: &mut RECT) {
    let size = size_of::<APPBARDATA>() as u32;
    let mut asked = APPBARDATA { cbSize: size, ..Default::default() };
    // SAFETY: each structure says how large it is, and lives longer than the question.
    unsafe {
        if SHAppBarMessage(ABM_GETSTATE, &mut asked) as u32 & ABS_AUTOHIDE == 0 {
            return;
        }
        let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromRect(window, MONITOR_DEFAULTTONEAREST), &mut screen).as_bool() {
            return;
        }
        for side in [ABE_LEFT, ABE_TOP, ABE_RIGHT, ABE_BOTTOM] {
            let mut asked = APPBARDATA { cbSize: size, uEdge: side, rc: screen.rcMonitor, ..Default::default() };
            if SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &mut asked) == 0 {
                continue;
            }
            match side {
                ABE_LEFT => content.left += FOR_TASKBAR,
                ABE_TOP => content.top += FOR_TASKBAR,
                ABE_RIGHT => content.right -= FOR_TASKBAR,
                _ => content.bottom -= FOR_TASKBAR,
            }
        }
    }
}

/// Hears each message of a window first. Gives the answer when nobody else has to hear it.
pub(crate) fn hear(window: HWND, message: u32, word: WPARAM, long: LPARAM) -> Option<LRESULT> {
    let id = Window(window.0 as isize);
    title_bar(id)?;
    // SAFETY: this only passes on what Windows gave.
    let pass_on = || unsafe { DefSubclassProc(window, message, word, long) };
    match message {
        // The content begins at the top of the window; the other three edges stay as they are.
        WM_NCCALCSIZE if word.0 != 0 => {
            let sizes = long.0 as *mut NCCALCSIZE_PARAMS;
            // SAFETY: with this message and a `word` that is not 0, Windows gives a place that is ours until the answer.
            let whole = unsafe { (*sizes).rgrc[0] };
            let answer = pass_on();
            // SAFETY: as above.
            let content = unsafe { &mut (*sizes).rgrc[0] };
            content.top = whole.top;
            if is_large(window) {
                content.top += edge(window);
                leave_taskbar(&whole, content);
            }
            Some(answer)
        }
        WM_NCHITTEST => {
            let answer = pass_on();
            if answer.0 != HTCLIENT as isize {
                return Some(answer);
            }
            let mut at = POINT { x: (long.0 as i16).into(), y: ((long.0 >> 16) as i16).into() };
            // SAFETY: `at` is there for the answer.
            let _ = unsafe { ScreenToClient(window, &mut at) };
            let name = if at.y < edge(window) && !is_large(window) {
                HTTOP
            } else {
                match spot(id, at.x, at.y) {
                    Spot::Button(Button::Minimize) => HTMINBUTTON,
                    Spot::Button(Button::Maximize) => HTMAXBUTTON,
                    Spot::Button(Button::Close) => HTCLOSE,
                    Spot::Drag => HTCAPTION,
                    Spot::App => HTCLIENT,
                }
            };
            Some(LRESULT(name as isize))
        }
        WM_NCMOUSEMOVE => {
            let over = button_of(word);
            if mouse(id, |mouse| mouse.over = over) {
                draw_again(window);
            }
            if over.is_some() {
                let mut wanted = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: window,
                    dwHoverTime: 0,
                };
                // SAFETY: the structure says how large it is.
                let _ = unsafe { TrackMouseEvent(&mut wanted) };
            }
            None
        }
        WM_NCMOUSELEAVE | WM_MOUSEMOVE => {
            if mouse(id, |mouse| mouse.over = None) {
                draw_again(window);
            }
            None
        }
        // Windows would draw its own old buttons while one is held.
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if button_of(word).is_some() => {
            let button = button_of(word);
            if mouse(id, |mouse| (mouse.over, mouse.down) = (button, button)) {
                draw_again(window);
            }
            Some(LRESULT(0))
        }
        WM_NCLBUTTONUP if button_of(word).is_some() => {
            let held = title_bar(id).and_then(|mouse| mouse.down);
            if mouse(id, |mouse| mouse.down = None) {
                draw_again(window);
            }
            let command = match held.filter(|_| held == button_of(word)) {
                Some(Button::Minimize) => SC_MINIMIZE,
                Some(Button::Maximize) if is_large(window) => SC_RESTORE,
                Some(Button::Maximize) => SC_MAXIMIZE,
                Some(Button::Close) => SC_CLOSE,
                None => return Some(LRESULT(0)),
            };
            // SAFETY: the window is there, because it got this message.
            let _ = unsafe { PostMessageW(Some(window), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0)) };
            Some(LRESULT(0))
        }
        // On a screen with another scaling the window library makes the content as large as it was, and adds a bar for it that is
        // not there.
        WM_DPICHANGED => {
            let answer = pass_on();
            if !is_large(window) {
                let mut place = RECT::default();
                // SAFETY: `place` is there for the answer, and only the height changes.
                unsafe {
                    if GetWindowRect(window, &mut place).is_ok() {
                        let height = place.bottom - place.top - caption(GetDpiForWindow(window));
                        let same = SWP_NOMOVE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE;
                        let _ = SetWindowPos(window, None, 0, 0, place.right - place.left, height, same);
                    }
                }
            }
            Some(answer)
        }
        WM_NCDESTROY => {
            forget(id);
            None
        }
        _ => None,
    }
}