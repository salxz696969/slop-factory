//! What the person chose in the settings of Windows about how things look.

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

#[cfg(not(windows))]
pub fn animations() -> bool {
    true
}
