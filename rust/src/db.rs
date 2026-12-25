//! The SQLite database that the TypeScript server also uses: many readers and one writer.

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{Semaphore, watch};

/// The newest migration these queries were written against.
pub const KNOWN_MIGRATION: i64 = 179;

pub type Failure = Box<dyn std::error::Error + Send + Sync>;

/// What may be printed about a failure. JSON that does not fit its type names the value it found,
/// which can be something that was typed.
pub fn reason(error: &Failure) -> String {
    match error.downcast_ref::<serde_json::Error>() {
        Some(error) if error.is_data() => "a value does not have the expected form".to_owned(),
        _ => error.to_string(),
    }
}

#[derive(Clone)]
pub struct Db {
    path: Arc<PathBuf>,
    idle: Arc<Mutex<Vec<Connection>>>,
    /// Reads at one time. More would only wait for a processor, and each needs a connection,
    /// which is slow to open because SQLite then reads the whole schema.
    turns: Arc<Semaphore>,
    writer: Arc<Mutex<Connection>>,
    /// The newest event. Whoever shows a list or a thread waits for it to move.
    newest: Arc<watch::Sender<i64>>,
}

impl Db {
    pub fn open(data_dir: &Path) -> Result<Self, Failure> {
        let path = data_dir.join("statev2.sqlite");
        let writer = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let migration: i64 = writer.query_row(
            "SELECT max(migration_id) FROM effect_sql_migrations",
            [],
            |row| row.get(0),
        )?;
        if migration != KNOWN_MIGRATION {
            return Err(format!(
                "This database is at version {migration}, and this server knows version {KNOWN_MIGRATION}."
            )
            .into());
        }
        // The same choices as `persistence/Sqlite.ts`.
        writer.busy_timeout(Duration::from_secs(5))?;
        writer.pragma_update(None, "journal_mode", "WAL")?;
        writer.pragma_update(None, "foreign_keys", true)?;
        writer.pragma_update(None, "synchronous", "NORMAL")?;
        writer.pragma_update(None, "temp_store", "MEMORY")?;
        writer.pragma_update(None, "journal_size_limit", 64_i64 << 20)?;
        writer.set_prepared_statement_cache_capacity(128);
        let newest = crate::thread::snapshot_sequence(&writer)?;
        Ok(Db {
            path: Arc::new(path),
            idle: Arc::default(),
            turns: Arc::new(Semaphore::new(
                std::thread::available_parallelism().map_or(4, |cpus| cpus.get().clamp(2, 8)),
            )),
            writer: Arc::new(Mutex::new(writer)),
            newest: Arc::new(watch::Sender::new(newest)),
        })
    }

    /// Nothing here can write: SQLite refuses it twice, by how the file is opened and by `query_only`.
    fn connect(&self) -> Result<Connection, Failure> {
        let connection = Connection::open_with_flags(
            self.path.as_path(),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.pragma_update(None, "query_only", true)?;
        // The operating system's own copy of the file, shared by all connections.
        connection.pragma_update(None, "mmap_size", 1_i64 << 30)?;
        connection.set_prepared_statement_cache_capacity(64);
        Ok(connection)
    }

    /// Runs `work` in one read transaction, so everything it reads is from the same moment.
    pub async fn read<T, F>(&self, work: F) -> Result<T, Failure>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, Failure> + Send + 'static,
    {
        let db = self.clone();
        let turn = self.turns.clone().acquire_owned().await?;
        tokio::task::spawn_blocking(move || {
            let reused = db.idle.lock().map_err(|_| "poisoned pool")?.pop();
            let mut connection = match reused {
                Some(connection) => connection,
                None => db.connect()?,
            };
            let result = {
                let transaction = connection.transaction()?;
                work(&transaction)
            };
            db.idle
                .lock()
                .map_err(|_| "poisoned pool")?
                .push(connection);
            drop(turn);
            result
        })
        .await?
    }

    /// Runs `work` in one write transaction. All of it is stored, or on an error none of it.
    /// Keep files, programs and the network out of `work`: every other write waits for it.
    /// Dropping the future does not stop a write that has started.
    pub async fn write<T, F>(&self, work: F) -> Result<T, Failure>
    where
        T: Send + 'static,
        F: FnOnce(&Transaction) -> Result<T, Failure> + Send + 'static,
    {
        let db = self.clone();
        tokio::task::spawn_blocking(move || {
            // A panic in `work` rolled its transaction back, so the connection is still good.
            let mut writer = db.writer.lock().unwrap_or_else(|held| held.into_inner());
            let transaction = writer.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let result = work(&transaction)?;
            let newest = crate::thread::snapshot_sequence(&transaction)?;
            transaction.commit()?;
            // Told while the writer is still held, so the number never goes back.
            db.newest
                .send_if_modified(|last| std::mem::replace(last, newest) != newest);
            Ok(result)
        })
        .await?
    }

    /// The newest event's sequence, and a way to wait for the next one.
    pub fn events(&self) -> watch::Receiver<i64> {
        self.newest.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_never_repeats_what_was_sent() {
        let wrong = serde_json::from_str::<u16>(r#""typed text""#).unwrap_err();
        assert!(wrong.to_string().contains("typed text"));
        assert!(!reason(&wrong.into()).contains("typed text"));
        assert_eq!(reason(&"no such file".into()), "no such file");
    }
}
