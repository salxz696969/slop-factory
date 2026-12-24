//! Notices what the original server writes to the database, so open lists and threads follow it.

use crate::db::{Db, Failure};
use crate::thread::snapshot_sequence;
use rusqlite::{Connection, OptionalExtension};
use std::time::Duration;
use tokio::sync::watch;

/// The original gathers updates for 50 ms before it sends them; this looks as often.
const INTERVAL: Duration = Duration::from_millis(50);

pub fn event_log_id(connection: &Connection) -> rusqlite::Result<String> {
    let name: Option<String> = connection
        .query_row(
            "SELECT projection_name FROM orchestration_v2_projection_metadata
             WHERE projection_name LIKE 'event-log-run:%' ORDER BY updated_at DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(name
        .and_then(|name| name.split_once(':').map(|(_, id)| id.to_owned()))
        .unwrap_or_default())
}

/// The newest sequence, followed on a thread of its own. It rests while nobody listens, and each
/// look reads one number that SQLite keeps in memory unless someone wrote.
pub fn follow(db: &Db) -> Result<watch::Receiver<i64>, Failure> {
    let connection = db.connect()?;
    let (sender, receiver) = watch::channel(snapshot_sequence(&connection)?);
    std::thread::Builder::new()
        .name("live".into())
        .spawn(move || {
            let mut version = 0;
            // This server holds one receiver itself, to hand out copies.
            while !sender.is_closed() {
                std::thread::sleep(if sender.receiver_count() > 1 {
                    INTERVAL
                } else {
                    INTERVAL * 10
                });
                let current = connection
                    .query_row("PRAGMA data_version", [], |row| row.get::<_, i64>(0))
                    .unwrap_or(version);
                if current == version {
                    continue;
                }
                version = current;
                if let Ok(sequence) = snapshot_sequence(&connection) {
                    sender.send_if_modified(|last| std::mem::replace(last, sequence) != sequence);
                }
            }
        })?;
    Ok(receiver)
}
