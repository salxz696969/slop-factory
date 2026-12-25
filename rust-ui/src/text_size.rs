//! The text size of Windows. Chrome and Electron draw everything as much larger as it says, not
//! only text, so this window does the same.

/// Under Settings, Accessibility, Text size: a number from 100 to 225. Missing means 100.
#[cfg(windows)]
fn percent() -> Option<u32> {
    let user = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    user.open_subkey("Software\\Microsoft\\Accessibility").ok()?.get_value("TextScaleFactor").ok()
}

#[cfg(not(windows))]
fn percent() -> Option<u32> {
    None
}

pub fn scale_of(percent: u32) -> f32 {
    percent.clamp(100, 225) as f32 / 100.0
}

pub fn scale() -> f32 {
    scale_of(percent().unwrap_or(100))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sizes_windows_offers_count() {
        assert_eq!([0, 100, 120, 225, 900].map(scale_of), [1.0, 1.0, 1.2, 2.25, 2.25]);
    }
}
