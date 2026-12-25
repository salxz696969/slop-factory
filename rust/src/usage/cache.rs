//! What was read from each transcript, kept in the file of the original (`usageScanCache.ts`). Claude
//! deletes old transcripts, and what they used still counts.

use super::read::{Agent, Record, SPEEDS, Totals};
use crate::db::Failure;
use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const VERSION: u64 = 22;
const FILE: &str = "usage-scan-cache-v22.json";

/// One transcript.
pub struct Known {
    pub size: f64,
    pub changed: f64,
    /// `claude`, `codex`, or an agent that only the original reads.
    pub agent: Arc<str>,
    pub records: Vec<Record>,
    pub tail: Vec<Record>,
    pub malformed: Vec<f64>,
    /// How the original goes on in a file that grew. This server reads such a file again.
    position: Value,
}

impl Known {
    pub fn new(found: &super::read::Found, agent: Agent, parsed: super::read::Parsed) -> Self {
        Self {
            size: found.size,
            changed: found.changed,
            agent: agent.name().into(),
            records: parsed.records,
            tail: parsed.tail,
            malformed: parsed.malformed,
            position: json!({ "o": 0, "gl": 0, "gh": 0, "cs": null }),
        }
    }
}

#[derive(Default)]
pub struct Cache {
    pub files: IndexMap<PathBuf, Known>,
    /// Which disk and folder each source was, for when it is gone.
    sources: Map<String, Value>,
}

fn records(rows: &Value, models: &[Arc<str>], sessions: &[Arc<str>]) -> Option<Vec<Record>> {
    let name = |names: &[Arc<str>], at: &Value| names.get(at.as_u64()? as usize).cloned();
    let one = |row: &Value| {
        let row = row.as_array().filter(|row| row.len() >= 11)?;
        let at = |index: usize| row.get(index).unwrap_or(&Value::Null);
        let count = |index: usize| at(index).as_f64();
        Some(Record {
            at: count(0)?,
            model: name(models, at(1))?,
            rate_model: name(models, at(11)),
            session: name(sessions, at(2)).unwrap_or_default(),
            totals: Totals {
                input: count(3)?,
                cached: count(4)?,
                written: count(5)?,
                output: count(6)?,
                reasoning: count(7)?,
            },
            written_1h: count(13).unwrap_or(0.0),
            reported: count(9),
            speed: *SPEEDS.get(at(10).as_u64()? as usize)?,
            calls: count(14).unwrap_or(1.0),
            unknown_speed: at(12).as_str().map(Into::into),
            key: at(8).as_str().map(Into::into),
        })
    };
    rows.as_array()?.iter().map(one).collect()
}

fn known(entry: &Value, models: &[Arc<str>], sessions: &[Arc<str>]) -> Option<Known> {
    let malformed: Vec<f64> = entry["mt"].as_array().map_or_else(Vec::new, |all| {
        all.iter().filter_map(Value::as_f64).collect()
    });
    let mut position = json!({});
    for name in ["fi", "o", "gl", "gh", "cs"] {
        if let Some(value) = entry.get(name) {
            position[name] = value.clone();
        }
    }
    Some(Known {
        size: entry["s"].as_f64()?,
        changed: entry["m"].as_f64()?,
        agent: entry["p"].as_str()?.into(),
        records: records(&entry["r"], models, sessions)?,
        tail: records(&entry["t"], models, sessions)?,
        malformed,
        position,
    })
}

impl Cache {
    pub fn load(data_dir: &Path) -> Self {
        let read = |path: &Path| -> Option<Value> {
            let text = std::fs::read(path).ok()?;
            serde_json::from_slice(&text)
                .ok()
                .filter(|value: &Value| value["version"] == VERSION)
        };
        let mut cache = Self::default();
        let path = data_dir.join(FILE);
        let Some(whole) = read(&path) else {
            return cache;
        };
        cache.add(&whole);
        // What the original added since it wrote the whole file.
        let changes = read(&path.with_extension("json.changes"));
        if let Some(changes) = changes.filter(|changes| changes["baseId"] == whole["baseId"]) {
            cache.add(&changes);
        }
        cache
    }

    fn add(&mut self, saved: &Value) {
        let names = |list: &Value| -> Vec<Arc<str>> {
            let names = list.as_array().into_iter().flatten();
            names
                .filter_map(|name| Some(name.as_str()?.into()))
                .collect()
        };
        let (models, sessions) = (names(&saved["models"]), names(&saved["sessions"]));
        for (path, entry) in saved["files"].as_object().into_iter().flatten() {
            if let Some(known) = known(entry, &models, &sessions) {
                self.files.insert(path.into(), known);
            }
        }
        self.sources = saved["sources"].as_object().cloned().unwrap_or_default();
    }

    /// The id of a source's folder: the first one that was seen, as long as something from there is
    /// kept. Gives back whether it is a new one.
    pub fn source_id(&mut self, source: &super::Source) -> (String, bool) {
        let now = super::folder_id(&source.folder);
        let agent = source.agent.name();
        let name = format!("{agent}\0{}", source.folder.display());
        let before = self
            .sources
            .get(&name)
            .and_then(|known| known["volumeId"].as_str());
        let kept = before.filter(|before| !before.is_empty()).filter(|_| {
            now.is_empty()
                || self.files.iter().any(|(path, known)| {
                    &*known.agent == agent && source.roots.iter().any(|root| path.starts_with(root))
                })
        });
        if let Some(kept) = kept {
            return (kept.to_owned(), false);
        }
        let changed = before != Some(&*now);
        if changed {
            let known = json!({ "dir": source.folder, "volumeId": now });
            self.sources.insert(name, known);
        }
        (now, changed)
    }

    pub fn save(&self, data_dir: &Path) -> Result<(), Failure> {
        #[derive(Default)]
        struct Names<'a>(Vec<&'a str>, HashMap<&'a str, usize>);
        impl<'a> Names<'a> {
            fn of(&mut self, name: &'a str) -> usize {
                *self.1.entry(name).or_insert_with(|| {
                    self.0.push(name);
                    self.0.len() - 1
                })
            }
        }
        fn rows<'a>(
            records: &'a [Record],
            models: &mut Names<'a>,
            sessions: &mut Names<'a>,
        ) -> Value {
            let row = |record: &'a Record| {
                let totals = &record.totals;
                let rate = record.rate_model.as_deref().map(|name| models.of(name));
                let mut row = json!([
                    record.at,
                    models.of(&record.model),
                    sessions.of(&record.session),
                    totals.input,
                    totals.cached,
                    totals.written,
                    totals.output,
                    totals.reasoning,
                    record.key,
                    record.reported,
                    SPEEDS.iter().position(|speed| *speed == record.speed),
                    rate,
                ]);
                let more = [
                    (json!(record.unknown_speed), record.unknown_speed.is_some()),
                    (json!(record.written_1h), record.written_1h > 0.0),
                    (json!(record.calls), record.calls > 1.0),
                ];
                let used = more
                    .iter()
                    .rposition(|(_, used)| *used)
                    .map_or(0, |at| at + 1);
                if let Some(row) = row.as_array_mut() {
                    row.extend(more.into_iter().take(used).map(|(value, _)| value));
                }
                row
            };
            records.iter().map(row).collect()
        }
        let mut file = Vec::new();
        let (mut models, mut sessions) = (Names::default(), Names::default());
        file.write_all(br#"{"files":{"#)?;
        let mut first = true;
        for (path, known) in &self.files {
            let mut entry = json!({
                "s": known.size, "m": known.changed, "p": &*known.agent,
                "r": rows(&known.records, &mut models, &mut sessions),
                "t": rows(&known.tail, &mut models, &mut sessions),
                "mr": known.malformed.len(),
            });
            if !known.malformed.is_empty() {
                entry["mt"] = json!(known.malformed);
            }
            let position = known.position.as_object().into_iter().flatten();
            for (name, value) in position {
                entry[name] = value.clone();
            }
            let comma = if std::mem::take(&mut first) { "" } else { "," };
            write!(file, "{comma}{}:{entry}", json!(path.to_string_lossy()))?;
        }
        let mut end = Map::new();
        for (name, value) in [
            ("baseId", json!(crate::time::uuid())),
            ("sources", Value::Object(self.sources.clone())),
            ("version", json!(VERSION)),
            ("grokTurnFallback", json!(true)),
            ("piCacheWrite1h", json!(true)),
            ("models", json!(models.0)),
            ("sessions", json!(sessions.0)),
        ] {
            end.insert(name.to_owned(), value);
        }
        write!(file, "}},{}", &Value::Object(end).to_string()[1..])?;
        let path = data_dir.join(FILE);
        crate::activity::replace(&path, &file)?;
        // It belongs to the file that is gone now.
        let _ = std::fs::remove_file(path.with_extension("json.changes"));
        Ok(())
    }
}
