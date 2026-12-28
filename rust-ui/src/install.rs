//! Registers Slop Factory in Windows Start Menu and Installed apps, and handles uninstall.

use std::path::{Path, PathBuf};

#[cfg(windows)]
const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\SlopFactory";
#[cfg(windows)]
const APP_ID_KEY: &str = "Software\\Classes\\AppUserModelId\\SlopFactory";
#[cfg(windows)]
const DISPLAY_NAME: &str = "Slop Factory";
#[cfg(windows)]
const PUBLISHER: &str = "Slop Factory";
#[cfg(windows)]
const ABOUT_URL: &str = "https://github.com/salxz696969/slop-factory";

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn estimated_size_kb(bytes: u64) -> u32 {
    u32::try_from(bytes.div_ceil(1024)).unwrap_or(u32::MAX)
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn display_icon(exe: &Path) -> String {
    format!("{},0", exe.display())
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn uninstall_command(exe: &Path) -> String {
    format!("\"{}\" uninstall", exe.display())
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn shortcut_path(appdata: &Path) -> PathBuf {
    appdata.join("Microsoft").join("Windows").join("Start Menu").join("Programs").join("Slop Factory.lnk")
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn can_self_delete(exe: &Path) -> bool {
    exe.file_name().is_some_and(|name| name.eq_ignore_ascii_case("slop-factory.exe"))
}

/// Registers the app in Windows Installed apps and keeps its Start Menu shortcut up to date.
#[cfg(windows)]
pub fn register() {
    let Ok(exe) = std::env::current_exe() else { return };
    if let Err(problem) = register_at(&exe) {
        eprintln!("Could not register the app in Windows: {problem}");
    }
}

#[cfg(windows)]
fn register_at(exe: &Path) -> Result<(), String> {
    let user = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    let (key, _) = user.create_subkey(UNINSTALL_KEY).map_err(|error| error.to_string())?;
    let previous_icon: Option<String> = key.get_value("DisplayIcon").ok();
    let icon = display_icon(exe);
    let bytes = std::fs::metadata(exe).map_or(0, |meta| meta.len());

    let write = || -> std::io::Result<()> {
        key.set_value("DisplayName", &DISPLAY_NAME)?;
        key.set_value("DisplayVersion", &crate::update::RELEASE)?;
        key.set_value("Publisher", &PUBLISHER)?;
        key.set_value("DisplayIcon", &icon)?;
        if let Some(folder) = exe.parent() {
            key.set_value("InstallLocation", &folder.display().to_string())?;
        }
        key.set_value("UninstallString", &uninstall_command(exe))?;
        key.set_value("URLInfoAbout", &ABOUT_URL)?;
        if key.get_value::<String, _>("InstallDate").is_err() {
            let today = chrono::Local::now().format("%Y%m%d").to_string();
            key.set_value("InstallDate", &today)?;
        }
        key.set_value("EstimatedSize", &estimated_size_kb(bytes))?;
        key.set_value("NoModify", &1_u32)?;
        key.set_value("NoRepair", &1_u32)
    };
    write().map_err(|error| error.to_string())?;

    if let Some(appdata) = std::env::var_os("APPDATA") {
        let link = shortcut_path(Path::new(&appdata));
        if !link.is_file() || previous_icon.as_deref() != Some(icon.as_str()) {
            crate::webview::create_shortcut(&link, exe, DISPLAY_NAME)?;
        }
    }
    Ok(())
}

/// Removes the Windows registration, Start Menu shortcut and program files after confirmation.
#[cfg(windows)]
pub fn uninstall() -> std::process::ExitCode {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const PROMPT: &str = "Uninstall Slop Factory?\n\nThis removes the program and its Start Menu shortcut. \
        Your threads and data are kept.";
    if !crate::webview::confirm("Uninstall Slop Factory", PROMPT) {
        return std::process::ExitCode::SUCCESS;
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let _ = std::fs::remove_file(shortcut_path(Path::new(&appdata)));
    }
    let user = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    let _ = user.delete_subkey_all(UNINSTALL_KEY);
    let _ = user.delete_subkey_all(APP_ID_KEY);
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let folder = Path::new(&local).join("SlopFactory");
        let _ = std::fs::remove_file(folder.join("notification.png"));
        let _ = std::fs::remove_dir(&folder);
    }
    if let Ok(exe) = std::env::current_exe()
        && can_self_delete(&exe)
        && let Some(folder) = exe.parent()
    {
        let script = "ping 127.0.0.1 -n 3 >NUL & del /F /Q \"%SLOP_EXE%\" 2>NUL & \
            del /F /Q \"%SLOP_BEFORE%\" 2>NUL & rmdir /S /Q \"%SLOP_CLI%\" 2>NUL & \
            rmdir \"%SLOP_DIR%\" 2>NUL";
        let _ = std::process::Command::new("cmd.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .env("SLOP_EXE", &exe)
            .env("SLOP_BEFORE", folder.join("slop-factory-before.exe"))
            .env("SLOP_CLI", folder.join("cli"))
            .env("SLOP_DIR", folder)
            .args(["/C", script])
            .spawn();
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(not(windows))]
pub fn register() {}

#[cfg(not(windows))]
pub fn uninstall() -> std::process::ExitCode {
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_values_are_formatted_for_windows() {
        let exe = Path::new("install").join("slop-factory.exe");
        assert_eq!(display_icon(&exe), format!("{},0", exe.display()));
        assert_eq!(uninstall_command(&exe), format!("\"{}\" uninstall", exe.display()));
        assert_eq!(estimated_size_kb(0), 0);
        assert_eq!(estimated_size_kb(1), 1);
        assert_eq!(estimated_size_kb(47_195_648), 46_090);
        assert!(can_self_delete(&exe));
        assert!(!can_self_delete(&Path::new("install").join("other.exe")));
        let link = shortcut_path(Path::new("appdata"));
        assert!(link.ends_with(Path::new("Start Menu").join("Programs").join("Slop Factory.lnk")));
    }
}
