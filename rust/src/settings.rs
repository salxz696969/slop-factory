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
                .and_then(|text| lenient(&String::from_utf8_lossy(&text)))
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

/// JSON as people write it: with comments and a comma after the last entry. As `schemaJson.ts`.
pub fn lenient(text: &str) -> Option<Value> {
    let text = text.trim_start_matches('\u{feff}');
    if let Ok(value) = serde_json::from_str(text) {
        return Some(value);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(letter) = rest.chars().next() {
        let size = match letter {
            '"' => {
                let mut escaped = false;
                let end = rest[1..].find(|letter| {
                    let ends = letter == '"' && !escaped;
                    escaped = letter == '\\' && !escaped;
                    ends
                });
                end.map_or(rest.len(), |end| end + 2)
            }
            '/' if rest.starts_with("//") => {
                rest = &rest[rest.find('\n').unwrap_or(rest.len())..];
                continue;
            }
            '/' if rest.starts_with("/*") => {
                rest = &rest[rest.find("*/").map_or(rest.len(), |end| end + 2)..];
                continue;
            }
            ']' | '}' => {
                let kept = out.trim_end();
                if kept.ends_with(',') {
                    out.truncate(kept.len() - 1);
                }
                1
            }
            other => other.len_utf8(),
        };
        out.push_str(&rest[..size]);
        rest = &rest[size..];
    }
    serde_json::from_str(&out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_json_with_comments() {
        let text = "// a\n{ \"a\": \"// \\\" ,]\", /* b */ \"b\": [1, 2, ], }";
        let value = lenient(text).unwrap();
        assert_eq!(value, serde_json::json!({ "a": "// \" ,]", "b": [1, 2] }));
        assert_eq!(lenient("{ \"a"), None);
    }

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
