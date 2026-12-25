//! The own folder of an added Codex account ("shadow home"). It holds only the sign-in. All else is
//! a link into the folder that the accounts share, so threads, skills and settings stay the same.
//! As `CodexHomeLayout.ts`.

use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const SHARED: [&str; 11] = [
    "sessions",
    "archived_sessions",
    "sqlite",
    "shell_snapshots",
    "worktrees",
    "skills",
    "plugins",
    "cache",
    "logs",
    "mcp-oauth-locks",
    "thread-writer-locks",
];
/// Codex can make these before the links are there. They guard what is shared.
const REPLACED: [&str; 3] = [
    "mcp-oauth-locks",
    "thread-writer-locks",
    ".sqlite-maintenance.lock",
];
const LOCAL: [&str; 4] = ["log", "memories", "tmp", ".DS_Store"];

/// What belongs to one account and is never a link.
fn is_private(name: &str) -> bool {
    let kind = name
        .strip_prefix("models_cache.")
        .and_then(|rest| rest.strip_suffix(".json"));
    matches!(name, "auth.json" | "auth.lock" | "models_cache.json")
        || kind.is_some_and(|kind| !kind.is_empty() && !kind.contains('.'))
}

/// A linked database would get a second log beside it, and two programs would destroy it. Codex
/// opens the shared ones through `CODEX_SQLITE_HOME`.
fn is_database(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["", "-wal", "-shm", "-journal"]
        .iter()
        .any(|end| name.ends_with(&format!(".sqlite{end}")))
}

fn is_link(path: &Path) -> Result<Option<bool>> {
    match path.symlink_metadata() {
        Ok(found) => Ok(Some(found.is_symlink())),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn remove_link(link: &Path) -> Result<()> {
    // Windows removes a link to a folder as a folder.
    std::fs::remove_file(link).or_else(|error| {
        if cfg!(windows) {
            std::fs::remove_dir(link)
        } else {
            Err(error)
        }
    })
}

#[cfg(unix)]
fn make_link(target: &Path, link: &Path) -> Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// Windows allows links only in its developer mode, but a junction to a folder always.
#[cfg(windows)]
fn make_link(target: &Path, link: &Path) -> Result<()> {
    use std::os::windows::fs::{symlink_dir, symlink_file};
    if target.is_dir() {
        symlink_dir(target, link).or_else(|_| junction::create(target, link))
    } else {
        symlink_file(target, link)
    }
}

fn leads_to(link: &Path, target: &Path) -> bool {
    let Ok(found) = link.read_link() else {
        return false;
    };
    // Windows writes a junction with this in front.
    let plain = |path: &Path| match path.to_str().and_then(|path| path.strip_prefix(r"\\?\")) {
        Some(rest) if cfg!(windows) => PathBuf::from(rest),
        _ => path.to_owned(),
    };
    plain(&found) == plain(target)
}

fn share(name: &str, shared: &Path, own: &Path) -> Result<()> {
    let (target, link) = (shared.join(name), own.join(name));
    match is_link(&link)? {
        None => {}
        Some(true) if leads_to(&link, &target) => return Ok(()),
        Some(true) => remove_link(&link)?,
        Some(false) if REPLACED.contains(&name) => {
            if link.is_dir() {
                // Codex deletes the lock of a thread when it is done. One that is there may still
                // guard a thread, so this folder waits for a later start.
                let held = std::fs::read_dir(&link)?.flatten().any(|entry| {
                    let name = entry.file_name();
                    let name = name.to_string_lossy();
                    name.ends_with(".lock") && name != ".coordination.lock"
                });
                if name == "thread-writer-locks" && held {
                    return Ok(());
                }
                std::fs::remove_dir_all(&link)?;
            } else {
                std::fs::remove_file(&link)?;
            }
        }
        Some(false) => {
            return Err(Error::new(
                ErrorKind::AlreadyExists,
                format!("{} is there already and is not a link", link.display()),
            ));
        }
    }
    make_link(&target, &link)
}

/// Makes the folder of an account, or brings its links up to date.
pub fn prepare(shared: &Path, own: &Path) -> Result<()> {
    // Two programs of one account often start together.
    static ALONE: Mutex<()> = Mutex::new(());
    let _alone = ALONE.lock().unwrap_or_else(|held| held.into_inner());

    std::fs::create_dir_all(own)?;
    for name in SHARED {
        std::fs::create_dir_all(shared.join(name))?;
    }
    let is_same = match (shared.canonicalize(), own.canonicalize()) {
        (Ok(shared), Ok(own)) => shared == own,
        _ => shared == own,
    };
    if is_same {
        return Err(Error::other(
            "its own folder must not be the folder that the accounts share",
        ));
    }
    for entry in std::fs::read_dir(own)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !(is_private(&name) || is_database(&name)) || is_link(&entry.path())? != Some(true) {
            continue;
        }
        // Signing in would write through this link into the other account.
        if name == "auth.json" {
            return Err(Error::other(format!(
                "{} must be a file of its own, not a link",
                entry.path().display()
            )));
        }
        remove_link(&entry.path())?;
    }
    let mut names: Vec<String> = SHARED.map(str::to_owned).to_vec();
    for entry in std::fs::read_dir(shared)? {
        let Ok(name) = entry?.file_name().into_string() else {
            continue;
        };
        let is_known = SHARED.contains(&name.as_str()) || LOCAL.contains(&name.as_str());
        if !is_known && !is_private(&name) && !is_database(&name) {
            names.push(name);
        }
    }
    for name in names {
        let done = share(&name, shared, own);
        // Without its developer mode Windows links no files, and Codex then makes its own copy.
        if !(cfg!(windows) && !SHARED.contains(&name.as_str())) {
            done?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn an_account_shares_all_but_its_sign_in() {
        let folder = std::env::temp_dir().join(format!("slop-home-{}", crate::time::uuid()));
        let (shared, own) = (folder.join("shared"), folder.join("own"));
        fs::create_dir_all(&shared).unwrap();
        fs::create_dir_all(own.join("thread-writer-locks")).unwrap();
        for name in [
            "auth.json",
            "models_cache.json",
            "models_cache.x.json",
            "state.SQLITE-wal",
            "log",
        ] {
            fs::write(shared.join(name), "first").unwrap();
        }
        fs::write(shared.join("config.toml"), "a = 1").unwrap();
        fs::write(own.join("auth.json"), "second").unwrap();
        fs::write(own.join("thread-writer-locks/a.lock"), "").unwrap();

        prepare(&shared, &own).unwrap();
        let read = |path: PathBuf| fs::read_to_string(path).unwrap();
        assert_eq!(read(own.join("auth.json")), "second");
        assert_eq!(read(shared.join("auth.json")), "first");
        for name in [
            "models_cache.json",
            "models_cache.x.json",
            "state.SQLITE-wal",
            "log",
        ] {
            assert!(!own.join(name).exists(), "{name}");
        }
        fs::write(own.join("sessions/a"), "a thread").unwrap();
        assert_eq!(read(shared.join("sessions/a")), "a thread");
        // A lock that somebody holds stays until it is gone.
        assert!(own.join("thread-writer-locks/a.lock").exists());
        assert_eq!(
            is_link(&own.join("thread-writer-locks")).unwrap(),
            Some(false)
        );
        fs::remove_file(own.join("thread-writer-locks/a.lock")).unwrap();
        prepare(&shared, &own).unwrap();
        assert_eq!(
            is_link(&own.join("thread-writer-locks")).unwrap(),
            Some(true)
        );

        #[cfg(unix)]
        {
            assert_eq!(read(own.join("config.toml")), "a = 1");
            // Links of an earlier place, and one that would hand over the sign-in.
            let link = std::os::unix::fs::symlink;
            fs::remove_file(own.join("skills")).unwrap();
            link(folder.join("elsewhere"), own.join("skills")).unwrap();
            link(shared.join("state.SQLITE-wal"), own.join("state.sqlite")).unwrap();
            prepare(&shared, &own).unwrap();
            assert_eq!(
                own.join("skills").read_link().unwrap(),
                shared.join("skills")
            );
            assert_eq!(is_link(&own.join("state.sqlite")).unwrap(), None);
            fs::remove_file(own.join("auth.json")).unwrap();
            link(shared.join("auth.json"), own.join("auth.json")).unwrap();
            assert!(prepare(&shared, &own).is_err());
        }
        assert!(prepare(&shared, &shared).is_err());
        assert_eq!(read(shared.join("auth.json")), "first");
        fs::remove_dir_all(folder).unwrap();
    }
}
