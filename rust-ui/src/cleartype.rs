//! Whether text gets edges of three colors, as Chrome draws it when ClearType is on. `patched/` does the drawing.

use eframe::egui::epaint::lcd;

/// "ClearType Text Tuner" writes these. An order of blue, green and red is rare, and gets gray edges here.
#[cfg(windows)]
fn is_on() -> bool {
    let user = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    let Ok(desktop) = user.open_subkey("Control Panel\\Desktop") else { return false };
    let smooth: String = desktop.get_value("FontSmoothing").unwrap_or_default();
    let number = |name: &str| desktop.get_value::<u32, _>(name).ok();
    chosen(&smooth, number("FontSmoothingType"), number("FontSmoothingOrientation"))
}

#[cfg(any(windows, test))]
fn chosen(smooth: &str, kind: Option<u32>, order: Option<u32>) -> bool {
    smooth != "0" && !smooth.is_empty() && kind == Some(2) && order != Some(0)
}

/// Elsewhere only for a look at it.
#[cfg(not(windows))]
fn is_on() -> bool {
    std::env::var_os("SLOP_FACTORY_CLEARTYPE").is_some()
}

/// Called before the window opens, which takes it back when its graphics cannot do it.
pub fn follow_system() {
    lcd::switch(is_on());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_windows_has_switched_on_counts() {
        assert!(chosen("2", Some(2), Some(1)) && chosen("2", Some(2), None));
        assert!(!chosen("0", Some(2), Some(1)) && !chosen("", Some(2), Some(1)));
        assert!(!chosen("2", Some(1), Some(1)) && !chosen("2", None, None) && !chosen("2", Some(2), Some(0)));
    }
}
