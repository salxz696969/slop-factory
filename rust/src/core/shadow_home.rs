//! A Codex account with a sign-in of its own that shares everything else with another home: its
//! "shadow home" holds `auth.json`, and links to what is in the shared one. As `CodexHomeLayout.ts`.

use crate::paths::real;
use std::fs;
use std::io;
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
/// Codex may make these before the links are there.
const REPLACED: [&str; 3] = [
    "mcp-oauth-locks",
    "thread-writer-locks",
    ".sqlite-maintenance.lock",
];
const LOCAL: [&str; 4] = ["log", "memories", "tmp", ".DS_Store"];
/// Codex takes the plugins that came with it only from this place under its home.
const MARKETPLACE: &str = "openai-bundled";

fn is_private(name: &str) -> bool {
    let of_a_program = |rest: &str| !rest.is_empty() && !rest.contains('.');
    matches!(name, "auth.json" | "auth.lock" | "models_cache.json")
        || name
            .strip_prefix("models_cache.")
            .and_then(|rest| rest.strip_suffix(".json"))
            .is_some_and(of_a_program)
}

/// A linked database would get a second log beside the link. `CODEX_SQLITE_HOME` names the place.
fn is_database(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["", "-wal", "-shm", "-journal"]
        .iter()
        .any(|end| name.ends_with(&format!(".sqlite{end}")))
}

pub fn arguments(own: &Path) -> [String; 2] {
    let place = own
        .join(".tmp")
        .join("bundled-marketplaces")
        .join(MARKETPLACE);
    let place = serde_json::json!(place.to_string_lossy());
    [
        "-c".to_owned(),
        format!("marketplaces.{MARKETPLACE}.source={place}"),
    ]
}

/// Makes the home ready. It says why that cannot be done, because without it the program would use
/// the sign-in of another account.
pub fn prepare(shared: &Path, own: &Path) -> Result<(), String> {
    static ALONE: Mutex<()> = Mutex::new(());
    let _alone = ALONE.lock().unwrap_or_else(|held| held.into_inner());
    let failed = |what: &str, path: &Path, error: io::Error| {
        format!(
            "The shadow home of this Codex account could not be made ready: {what} {} failed: {error}",
            path.display()
        )
    };
    let make =
        |path: &Path| fs::create_dir_all(path).map_err(|error| failed("making", path, error));
    make(shared)?;
    make(own)?;
    if real(shared) == real(own) {
        return Err(format!(
            "Codex shadow home path '{}' must be different from the shared home path '{}'.",
            own.display(),
            shared.display()
        ));
    }
    for name in SHARED {
        make(&shared.join(name))?;
    }
    let names = |folder: &Path| -> Result<Vec<String>, String> {
        let entries = fs::read_dir(folder).map_err(|error| failed("reading", folder, error))?;
        let names = entries.flatten().map(|entry| entry.file_name());
        Ok(names.filter_map(|name| name.into_string().ok()).collect())
    };
    for name in names(own)? {
        let path = own.join(&name);
        if (name != "auth.json" && is_private(&name) || is_database(&name)) && is_link(&path) {
            unlink(&path).map_err(|error| failed("removing", &path, error))?;
        }
    }
    let mut all: Vec<String> = SHARED.map(str::to_owned).into();
    all.extend(names(shared)?.into_iter().filter(|name| {
        !is_private(name)
            && !is_database(name)
            && !LOCAL.contains(&name.as_str())
            && !SHARED.contains(&name.as_str())
    }));
    for name in all {
        let (target, link) = (shared.join(&name), own.join(&name));
        match share(&name, &target, &link) {
            // Without its developer mode Windows links no files, and Codex makes its own.
            Err(_) if cfg!(windows) && !SHARED.contains(&name.as_str()) => {}
            done => done?,
        }
    }
    let sign_in = own.join("auth.json");
    if is_link(&sign_in) {
        return Err(format!(
            "Codex shadow home private entry 'auth.json' at '{}' must be a real file, not a symlink.",
            sign_in.display()
        ));
    }
    Ok(())
}

fn share(name: &str, target: &Path, link: &Path) -> Result<(), String> {
    let failed = |error: io::Error| {
        format!(
            "Codex shadow home entry '{}' could not be linked: {error}",
            link.display()
        )
    };
    if is_link(link) {
        let leads = fs::read_link(link).map_err(failed)?;
        let beside = link.parent().unwrap_or(link).join(leads);
        if crate::paths::plain(beside) == target
            || (real(link).is_some() && real(link) == real(target))
        {
            return Ok(());
        }
        unlink(link).map_err(failed)?;
    } else if fs::symlink_metadata(link).is_ok() {
        if !REPLACED.contains(&name) {
            return Err(format!(
                "Cannot create Codex shadow home entry '{name}' because '{}' already exists and is not a symlink.",
                link.display()
            ));
        }
        if name == "thread-writer-locks" && has_locks(link).map_err(failed)? {
            // One that is left may still guard a conversation. A later start shares them.
            return Ok(());
        }
        let is_folder = link.is_dir();
        let remove = if is_folder {
            fs::remove_dir_all
        } else {
            fs::remove_file
        };
        remove(link).map_err(failed)?;
    }
    make_link(target, link).map_err(failed)
}

fn has_locks(folder: &Path) -> io::Result<bool> {
    if !folder.is_dir() {
        return Ok(false);
    }
    let mut names = fs::read_dir(folder)?
        .flatten()
        .map(|entry| entry.file_name());
    Ok(names.any(|name| {
        let name = name.to_string_lossy();
        name.ends_with(".lock") && name != ".coordination.lock"
    }))
}

fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|about| about.file_type().is_symlink())
}

/// Takes away only the link, never what it leads to.
fn unlink(link: &Path) -> io::Result<()> {
    // Windows removes a link to a folder like a folder, which works only for an empty one or a link.
    fs::remove_file(link).or_else(|error| {
        if cfg!(windows) {
            fs::remove_dir(link)
        } else {
            Err(error)
        }
    })
}

#[cfg(unix)]
fn make_link(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// Windows makes symbolic links only for administrators or in its developer mode, and junctions,
/// which lead to folders, for everyone.
#[cfg(windows)]
fn make_link(target: &Path, link: &Path) -> io::Result<()> {
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, link).or_else(|_| junction::create(target, link))
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

/// `path` without what could make two names of one folder.
pub fn whole(path: PathBuf) -> PathBuf {
    std::path::absolute(&path).unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_sign_in_and_shares_the_rest() {
        let folder = std::env::temp_dir().join(format!("slop-shadow-{}", crate::time::uuid()));
        let (shared, own) = (folder.join("codex"), folder.join("codex-2"));
        fs::create_dir_all(shared.join("sessions")).unwrap();
        // Wine says that it made a link and makes none.
        let link = folder.join("link");
        if make_link(&shared, &link).is_err() || !is_link(&link) {
            return fs::remove_dir_all(folder).unwrap();
        }
        for (name, text) in [
            ("sessions/a.jsonl", "talk"),
            ("auth.json", "first"),
            ("models_cache.json", "{}"),
            ("models_cache.cli.json", "{}"),
            ("state_5.sqlite", "db"),
            ("state_5.sqlite-wal", "db"),
        ] {
            fs::write(shared.join(name), text).unwrap();
        }
        #[cfg(unix)]
        fs::write(shared.join("config.toml"), "x = 1").unwrap();
        // Codex was there first, and its own sign-in stays.
        fs::create_dir_all(own.join("thread-writer-locks")).unwrap();
        fs::write(own.join("auth.json"), "second").unwrap();
        for _ in 0..2 {
            prepare(&shared, &own).unwrap();
            let read = |path: &str| fs::read_to_string(own.join(path)).ok();
            assert_eq!(read("sessions/a.jsonl").as_deref(), Some("talk"));
            assert_eq!(read("auth.json").as_deref(), Some("second"));
            #[cfg(unix)]
            assert_eq!(read("config.toml").as_deref(), Some("x = 1"));
            for private in [
                "models_cache.json",
                "models_cache.cli.json",
                "state_5.sqlite",
                "state_5.sqlite-wal",
            ] {
                assert!(!own.join(private).exists(), "{private}");
            }
            assert!(is_link(&own.join("thread-writer-locks")));
        }
        assert_eq!(
            fs::read_to_string(shared.join("auth.json")).unwrap(),
            "first"
        );
        // A lock that is held keeps its folder, and real files of a person are never replaced.
        unlink(&own.join("thread-writer-locks")).unwrap();
        fs::create_dir(own.join("thread-writer-locks")).unwrap();
        fs::write(own.join("thread-writer-locks/a.lock"), "").unwrap();
        prepare(&shared, &own).unwrap();
        assert!(!is_link(&own.join("thread-writer-locks")));
        unlink(&own.join("sessions")).unwrap();
        assert!(shared.join("sessions/a.jsonl").exists());
        fs::create_dir(own.join("sessions")).unwrap();
        let problem = prepare(&shared, &own).unwrap_err();
        assert!(problem.contains("already exists"), "{problem}");
        assert!(
            prepare(&shared, &shared)
                .unwrap_err()
                .contains("must be different")
        );
        #[cfg(unix)]
        {
            fs::remove_dir(own.join("sessions")).unwrap();
            fs::remove_file(own.join("auth.json")).unwrap();
            make_link(&shared.join("auth.json"), &own.join("auth.json")).unwrap();
            assert!(
                prepare(&shared, &own)
                    .unwrap_err()
                    .contains("must be a real file")
            );
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
