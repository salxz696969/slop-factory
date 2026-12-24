//! The data folder: which ones this server may write to, making a new one, copying one, and the
//! lock that keeps two servers out of the same folder.

use crate::db::{Failure, KNOWN_MIGRATION};
use crate::time;
use rusqlite::{Connection, OpenFlags};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

const SCHEMA: &str = include_str!("schema.sql");
/// Files next to the database that belong to a running server, not to the data.
const NOT_COPIED: [&str; 6] = [
    "statev2.sqlite",
    "statev2.sqlite-wal",
    "statev2.sqlite-shm",
    "server-owner.sqlite",
    "server-runtime.json",
    "logs",
];

/// The folder as the system writes it, also when its last parts do not exist yet.
fn real(path: &Path) -> Result<PathBuf, Failure> {
    let absolute = std::path::absolute(path)?;
    let mut missing = Vec::new();
    let mut known = absolute.as_path();
    loop {
        if let Ok(found) = known.canonicalize() {
            // Agents and shells start in folders below this one, and they do not take `\\?\`.
            let found = crate::paths::plain(found);
            return Ok(missing
                .iter()
                .rev()
                .fold(found, |path, part| path.join(part)));
        }
        match (known.parent(), known.components().next_back()) {
            (Some(parent), Some(Component::Normal(name))) => {
                missing.push(name.to_owned());
                known = parent;
            }
            _ => return Err("The data folder's drive or path does not exist.".into()),
        }
    }
}

/// The owner's own data lives in `.t3`. This trial never writes there, whatever it is asked.
pub fn check_allowed(data_dir: &Path) -> Result<PathBuf, Failure> {
    let real = real(data_dir)?;
    for path in [real.as_path(), std::path::absolute(data_dir)?.as_path()] {
        let kept = path
            .components()
            .any(|part| part.as_os_str().eq_ignore_ascii_case(".t3"));
        if kept {
            return Err("This trial server never writes to a folder named .t3 or inside one. Copy it first: slop-factory-server import <that folder> <new folder>".into());
        }
    }
    Ok(real)
}

/// Holds the folder for this server. The operating system lets go of it when the server ends,
/// however it ends. It is the same lock as in `serverOwnership.ts`, so both servers respect it.
pub struct Lock(#[allow(dead_code, reason = "holds the lock while it is open")] Connection);

pub fn lock(data_dir: &Path) -> Result<Lock, Failure> {
    let connection = Connection::open(data_dir.join("server-owner.sqlite"))?;
    connection.busy_timeout(Duration::from_millis(250))?;
    connection.execute_batch("BEGIN EXCLUSIVE").map_err(|error| {
        if error.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) {
            Failure::from(format!(
                "A Slop Factory server already uses {}. Stop that server or choose another folder. No server was stopped.",
                data_dir.display()
            ))
        } else {
            error.into()
        }
    })?;
    Ok(Lock(connection))
}

/// A new file that only this user can read.
pub fn write_new(path: &Path, content: &[u8]) -> Result<(), Failure> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(content)?;
    Ok(())
}

/// Makes what is missing in a folder: an empty database, the signing key and the server's id.
pub fn prepare(data_dir: &Path) -> Result<(), Failure> {
    let secrets = data_dir.join("secrets");
    std::fs::create_dir_all(&secrets)?;
    #[cfg(unix)]
    std::fs::set_permissions(
        &secrets,
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )?;
    let key = secrets.join("server-signing-key.bin");
    if !key.exists() {
        write_new(&key, &time::random::<32>())?;
    }
    let id = data_dir.join("environment-id");
    if !id.exists() {
        write_new(&id, format!("{}\n", time::uuid()).as_bytes())?;
    }
    let database = data_dir.join("statev2.sqlite");
    if !database.exists() {
        // Built under another name, so a start that is cut short leaves no half database.
        let building = data_dir.join("statev2.sqlite.new");
        let _ = std::fs::remove_file(&building);
        let connection = Connection::open(&building)?;
        connection.execute_batch("PRAGMA auto_vacuum = INCREMENTAL; PRAGMA foreign_keys = OFF;")?;
        connection.execute_batch(SCHEMA)?;
        connection.close().map_err(|(_, error)| error)?;
        std::fs::rename(&building, &database)?;
    }
    Ok(())
}

/// Copies a data folder. The original is opened read-only and may be in use: SQLite's own backup
/// gives a copy of one moment. Threads that were working are cleaned up by the first start.
pub fn import(from: &Path, to: &Path) -> Result<(), Failure> {
    let from = crate::paths::plain(from.canonicalize()?);
    let to = check_allowed(to)?;
    if to.starts_with(&from) || from.starts_with(&to) {
        return Err("The new folder must be outside the one it is copied from.".into());
    }
    if to.exists() && std::fs::read_dir(&to)?.next().is_some() {
        return Err(format!("{} is not empty. Nothing was copied.", to.display()).into());
    }
    let database = from.join("statev2.sqlite");
    if !database.is_file() {
        return Err(format!("{} holds no statev2.sqlite.", from.display()).into());
    }
    let source = Connection::open_with_flags(&database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    source.busy_timeout(Duration::from_secs(10))?;
    let version: i64 = source.query_row(
        "SELECT max(migration_id) FROM effect_sql_migrations",
        [],
        |row| row.get(0),
    )?;
    if version != KNOWN_MIGRATION {
        return Err(format!("That database is at version {version}, and this server knows version {KNOWN_MIGRATION}. Nothing was copied.").into());
    }
    std::fs::create_dir_all(&to)?;
    let mut target = Connection::open(to.join("statev2.sqlite"))?;
    // Read as one transaction, so a server that writes meanwhile cannot make the copy start over.
    source.execute_batch("BEGIN")?;
    source.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))?;
    rusqlite::backup::Backup::new(&source, &mut target)?.run_to_completion(
        4096,
        Duration::ZERO,
        None,
    )?;
    source.execute_batch("COMMIT")?;
    let healthy: String = target.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    if healthy != "ok" {
        return Err("The copy of the database is damaged, so do not use it.".into());
    }
    for entry in std::fs::read_dir(&from)? {
        let entry = entry?;
        let name = entry.file_name();
        if !NOT_COPIED.iter().any(|skipped| name == *skipped) {
            copy(&entry.path(), &to.join(&name))?;
        }
    }
    move_my_laptop(&target, &from, &to)?;
    println!("Copied to {}", to.display());
    Ok(())
}

/// "My laptop" is the project in the folder `scratch` beside the data. The copy has a folder of
/// its own, so that the two servers do not write to one. A thread that has a folder keeps it.
fn move_my_laptop(target: &Connection, from: &Path, to: &Path) -> Result<(), Failure> {
    let (Some(old), Some(new)) = (from.parent(), to.parent()) else {
        return Ok(());
    };
    let old = old.join("scratch");
    let new = new.join("scratch");
    // The app takes the folder of a project for granted.
    std::fs::create_dir_all(&new)?;
    let new = new.to_string_lossy().into_owned();
    let roots = target
        .prepare("SELECT DISTINCT workspace_root FROM projection_projects")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    for root in roots {
        if crate::paths::real(Path::new(&root)).is_some_and(|root| root == old) {
            target.execute(
                "UPDATE projection_projects SET workspace_root = ?1 WHERE workspace_root = ?2",
                [&new, &root],
            )?;
        }
    }
    Ok(())
}

fn copy(from: &Path, to: &Path) -> Result<(), Failure> {
    let kind = std::fs::symlink_metadata(from)?.file_type();
    if kind.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else if kind.is_file() {
        std::fs::copy(from, to)?;
    }
    // Links are left out: the copy would still point into the original.
    Ok(())
}
