//! The data folder: which ones this server may write to, making a new one, copying one, and the
//! lock that keeps two servers out of the same folder.

use crate::db::{Failure, KNOWN_MIGRATION};
use crate::time;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

const SCHEMA: &str = include_str!("schema.sql");
/// Lists of blanks in `schema.sql` that start with a space or a tab. Those stand at the end of a
/// line there and get lost, and the original then finds no index for its own question.
const BLANKS: [(&str, &str); 2] = [
    ("'\n\r\u{b}\u{c}", "' \t\n\r\u{b}\u{c}"),
    ("'\n\u{b}\u{c}\r", "'\t\n\u{b}\u{c}\r"),
];
const OWNER: &str = "server-owner.sqlite";
/// Worktrees that a server is removing.
pub const REMOVALS: &str = "removals";
/// The database of an import that is not finished.
const HALF_COPY: &str = "statev2.sqlite.importing";
/// Files next to the database that belong to a running server, not to the data.
const NOT_COPIED: [&str; 12] = [
    "statev2.sqlite",
    "statev2.sqlite-wal",
    "statev2.sqlite-shm",
    OWNER,
    HALF_COPY,
    "server-runtime.json",
    "logs",
    REMOVALS,
    // A web app that is open holds these, and Windows then refuses to copy them.
    "server-browser",
    "server-owner.sqlite-journal",
    "dev-runner.sqlite",
    "dev-runner.sqlite-journal",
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
    let connection = Connection::open(data_dir.join(OWNER))?;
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

/// Makes the folder if needed. Threads, logs and pairing codes in it are only for this user.
pub fn make_private(data_dir: &Path) -> Result<(), Failure> {
    std::fs::create_dir_all(data_dir)?;
    #[cfg(unix)]
    if let Err(error) = std::fs::set_permissions(
        data_dir,
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    ) {
        eprintln!("The data folder could not be closed to other users: {error}");
    }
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
    if data_dir.join(HALF_COPY).exists() {
        return Err(format!(
            "The import into {} did not finish. Delete that folder and import again.",
            data_dir.display()
        )
        .into());
    }
    if !database.exists() {
        // Built under another name, so a start that is cut short leaves no half database.
        let building = data_dir.join("statev2.sqlite.new");
        let _ = std::fs::remove_file(&building);
        let connection = Connection::open(&building)?;
        connection.execute_batch("PRAGMA auto_vacuum = INCREMENTAL; PRAGMA foreign_keys = OFF;")?;
        connection.execute_batch(&with_blanks(SCHEMA))?;
        connection.close().map_err(|(_, error)| error)?;
        std::fs::rename(&building, &database)?;
    }
    put_blanks_back(&mut Connection::open(&database)?)
}

fn with_blanks(sql: &str) -> String {
    BLANKS.iter().fold(sql.to_owned(), |sql, (lost, whole)| {
        sql.replace(lost, whole)
    })
}

/// Mends a folder that an earlier version of this server made without those blanks.
fn put_blanks_back(connection: &mut Connection) -> Result<(), Failure> {
    let transaction = connection.transaction()?;
    let damaged: Vec<(String, String, String)> = transaction
        .prepare(
            "SELECT type, name, sql FROM sqlite_schema
             WHERE type IN ('index', 'trigger') AND (instr(sql, ?1) OR instr(sql, ?2))",
        )?
        .query_map(BLANKS.map(|(lost, _)| lost), |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<Result<_, _>>()?;
    for (kind, name, sql) in damaged {
        transaction.execute_batch(&format!("DROP {kind} \"{name}\"; {}", with_blanks(&sql)))?;
    }
    transaction.commit()?;
    Ok(())
}

/// Whether a folder holds nothing but the lock of an import that stopped before it began.
fn is_free(folder: &Path) -> Result<bool, Failure> {
    if !folder.exists() {
        return Ok(true);
    }
    for entry in std::fs::read_dir(folder)? {
        if !entry?.file_name().to_string_lossy().starts_with(OWNER) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Copies a data folder. The original is opened read-only and may be in use: SQLite's own backup
/// gives a copy of one moment. Threads that were working are cleaned up by the first start.
pub fn import(from: &Path, to: &Path) -> Result<(), Failure> {
    let to = copy_data(from, to, &[], move_my_laptop)?;
    println!("Copied to {}", to.display());
    Ok(())
}

/// The keys and passwords of this computer and what can be had again stay out of a backup.
pub const NOT_KEPT: [&str; 3] = ["secrets", "caches", "upstream"];

pub fn copy_for_backup(from: &Path, to: &Path) -> Result<(), Failure> {
    copy_data(from, to, &NOT_KEPT, |_, _, _| Ok(())).map(|_| ())
}

/// Whether a data folder that came from elsewhere is one this server can use.
pub fn check_copy(data_dir: &Path) -> Result<(), Failure> {
    let database = data_dir.join("statev2.sqlite");
    if !database.is_file() {
        return Err("This is not a backup of Slop Factory.".into());
    }
    let database = Connection::open_with_flags(&database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let version = version_of(&database)?;
    if version != KNOWN_MIGRATION {
        let age = if version > KNOWN_MIGRATION {
            "a newer"
        } else {
            "an older"
        };
        return Err(format!(
            "This backup is from {age} version of Slop Factory, which this one cannot read."
        )
        .into());
    }
    let healthy: String = database.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    if healthy != "ok" {
        return Err("The chats in this backup are damaged.".into());
    }
    Ok(())
}

fn version_of(database: &Connection) -> Result<i64, Failure> {
    let newest = "SELECT max(migration_id) FROM effect_sql_migrations";
    Ok(database.query_row(newest, [], |row| row.get(0))?)
}

fn copy_data(
    from: &Path,
    to: &Path,
    left_out: &[&str],
    last: impl Fn(&Connection, &Path, &Path) -> Result<(), Failure>,
) -> Result<PathBuf, Failure> {
    let from = crate::paths::plain(from.canonicalize()?);
    let to = check_allowed(to)?;
    if to.starts_with(&from) || from.starts_with(&to) {
        return Err("The new folder must be outside the one it is copied from.".into());
    }
    let not_empty = || format!("{} is not empty. Nothing was copied.", to.display());
    if !is_free(&to)? {
        return Err(not_empty().into());
    }
    let database = from.join("statev2.sqlite");
    if !database.is_file() {
        return Err(format!("{} holds no statev2.sqlite.", from.display()).into());
    }
    let source = Connection::open_with_flags(&database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    source.busy_timeout(Duration::from_secs(10))?;
    let version = version_of(&source)?;
    if version != KNOWN_MIGRATION {
        return Err(format!("That database is at version {version}, and this server knows version {KNOWN_MIGRATION}. Nothing was copied.").into());
    }
    make_private(&to)?;
    // Until all of it is there, no server starts in the new folder and nothing else copies to it.
    let _lock = lock(&to)?;
    if !is_free(&to)? {
        return Err(not_empty().into());
    }
    let half = to.join(HALF_COPY);
    let mut target = Connection::open(&half)?;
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
        if !NOT_COPIED
            .iter()
            .chain(left_out)
            .any(|skipped| name == *skipped)
        {
            copy(&entry.path(), &to.join(&name))?;
        }
    }
    // The other logs belong to the server that wrote them, but this is what terminals show.
    let terminals = Path::new("logs").join("terminals");
    if from.join(&terminals).is_dir() {
        copy(&from.join(&terminals), &to.join(&terminals))?;
    }
    last(&target, &from, &to)?;
    target.close().map_err(|(_, error)| error)?;
    std::fs::rename(&half, to.join("statev2.sqlite"))?;
    Ok(to)
}

/// Where the threads of "My laptop" worked before an import. They keep those folders.
const EARLIER_FOLDERS: &str = "earlier-scratch-folders";

const MADE_FOR_MY_LAPTOP: &str = "SELECT p.project_id, p.workspace_root FROM projection_projects p
     WHERE p.deleted_at IS NULL AND EXISTS (SELECT 1 FROM orchestration_events
       WHERE stream_id = p.project_id AND command_id = 'scratch-project:' || p.project_id)
     ORDER BY p.created_at DESC LIMIT 1";

pub fn earlier_folders(data_dir: &Path) -> Vec<PathBuf> {
    let text = std::fs::read_to_string(data_dir.join(EARLIER_FOLDERS)).unwrap_or_default();
    text.lines()
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .collect()
}

/// "My laptop" is the project in the folder `scratch` beside the data. The copy has a folder of
/// its own, so that the two servers do not write to one. A thread that has a folder keeps it.
fn move_my_laptop(target: &Connection, from: &Path, to: &Path) -> Result<(), Failure> {
    let (Some(old), Some(new)) = (from.parent(), to.parent()) else {
        return Ok(());
    };
    let old = old.join("scratch");
    let mut before = std::collections::BTreeSet::new();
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
            before.insert(root);
        }
    }
    let made: Option<String> = target
        .query_row(MADE_FOR_MY_LAPTOP, [], |row| row.get(1))
        .optional()?;
    // The folder may have been somewhere else before, but the project is always made like this.
    if let Some(root) = made.filter(|root| *root != new && before.is_empty()) {
        target.execute(
            "UPDATE projection_projects SET workspace_root = ?1 WHERE workspace_root = ?2",
            [&new, &root],
        )?;
        before.insert(root);
    }
    let before: Vec<String> = before.into_iter().collect();
    std::fs::write(to.join(EARLIER_FOLDERS), before.join("\n"))?;
    Ok(())
}

pub fn copy(from: &Path, to: &Path) -> Result<(), Failure> {
    let kind = std::fs::symlink_metadata(from)?.file_type();
    if kind.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else if kind.is_file() {
        std::fs::copy(from, to).map_err(|error| format!("{}: {error}", from.display()))?;
    }
    // Links are left out: the copy would still point into the original.
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_original_finds_its_index_in_a_folder_made_here() {
        let folder = std::env::temp_dir().join(time::uuid());
        std::fs::create_dir_all(&folder).unwrap();
        prepare(&folder).unwrap();
        let open = || Connection::open(folder.join("statev2.sqlite")).unwrap();
        // The condition of `deferredCommandMessage.ts`, which has to match to the letter.
        let blanks: String = (0..=0xffff_u32)
            .filter_map(char::from_u32)
            .filter(|letter| {
                (letter.is_whitespace() && *letter != '\u{85}') || *letter == '\u{feff}'
            })
            .collect::<String>()
            .replace("\t\n\u{b}\u{c}\r ", " \t\n\r\u{b}\u{c}");
        let question = format!(
            "SELECT payload_json FROM orchestration_v2_projection_messages
             INDEXED BY orchestration_v2_projection_messages_deferred_command_idx
             WHERE thread_id = 't' AND role = 'user' AND json_valid(payload_json)
               AND trim(json_extract(payload_json, '$.text'), '{blanks}') GLOB '/*'"
        );
        open().prepare(&question).unwrap();
        // The folder of an earlier version, which had lost the first two blanks.
        let index = "orchestration_v2_projection_messages_deferred_command_idx";
        let sql = |name: &str| -> String {
            open()
                .query_row(
                    "SELECT sql FROM sqlite_schema WHERE name = ?1",
                    [name],
                    |row| row.get(0),
                )
                .unwrap()
        };
        let whole = sql(index);
        let damaged = whole.replace(BLANKS[0].1, BLANKS[0].0);
        assert_ne!(whole, damaged);
        open()
            .execute_batch(&format!("DROP INDEX {index}; {damaged}"))
            .unwrap();
        assert!(open().prepare(&question).is_err());
        prepare(&folder).unwrap();
        assert_eq!(sql(index), whole);
        open().prepare(&question).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn my_laptop_moves_along_and_the_original_stays() {
        let base = std::env::temp_dir().join(time::uuid());
        std::fs::create_dir_all(base.join("elsewhere")).unwrap();
        let base = crate::paths::plain(base.canonicalize().unwrap());
        let (from, to) = (base.join("old/data"), base.join("new/data"));
        std::fs::create_dir_all(&from).unwrap();
        prepare(&from).unwrap();
        let elsewhere = base.join("elsewhere").to_string_lossy().into_owned();
        let source = Connection::open(from.join("statev2.sqlite")).unwrap();
        source
            .execute_batch(&format!(
                "INSERT INTO projection_projects (project_id, title, workspace_root, scripts_json, created_at, updated_at)
                   VALUES ('p', 'No project', '{elsewhere}', '[]', 'a', 'a'), ('q', 'other', '/q', '[]', 'b', 'b');
                 INSERT INTO orchestration_events (event_id, aggregate_kind, stream_id, stream_version, event_type,
                   occurred_at, command_id, actor_kind, payload_json, metadata_json)
                   VALUES ('e', 'project', 'p', 0, 'project.created', 'a', 'scratch-project:p', 'server', '{{}}', '{{}}');"
            ))
            .unwrap();
        for (file, text) in [
            ("logs/server.log", "l"),
            ("logs/terminals/terminal_dA.log", "$ "),
            ("server-browser/Cookies", "c"),
            ("server-owner.sqlite-journal", "j"),
        ] {
            std::fs::create_dir_all(from.join(file).parent().unwrap()).unwrap();
            std::fs::write(from.join(file), text).unwrap();
        }
        // A server that has the new folder keeps it.
        std::fs::create_dir_all(&to).unwrap();
        let held = lock(&to).unwrap();
        let error = import(&from, &to).unwrap_err().to_string();
        assert!(error.contains("already uses"), "{error}");
        drop(held);
        import(&from, &to).unwrap();
        let terminal = to.join("logs/terminals/terminal_dA.log");
        assert_eq!(std::fs::read_to_string(terminal).unwrap(), "$ ");
        assert!(!to.join("logs/server.log").exists() && !to.join(HALF_COPY).exists());
        assert!(!to.join("server-browser").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&to).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        let error = import(&from, &to).unwrap_err().to_string();
        assert!(error.contains("is not empty"), "{error}");
        let root = |data: &Path, id: &str| -> String {
            Connection::open(data.join("statev2.sqlite"))
                .unwrap()
                .query_row(
                    "SELECT workspace_root FROM projection_projects WHERE project_id = ?1",
                    [id],
                    |row| row.get(0),
                )
                .unwrap()
        };
        let scratch = base.join("new").join("scratch");
        assert_eq!(root(&to, "p"), scratch.to_string_lossy());
        assert!(scratch.is_dir());
        assert_eq!(
            (root(&to, "q").as_str(), root(&from, "p")),
            ("/q", elsewhere.clone())
        );
        assert_eq!(earlier_folders(&to), [PathBuf::from(elsewhere)]);
        // Nothing starts in a folder whose import was cut short.
        std::fs::write(to.join(HALF_COPY), "").unwrap();
        assert!(prepare(&to).is_err());
        drop(source);
        std::fs::remove_dir_all(base).unwrap();
    }
}
