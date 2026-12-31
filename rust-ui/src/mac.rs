//! What a program on a Mac needs when it was opened from the Finder or the Dock and not from a terminal.

use std::os::unix::process::{CommandExt, parent_id};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// Says that the program already started again with the PATH of the person.
const DONE: &str = "SLOP_FACTORY_LOGIN_PATH";
const MARK: &str = "slop-factory-path:";
/// A shell that asks something at its start would never answer.
const LONGEST: Duration = Duration::from_secs(5);

/// macOS gives such a program a PATH without Homebrew, Node and what the person added, so agents would not find their
/// tools. The login shell knows it. The environment of a running program cannot be changed safely, so it starts anew.
pub fn take_login_path() {
    if parent_id() != 1 || std::env::var_os(DONE).is_some() {
        return;
    }
    let (Some(path), Ok(program)) = (login_path(), std::env::current_exe()) else { return };
    // This only comes back when it fails, and then the program goes on as it is.
    let error = Command::new(program).args(std::env::args_os().skip(1)).env("PATH", path).env(DONE, "1").exec();
    eprintln!("The PATH of the login shell could not be used: {error}");
}

fn login_path() -> Option<String> {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let mut child = Command::new(shell)
        .args(["-lic", &format!("printf '\\n{MARK}%s\\n' \"$PATH\"")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let output = child.stdout.take()?;
    let (send, answer) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(std::io::read_to_string(output));
    });
    let text = answer.recv_timeout(LONGEST);
    let _ = child.kill();
    let _ = child.wait();
    path_in(&text.ok()?.ok()?)
}

/// What a shell writes at its start stands around it.
fn path_in(text: &str) -> Option<String> {
    let path = text.lines().rev().find_map(|line| line.strip_prefix(MARK))?.trim();
    path.starts_with('/').then(|| path.to_owned())
}

/// The dialog of the system for a folder. Nothing when the person closes it.
pub fn choose_folder(start: &str) -> Option<std::path::PathBuf> {
    const ASK: &str = "on run {start}
        activate
        return POSIX path of (choose folder with prompt \"Open folder\" default location (POSIX file start))
    end run";
    let start = if std::path::Path::new(start).is_dir() { start.into() } else { std::env::home_dir()? };
    let asked = std::process::Command::new("/usr/bin/osascript").args(["-e", ASK]).arg(start).output().ok()?;
    let folder = String::from_utf8(asked.stdout).ok()?;
    let folder = folder.trim_end_matches('\n');
    let folder = if folder.len() > 1 { folder.trim_end_matches('/') } else { folder };
    (asked.status.success() && !folder.is_empty()).then(|| folder.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_path_is_found_between_other_words() {
        let text = format!("Welcome back\n\n{MARK}/opt/homebrew/bin:/usr/bin\nbye");
        assert_eq!(path_in(&text).as_deref(), Some("/opt/homebrew/bin:/usr/bin"));
        assert_eq!((path_in("Welcome"), path_in(&format!("{MARK}\n"))), (None, None));
    }
}
