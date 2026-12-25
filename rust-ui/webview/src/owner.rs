//! The window that a dialog of Windows belongs to. Windows keeps the dialog in front of it, and the window takes no
//! clicks or keys until the dialog is answered.

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
};
use std::num::NonZeroIsize;
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;

/// Can go to the thread that shows the dialog.
pub struct Owner(NonZeroIsize);

/// The window of the app the person works in. To be asked on the thread of the windows, before the dialog is there.
pub fn owner() -> Option<Owner> {
    // SAFETY: this only looks something up.
    let window = unsafe { GetActiveWindow() };
    NonZeroIsize::new(window.0 as isize).map(Owner)
}

impl HasWindowHandle for Owner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let window = RawWindowHandle::Win32(Win32WindowHandle::new(self.0));
        // SAFETY: a handle is only a number to Windows. When its window is gone, the dialog fails and nothing is chosen.
        Ok(unsafe { WindowHandle::borrow_raw(window) })
    }
}

impl HasDisplayHandle for Owner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}
