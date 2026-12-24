//! Reads `settings.json`. The file holds only what differs from the defaults, and it can hold
//! secrets, so nothing here may be sent to a client as it is.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use tokio::sync::watch;

#[derive(Clone)]
pub struct Settings {
    path: Arc<PathBuf>,
    /// When the file was last changed, so an unchanged one is not read again.
    seen: Arc<Mutex<Option<(SystemTime, u64)>>>,
    current: Arc<watch::Sender<Arc<Value>>>,
}

impl Settings {
    pub fn open(data_dir: &Path) -> Self {
        let settings = Settings {
            path: Arc::new(data_dir.join("settings.json")),
            seen: Arc::default(),
            current: Arc::new(watch::Sender::new(Arc::new(serde_json::json!({})))),
        };
        settings.get();
        settings
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The settings as they are in the file now. An unreadable file keeps the last good ones.
    pub fn get(&self) -> Arc<Value> {
        let stamp = std::fs::metadata(self.path.as_path())
            .and_then(|file| Ok((file.modified()?, file.len())))
            .ok();
        if let Ok(mut seen) = self.seen.lock()
            && *seen != stamp
        {
            let read = std::fs::read(self.path.as_path())
                .ok()
                .and_then(|text| serde_json::from_slice::<Value>(&text).ok())
                .filter(Value::is_object);
            if let Some(value) = read {
                *seen = stamp;
                self.current.send_if_modified(|last| {
                    let changed = **last != value;
                    if changed {
                        *last = Arc::new(value);
                    }
                    changed
                });
            }
        }
        self.current.borrow().clone()
    }

    /// Changes as this server notices them, which is when something calls `get`.
    pub fn changes(&self) -> watch::Receiver<Arc<Value>> {
        self.current.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_file_and_survives_a_broken_one() {
        let folder = std::env::temp_dir().join(crate::time::uuid());
        std::fs::create_dir(&folder).unwrap();
        let settings = Settings::open(&folder);
        let mut changes = settings.changes();
        assert_eq!(*settings.get(), serde_json::json!({}));
        std::fs::write(settings.path(), r#"{"a":1}"#).unwrap();
        assert_eq!(settings.get()["a"], 1);
        assert!(changes.has_changed().unwrap());
        changes.borrow_and_update();
        std::fs::write(settings.path(), r#"{"a":"#).unwrap();
        assert_eq!(settings.get()["a"], 1);
        assert!(!changes.has_changed().unwrap());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
