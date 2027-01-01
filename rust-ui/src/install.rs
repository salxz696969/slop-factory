//! Puts Slop Factory in its place on Windows and Linux, tells the system about it, and takes it away again. A Mac needs
//! none of that: the app is a folder that is moved to the Applications.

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

/// The program where it is installed.
const PROGRAM: &str = if cfg!(windows) { "slop-factory.exe" } else { "slop-factory" };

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
    exe.file_name().is_some_and(|name| name.eq_ignore_ascii_case(PROGRAM))
}

/// Whether the program was started under a name such as `slop-factory-setup.exe`, also when a browser added a number.
pub fn is_setup(exe: &Path) -> bool {
    let name = exe.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    cfg!(not(target_os = "macos")) && name.starts_with("slop-factory-setup")
}

/// Where the program goes: into the folder for the programs of this person, which needs no administrator.
pub fn home() -> Option<PathBuf> {
    let folder = if cfg!(windows) {
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Programs").join("Slop Factory")
    } else {
        data_home()?.join("slop-factory")
    };
    Some(folder.join(PROGRAM))
}

/// The folder of Linux for what belongs to the programs of a person.
fn data_home() -> Option<PathBuf> {
    let named = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|folder| folder.is_absolute());
    named.or_else(|| Some(std::env::home_dir()?.join(".local").join("share")))
}

/// Copies the program that runs to its place and tells the system about it.
pub fn put(from: &Path, to: &Path) -> Result<(), String> {
    place_file(from, to)?;
    register_at(to)
}

/// One that is there already, and may run, gets out of the way under another name first.
fn place_file(from: &Path, to: &Path) -> Result<(), String> {
    let folder = to.parent().ok_or("The program has no folder.")?;
    let failed = |error: std::io::Error| format!("{} cannot be written: {error}", folder.display());
    std::fs::create_dir_all(folder).map_err(failed)?;
    let (fresh, before) = (folder.join(crate::update::NEXT), folder.join(crate::update::BEFORE));
    std::fs::copy(from, &fresh).map_err(failed)?;
    crate::update::let_run(&fresh).map_err(failed)?;
    if to.exists() {
        let _ = std::fs::remove_file(&before);
        std::fs::rename(to, &before).map_err(failed)?;
    }
    if let Err(error) = std::fs::rename(&fresh, to) {
        let _ = std::fs::rename(&before, to);
        return Err(failed(error));
    }
    Ok(())
}

/// Tells the system about the program, each time it starts, so that it is right after the program was moved.
pub fn register() {
    // One that is being worked on is no program of the person.
    if cfg!(debug_assertions) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    if let Err(problem) = register_at(&exe) {
        eprintln!("The system could not be told about the app: {problem}");
    }
}

/// Registers the app in Windows Installed apps and keeps its Start Menu shortcut up to date.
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
        key.set_value("QuietUninstallString", &format!("{} --quiet", uninstall_command(exe)))?;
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

/// Puts the app in the menu of the desktop, and `slop-factory` where a terminal finds it.
#[cfg(target_os = "linux")]
fn register_at(exe: &Path) -> Result<(), String> {
    let data = data_home().ok_or("No home folder was found.")?;
    let written = |path: PathBuf, content: &[u8]| {
        if std::fs::read(&path).is_ok_and(|known| known == content) {
            return Ok(());
        }
        std::fs::create_dir_all(path.parent().unwrap_or(&path))
            .and_then(|()| std::fs::write(&path, content))
            .map_err(|error| format!("{}: {error}", path.display()))
    };
    written(menu_icon(&data), ICON)?;
    written(menu_entry(&data), entry(exe).as_bytes())?;
    if let Some(link) = command_link().filter(|_| home().as_deref() == Some(exe))
        && std::fs::symlink_metadata(&link).is_err()
        && let Some(folder) = link.parent()
    {
        let _ = std::fs::create_dir_all(folder);
        let _ = std::os::unix::fs::symlink(exe, &link);
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn register_at(_: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "linux")]
const ICON: &[u8] = include_bytes!("../../assets/prod/slop-black-web-icon-512x512.png");

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn menu_entry(data: &Path) -> PathBuf {
    data.join("applications").join("slop-factory.desktop")
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn menu_icon(data: &Path) -> PathBuf {
    data.join("icons").join("hicolor").join("512x512").join("apps").join("slop-factory.png")
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn command_link() -> Option<PathBuf> {
    Some(std::env::home_dir()?.join(".local").join("bin").join("slop-factory"))
}

/// What the menu of a Linux desktop reads.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn entry(exe: &Path) -> String {
    // In quotes these four letters have a meaning there, and a backslash is read twice.
    let mut path = String::new();
    for letter in exe.display().to_string().chars() {
        match letter {
            '\\' => path.push_str("\\\\\\\\"),
            '"' | '`' | '$' => path.extend(['\\', '\\', letter]),
            '%' => path.push_str("%%"),
            _ => path.push(letter),
        }
    }
    format!(
        "[Desktop Entry]\nType=Application\nName=Slop Factory\nComment=Work with coding agents\n\
         Exec=\"{path}\"\nIcon=slop-factory\nTerminal=false\nCategories=Development;\n\
         StartupWMClass=slop-factory\nActions=uninstall;\n\n\
         [Desktop Action uninstall]\nName=Uninstall\nExec=\"{path}\" uninstall\n"
    )
}

/// Removes what `register_at` made, and the program itself. Threads and data stay.
#[cfg(windows)]
pub fn take_away() {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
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
            // A folder that a program works in cannot be removed.
            .current_dir(std::env::temp_dir())
            .env("SLOP_EXE", &exe)
            .env("SLOP_BEFORE", folder.join(crate::update::BEFORE))
            .env("SLOP_CLI", folder.join("cli"))
            .env("SLOP_DIR", folder)
            // `args` would write `\"` for each quote, which cmd takes as a part of the path.
            .raw_arg(format!("/D /S /C \"{script}\""))
            .spawn();
    }
}

/// Removes what `register_at` made, and the program itself where `put` placed it. Threads and data stay.
#[cfg(target_os = "linux")]
pub fn take_away() {
    if let Some(data) = data_home() {
        let _ = std::fs::remove_file(menu_entry(&data));
        let _ = std::fs::remove_file(menu_icon(&data));
    }
    let Some(program) = home() else { return };
    // The link may be one of the person to another program.
    if let Some(link) = command_link().filter(|link| std::fs::read_link(link).is_ok_and(|to| to == program)) {
        let _ = std::fs::remove_file(link);
    }
    if let Some(folder) = program.parent() {
        let _ = std::fs::remove_file(&program);
        let _ = std::fs::remove_file(folder.join(crate::update::BEFORE));
        let _ = std::fs::remove_dir_all(folder.join("cli"));
        let _ = std::fs::remove_dir(folder);
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn take_away() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_values_are_formatted_for_windows() {
        let exe = Path::new("install").join(PROGRAM);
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

    #[test]
    fn only_its_name_makes_it_an_installer() {
        let other = cfg!(not(target_os = "macos"));
        for name in ["slop-factory-setup.exe", "Slop-Factory-Setup (1).exe", "slop-factory-setup"] {
            assert_eq!(is_setup(&Path::new("downloads").join(name)), other);
        }
        assert!(!is_setup(&Path::new("slop-factory-setup").join(PROGRAM)));
    }

    #[test]
    fn a_menu_entry_keeps_odd_letters_of_the_path() {
        let text = entry(Path::new("/home/a b/50% $x/slop-factory"));
        assert!(text.contains("Exec=\"/home/a b/50%% \\\\$x/slop-factory\"\n"));
        assert!(text.contains("Exec=\"/home/a b/50%% \\\\$x/slop-factory\" uninstall\n"));
    }

    #[test]
    fn the_program_takes_the_place_of_an_older_one() {
        let folder = std::env::temp_dir().join(format!("slop-put-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("to")).unwrap();
        let (from, to) = (folder.join("setup"), folder.join("to").join(PROGRAM));
        for (new, before) in [("one", None), ("two", Some("one")), ("three", Some("two"))] {
            std::fs::write(&from, new).unwrap();
            // Only the files: the system of who runs this test is not told about it.
            place_file(&from, &to).unwrap();
            assert_eq!(std::fs::read_to_string(&to).unwrap(), new);
            let kept = std::fs::read_to_string(folder.join("to").join(crate::update::BEFORE)).ok();
            assert_eq!(kept.as_deref(), before);
        }
        assert!(!folder.join("to").join(crate::update::NEXT).exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
