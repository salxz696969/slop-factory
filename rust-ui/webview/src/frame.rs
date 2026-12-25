//! Takes the title bar of Windows away and keeps all else of the frame: its edges, its shadow, moving, and the choice of
//! places that Windows 11 shows at the button to maximize. For that the window says what is under the mouse with the
//! names of Windows (`WM_NCHITTEST`), so the mouse never gets to the app there and the buttons are pressed here.

use crate::system::watch;
use crate::title_bar::{Button, Spot, begin_title_bar, forget, mouse, smallest, spot, title_bar};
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
    GetForegroundWindow, GetWindowRect, HTCAPTION, HTCLIENT, HTCLOSE, HTMAXBUTTON, HTMINBUTTON, HTTOP, IsZoomed,
    MINMAXINFO, NCCALCSIZE_PARAMS, PostMessageW, SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE, SM_CXPADDEDBORDER,
    SM_CYSIZEFRAME, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
    SetWindowPos, WINDOW_EX_STYLE, WM_DPICHANGED, WM_GETMINMAXINFO, WM_MOUSEMOVE, WM_NCACTIVATE, WM_NCCALCSIZE,
    WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE,
    WM_SYSCOMMAND, WS_OVERLAPPEDWINDOW,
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
    // SAFETY: the window is there, because it was just found. It keeps its place and only measures its frame again.
    let _ = unsafe { SetWindowPos(handle(window), None, 0, 0, 0, 0, SWP_FRAMECHANGED | same) };
}

pub fn takes_title_bar() -> bool {
    true
}

/// Whether no other program is in front, also while a web page in the window has the keyboard.
pub fn is_in_front(window: Window) -> bool {
    // SAFETY: this only looks something up.
    unsafe { GetForegroundWindow() == handle(window) }
}

/// How much of a new window the bar of Windows takes, in points. The window library adds it to the size it is asked for.
pub fn caption_height() -> f32 {
    // SAFETY: this only looks something up.
    let dpi = unsafe { GetDpiForSystem() };
    -frame(dpi).top as f32 * 96.0 / dpi as f32
}

/// How far a window with a bar of Windows reaches beyond its content.
fn frame(dpi: u32) -> RECT {
    let mut frame = RECT::default();
    // SAFETY: `frame` is there for the answer.
    let _ =
        unsafe { AdjustWindowRectExForDpi(&mut frame, WS_OVERLAPPEDWINDOW, false, WINDOW_EX_STYLE::default(), dpi) };
    frame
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
        // The other program that comes to the front makes the signs dimmer.
        WM_NCACTIVATE => {
            draw_again(window);
            None
        }
        WM_GETMINMAXINFO => {
            let (width, height) = smallest(id)?;
            let answer = pass_on();
            // SAFETY: with this message Windows gives a place that is ours until the answer.
            unsafe {
                let frame = frame(GetDpiForWindow(window));
                let least = POINT { x: width + frame.right - frame.left, y: height + frame.bottom };
                (*(long.0 as *mut MINMAXINFO)).ptMinTrackSize = least;
            }
            Some(answer)
        }
        // On a screen with another scaling the window library makes the content as large as it was, and adds a bar for it that is
        // not there.
        WM_DPICHANGED => {
            let place = || {
                let mut place = RECT::default();
                // SAFETY: `place` is there for the answer.
                unsafe { GetWindowRect(window, &mut place) }.ok().map(|()| place)
            };
            let before = place();
            let answer = pass_on();
            // It does nothing when it knows the scaling already.
            if let Some(now) = place().filter(|now| before != Some(*now)) {
                // SAFETY: the window is there, because it got this message, and only its height changes.
                unsafe {
                    // A maximized window has its upper edge above the screen, where the bar would begin.
                    let kept = if is_large(window) { edge(window) } else { 0 };
                    let height = now.bottom - now.top + frame(GetDpiForWindow(window)).top + kept;
                    let same = SWP_NOMOVE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE;
                    let _ = SetWindowPos(window, None, 0, 0, now.right - now.left, height, same);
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

/// With real windows. Outside of Windows they need Wine with a screen.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::title_bar::{TitleBar, set_smallest, set_title_bar};
    use crate::wire::Area;
    use std::cell::RefCell;
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, HTBOTTOM, HTLEFT, HTRIGHT, MSG, PM_REMOVE,
        PeekMessageW, RegisterClassW, SW_MAXIMIZE, SW_RESTORE, SendMessageW, ShowWindow, WNDCLASSW, WS_VISIBLE,
    };
    use windows::core::w;

    thread_local! {
        static COMMANDS: RefCell<Vec<u32>> = RefCell::default();
    }

    /// Writes commands down in place of doing them.
    unsafe extern "system" fn note_commands(window: HWND, message: u32, word: WPARAM, long: LPARAM) -> LRESULT {
        if message == WM_SYSCOMMAND {
            COMMANDS.with_borrow_mut(|commands| commands.push(word.0 as u32));
            return LRESULT(0);
        }
        unsafe { DefWindowProcW(window, message, word, long) }
    }

    /// The content in the coordinates of the screen.
    fn content(window: HWND) -> RECT {
        let (mut size, mut corner) = (RECT::default(), POINT::default());
        unsafe {
            GetClientRect(window, &mut size).unwrap();
            assert!(ClientToScreen(window, &mut corner).as_bool());
        }
        RECT { left: corner.x, top: corner.y, right: corner.x + size.right, bottom: corner.y + size.bottom }
    }

    fn whole(window: HWND) -> RECT {
        let mut place = RECT::default();
        unsafe { GetWindowRect(window, &mut place) }.unwrap();
        place
    }

    /// A window at 100, 80 with a frame of Windows.
    fn framed() -> HWND {
        let (name, look) = (w!("window with a title bar"), WS_OVERLAPPEDWINDOW | WS_VISIBLE);
        let class = WNDCLASSW { lpfnWndProc: Some(note_commands), lpszClassName: name, ..Default::default() };
        unsafe {
            // The second test finds it there already.
            RegisterClassW(&class);
            CreateWindowExW(WINDOW_EX_STYLE::default(), name, name, look, 100, 80, 600, 400, None, None, None, None)
        }
        .unwrap()
    }

    /// The same with a bar of its own: a tab at the left and the three buttons at the right.
    fn window() -> HWND {
        let window = framed();
        let id = Window(window.0 as isize);
        take_title_bar(id);
        say_places(window);
        window
    }

    fn say_places(window: HWND) {
        let place = content(window);
        let area = |x: i32, width: i32| Area { x, y: 0, width, height: 46 };
        let width = place.right - place.left;
        let button = |number: i32| area(width - 46 * number, 46);
        let buttons = vec![(Button::Minimize, button(3)), (Button::Maximize, button(2)), (Button::Close, button(1))];
        let bar = TitleBar { area: area(0, width), taken: vec![area(40, 100)], buttons };
        set_title_bar(Window(window.0 as isize), bar);
    }

    fn at(x: i32, y: i32) -> LPARAM {
        LPARAM(((y as u32 & 0xffff) << 16 | x as u32 & 0xffff) as isize)
    }

    fn send(window: HWND, message: u32, word: u32, long: LPARAM) -> u32 {
        unsafe { SendMessageW(window, message, Some(WPARAM(word as usize)), Some(long)) }.0 as u32
    }

    /// What Windows hears about a place in the content.
    fn hit(window: HWND, x: i32, y: i32) -> u32 {
        let place = content(window);
        send(window, WM_NCHITTEST, 0, at(place.left + x, place.top + y))
    }

    fn commands() -> Vec<u32> {
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&message) };
        }
        COMMANDS.take()
    }

    #[test]
    fn the_content_begins_at_the_top_and_the_other_edges_stay() {
        let window = framed();
        let (outside, before) = (whole(window), content(window));
        assert!(before.top > outside.top + 20, "Windows draws a bar");
        take_title_bar(Window(window.0 as isize));
        assert_eq!((whole(window), content(window)), (outside, RECT { top: outside.top, ..before }));
        assert!(before.left > outside.left && before.right < outside.right && before.bottom < outside.bottom);
        // This is what `caption_height` takes off a size before it is asked for.
        assert_eq!(caption_height().round() as i32, before.top - outside.top);
    }

    #[test]
    fn windows_hears_what_is_under_the_mouse() {
        let window = window();
        let width = content(window).right - content(window).left;
        let names = [width - 130, width - 80, width - 1, 300, 60].map(|x| hit(window, x, 23));
        assert_eq!(names, [HTMINBUTTON, HTMAXBUTTON, HTCLOSE, HTCAPTION, HTCLIENT]);
        assert_eq!([hit(window, 300, 0), hit(window, 60, 2), hit(window, 300, 200)], [HTTOP, HTTOP, HTCLIENT]);
        let place = content(window);
        let bottom = place.bottom - place.top;
        assert_eq!([hit(window, -2, 100), hit(window, width + 1, 100)], [HTLEFT, HTRIGHT]);
        assert_eq!(hit(window, 300, bottom + 1), HTBOTTOM);
    }

    #[test]
    fn a_button_does_its_work_when_it_is_let_go_on_it() {
        let window = window();
        let click = |down: u32, up: u32| {
            send(window, WM_NCLBUTTONDOWN, down, at(0, 0));
            send(window, WM_NCMOUSEMOVE, up, at(0, 0));
            send(window, WM_NCLBUTTONUP, up, at(0, 0));
            commands()
        };
        assert_eq!(click(HTMINBUTTON, HTMINBUTTON), [SC_MINIMIZE]);
        assert_eq!(click(HTMAXBUTTON, HTMAXBUTTON), [SC_MAXIMIZE]);
        assert_eq!(click(HTCLOSE, HTCLOSE), [SC_CLOSE]);
        assert_eq!(click(HTCLOSE, HTMAXBUTTON), []);
        assert_eq!(click(HTCLOSE, HTCAPTION), []);
        // Back on the button after the mouse was elsewhere.
        send(window, WM_NCLBUTTONDOWN, HTCLOSE, at(0, 0));
        send(window, WM_MOUSEMOVE, 0, at(300, 200));
        send(window, WM_NCLBUTTONUP, HTCLOSE, at(0, 0));
        assert_eq!(commands(), []);
        // A double click is two presses and never the menu of the window.
        send(window, WM_NCLBUTTONDBLCLK, HTMAXBUTTON, at(0, 0));
        send(window, WM_NCLBUTTONUP, HTMAXBUTTON, at(0, 0));
        assert_eq!(commands(), [SC_MAXIMIZE]);
        let _ = unsafe { ShowWindow(window, SW_MAXIMIZE) };
        assert_eq!(click(HTMAXBUTTON, HTMAXBUTTON), [SC_RESTORE]);
    }

    #[test]
    fn a_maximized_window_fits_the_screen_and_goes_back() {
        let window = window();
        let before = (whole(window), content(window));
        let _ = unsafe { ShowWindow(window, SW_MAXIMIZE) };
        let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let found = unsafe { GetMonitorInfoW(MonitorFromRect(&whole(window), MONITOR_DEFAULTTONEAREST), &mut screen) };
        assert!(found.as_bool() && is_large(window));
        assert_eq!(content(window), screen.rcWork);
        // No edge changes the size, so the corner belongs to the button.
        say_places(window);
        let width = content(window).right - content(window).left;
        assert_eq!(
            [hit(window, 300, 0), hit(window, 60, 0), hit(window, width - 1, 0)],
            [HTCAPTION, HTCLIENT, HTCLOSE]
        );
        let _ = unsafe { ShowWindow(window, SW_RESTORE) };
        assert_eq!((whole(window), content(window)), before);
    }

    #[test]
    fn the_smallest_content_is_the_one_that_was_asked_for() {
        let window = window();
        set_smallest(Window(window.0 as isize), 480, 320);
        let same = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        unsafe { SetWindowPos(window, None, 0, 0, 200, 100, same) }.unwrap();
        let place = content(window);
        assert_eq!((place.right - place.left, place.bottom - place.top), (480, 320));
    }
}
