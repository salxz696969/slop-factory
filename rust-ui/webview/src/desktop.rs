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

#[cfg(not(windows))]
pub fn animations() -> bool {
    true
}
