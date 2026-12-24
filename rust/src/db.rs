//! Read-only access to the TypeScript server's SQLite database.

use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Semaphore;

/// The newest migration these queries were written against.
pub const KNOWN_MIGRATION: i64 = 179;

pub type Failure = Box<dyn std::error::Error + Send + Sync>;

#[derive(Clone)]
pub struct Db {
    path: Arc<PathBuf>,
    idle: Arc<Mutex<Vec<Connection>>>,
    /// Reads at one time. More would only wait for a processor, and each needs a connection,
    /// which is slow to open because SQLite then reads the whole schema.
    turns: Arc<Semaphore>,
}

impl Db {
    pub fn open(data_dir: &Path) -> Result<Self, Failure> {
        let db = Db {
            path: Arc::new(data_dir.join("statev2.sqlite")),
            idle: Arc::default(),
            turns: Arc::new(Semaphore::new(
                std::thread::available_parallelism().map_or(4, |cpus| cpus.get().clamp(2, 8)),
            )),
        };
        let migration: i64 = db.connect()?.query_row(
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
        Ok(db)
    }

    /// Nothing here can write: SQLite refuses it twice, by how the file is opened and by `query_only`.
    pub fn connect(&self) -> Result<Connection, Failure> {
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
}
