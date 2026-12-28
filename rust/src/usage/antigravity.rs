//! Reads token usage from Google Antigravity CLI conversation databases.
//! Ported from the protobuf schema used by `antigravityUsageReader.ts`.

use super::read::{Parsed, Record, Speed, Totals, without_copies};
use rusqlite::{Connection, OpenFlags};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

enum FieldValue<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
}

type Fields<'a> = HashMap<u32, Vec<FieldValue<'a>>>;

fn decode_varint(bytes: &[u8], offset: &mut usize) -> Option<u64> {
    let first = *bytes.get(*offset)?;
    *offset += 1;
    if first < 128 {
        return Some(u64::from(first));
    }
    let mut value = u64::from(first & 127);
    let mut shift = 7u32;
    while shift < 70 {
        let byte = *bytes.get(*offset)?;
        *offset += 1;
        if shift == 63 && byte > 1 {
            return None;
        }
        value |= u64::from(byte & 127) << shift;
        if byte < 128 {
            return Some(value);
        }
        shift += 7;
    }
    None
}

fn decode_fields<'a>(bytes: &'a [u8], wanted: Option<&[u32]>) -> Option<Fields<'a>> {
    let mut offset = 0;
    let mut out: Fields<'a> = HashMap::new();
    while offset < bytes.len() {
        let tag = decode_varint(bytes, &mut offset)?;
        let number = u32::try_from(tag >> 3).ok()?;
        let wire = (tag & 7) as u8;
        if number == 0 {
            return None;
        }
        let want = wanted.is_none_or(|list| list.contains(&number));
        let value = match wire {
            0 => FieldValue::Varint(decode_varint(bytes, &mut offset)?),
            1 => {
                offset = offset.checked_add(8)?;
                if offset > bytes.len() {
                    return None;
                }
                continue;
            }
            5 => {
                offset = offset.checked_add(4)?;
                if offset > bytes.len() {
                    return None;
                }
                continue;
            }
            2 => {
                let len = usize::try_from(decode_varint(bytes, &mut offset)?).ok()?;
                let end = offset.checked_add(len)?;
                if end > bytes.len() {
                    return None;
                }
                let slice = &bytes[offset..end];
                offset = end;
                if !want {
                    continue;
                }
                FieldValue::Bytes(slice)
            }
            _ => return None,
        };
        if want {
            out.entry(number).or_default().push(value);
        }
    }
    Some(out)
}

fn number_at(fields: &Fields<'_>, key: u32) -> u64 {
    match fields.get(&key).and_then(|list| list.first()) {
        Some(FieldValue::Varint(value)) => *value,
        _ => 0,
    }
}

fn bytes_at<'a>(fields: &Fields<'a>, key: u32) -> Option<&'a [u8]> {
    match fields.get(&key).and_then(|list| list.first()) {
        Some(FieldValue::Bytes(slice)) => Some(*slice),
        _ => None,
    }
}

fn nested<'a>(fields: &Fields<'a>, key: u32, wanted: Option<&[u32]>) -> Fields<'a> {
    bytes_at(fields, key)
        .and_then(|bytes| decode_fields(bytes, wanted))
        .unwrap_or_default()
}

fn text_at(fields: &Fields<'_>, key: u32) -> String {
    bytes_at(fields, key)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .map_or_else(String::new, |text| text.trim().to_owned())
}

fn timestamp_ms(fields: &Fields<'_>) -> Option<f64> {
    let seconds = number_at(fields, 1);
    if seconds == 0 {
        return None;
    }
    let nanos = number_at(fields, 2);
    Some(seconds as f64 * 1000.0 + (nanos / 1_000_000) as f64)
}

fn fallback_model_name(id: u64) -> Option<&'static str> {
    Some(match id {
        246 => "gemini-2.5-pro",
        312 => "gemini-2.5-flash",
        313 | 329 => "gemini-2.5-flash-thinking",
        330 => "gemini-2.5-flash-lite",
        281 | 282 => "claude-sonnet-4",
        290 | 291 => "claude-opus-4",
        333 | 334 => "claude-sonnet-4-5",
        340 | 341 => "claude-haiku-4-5",
        342 => "gpt-oss-120b-medium",
        1026 => "claude-opus-4-6",
        1035 => "claude-sonnet-4-6",
        1016 | 1036 | 1037 => "gemini-3.1-pro",
        1018 | 1047 | 1084 => "gemini-3-flash-preview",
        1020 => "gemini-3.5-flash-medium",
        1021 => "gemini-3.1-flash-image",
        1050 => "gemini-3.1-flash-lite",
        1071 => "gemini-3.6-flash-high",
        1072 => "gemini-3.6-flash-medium",
        1073 => "gemini-3.6-flash-low",
        1132 | 1133 => "gemini-3.5-flash-high",
        1187 => "gemini-3.5-flash-extra-low",
        1196 | 1266 => "gemini-3.6-flash",
        1298 => "gemini-3.7-flash-high",
        1299 => "gemini-3.7-flash-medium",
        1300 => "gemini-3.7-flash-low",
        1301 => "gemini-3.7-flash-tiered",
        1318 => "gemini-3.8-flash-high",
        1319 => "gemini-3.8-flash-medium",
        1320 => "gemini-3.8-flash-low",
        1322 => "gemini-3.8-flash-tiered",
        1402 => "claude-opus-5-5",
        1417..=1419 => "gemini-4-argon",
        1427 | 1437 => "gemini-4-carbon",
        1525..=1527 => "gemini-4-hydrogen",
        1532 | 1533 => "gemini-4-neon",
        1537 => "gemini-pro-orchestrator-neon",
        1667 => "gemini-pro-orchestrator",
        1669 => "gemini-4-hydrogen-orchestrator",
        1681 => "gemini-pro-orchestrator-argon",
        _ => return None,
    })
}

/// Effort and routing variants share their base model's LiteLLM price.
pub fn rate_model(model: &str) -> String {
    let base = if model.starts_with("gemini-") && (model.ends_with("-b") || model.ends_with("-h")) {
        &model[..model.len() - 2]
    } else {
        const SUFFIXES: [&str; 13] = [
            "-extra-low",
            "-xhigh",
            "-low",
            "-medium",
            "-high",
            "-tiered",
            "-control",
            "-thinking",
            "-agent",
            "-orchestrator",
            "-trial",
            "-n",
            "-r",
        ];
        SUFFIXES
            .iter()
            .find_map(|suffix| model.strip_suffix(suffix))
            .unwrap_or(model)
    };
    if matches!(
        model,
        "gemini-3-flash-agent"
            | "gemini-3-flash-agent-a"
            | "gemini-3-flash-agent-b"
            | "gemini-3-flash-a"
            | "gemini-3-flash-b"
    ) {
        return "gemini-3.5-flash".to_owned();
    }
    match model {
        "gemini-3.7-flash-safety-le" => "gemini-3.7-flash".to_owned(),
        "gemini-pro-orchestrator-neon" => "gemini-4-neon".to_owned(),
        "gemini-pro-orchestrator-argon" | "gemini-pro-orchestrator-g1-pro" => {
            "gemini-4-argon".to_owned()
        }
        "gemini-pro-orchestrator" => "gemini-4-carbon".to_owned(),
        _ if base == "gemini-3-flash" => "gemini-3-flash-preview".to_owned(),
        _ => base.to_owned(),
    }
}

fn normalize_model_name(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    let base = if let Some(open) = lower.rfind('(')
        && lower.ends_with(')')
    {
        let left = lower[..open].trim_end();
        let inner = lower[open + 1..lower.len() - 1].trim();
        if inner.is_empty() {
            left.to_owned()
        } else {
            format!("{left}-{inner}")
        }
    } else {
        lower
    };
    let normalized = base.split_whitespace().collect::<Vec<_>>().join("-");
    if let Some(rest) = normalized.strip_prefix("claude-") {
        let mut parts = rest.splitn(3, '-');
        if let (Some(ver), Some(family)) = (parts.next(), parts.next())
            && ver.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            && matches!(family, "sonnet" | "opus" | "haiku")
        {
            let tail = parts.next().map(|t| format!("-{t}")).unwrap_or_default();
            return format!("claude-{family}-{}{tail}", ver.replace('.', "-"));
        }
    }
    normalized
}

fn is_concrete_model(model: &str) -> bool {
    let starts = model.starts_with("gemini-")
        && model.as_bytes().get(7).is_some_and(u8::is_ascii_digit)
        || model.starts_with("gpt-")
        || ["claude-sonnet-", "claude-opus-", "claude-haiku-"]
            .iter()
            .any(|prefix| {
                model
                    .strip_prefix(prefix)
                    .and_then(|rest| rest.as_bytes().first())
                    .is_some_and(u8::is_ascii_digit)
            });
    starts
        && !matches!(
            model,
            "gemini-3-flash-agent"
                | "gemini-3-flash-agent-a"
                | "gemini-3-flash-agent-b"
                | "gemini-3-flash-a"
                | "gemini-3-flash-b"
        )
}

struct UsageEntry {
    model_id: u64,
    totals: Totals,
    keys: Vec<String>,
}

struct Metadata {
    model: String,
    model_id: u64,
    timestamp_ms: Option<f64>,
    usages: Vec<UsageEntry>,
}

fn parse_usage_blob(bytes: &[u8]) -> Option<UsageEntry> {
    const USAGE_FIELDS: [u32; 10] = [1, 2, 3, 4, 5, 7, 9, 10, 11, 12];
    let fields = decode_fields(bytes, Some(&USAGE_FIELDS))?;
    let model_id = number_at(&fields, 1);
    let output = number_at(&fields, 3).max(number_at(&fields, 9) + number_at(&fields, 10));
    let totals = Totals {
        input: number_at(&fields, 2) as f64,
        cached: number_at(&fields, 5) as f64,
        written: number_at(&fields, 4) as f64,
        output: output as f64,
        reasoning: output.min(number_at(&fields, 9)) as f64,
    };
    if totals.all() == 0.0 {
        return None;
    }
    let mut keys = Vec::new();
    for key in [11u32, 12, 7] {
        let id = text_at(&fields, key);
        if !id.is_empty() {
            keys.push(format!("antigravity:{key}:{id}"));
        }
    }
    Some(UsageEntry {
        model_id,
        totals,
        keys,
    })
}

fn parse_metadata(bytes: &[u8], step: bool) -> Option<Metadata> {
    const ROOT_FIELDS: [u32; 1] = [1];
    const GEN_FIELDS: [u32; 6] = [3, 4, 9, 17, 19, 21];
    const STEP_FIELDS: [u32; 5] = [1, 8, 9, 24, 28];
    const STEP_MODEL_FIELDS: [u32; 3] = [1, 8, 12];
    const RETRY_FIELDS: [u32; 1] = [2];
    const TIME_WRAPPER_FIELDS: [u32; 1] = [4];
    const TIMESTAMP_FIELDS: [u32; 2] = [1, 2];

    let wanted = if step {
        &STEP_FIELDS[..]
    } else {
        &ROOT_FIELDS[..]
    };
    let root = decode_fields(bytes, Some(wanted))?;
    let data = if step {
        root
    } else {
        decode_fields(bytes_at(&root, 1)?, Some(&GEN_FIELDS))?
    };
    let model_fields = if step {
        nested(&data, 24, Some(&STEP_MODEL_FIELDS))
    } else {
        HashMap::new()
    };
    let model_ref = if step { &model_fields } else { &data };

    let mut usages = Vec::new();
    let mut primary_model_id = 0u64;
    if let Some(usage_bytes) = bytes_at(&data, if step { 9 } else { 4 })
        && let Some(entry) = parse_usage_blob(usage_bytes)
    {
        primary_model_id = entry.model_id;
        usages.push(entry);
    }
    for retry in data.get(if step { &28 } else { &17 }).into_iter().flatten() {
        let FieldValue::Bytes(retry_bytes) = retry else {
            continue;
        };
        if let Some(parsed) = decode_fields(retry_bytes, Some(&RETRY_FIELDS))
            && let Some(usage_bytes) = bytes_at(&parsed, 2)
            && let Some(entry) = parse_usage_blob(usage_bytes)
        {
            usages.push(entry);
        }
    }
    let names = [
        normalize_model_name(&text_at(model_ref, if step { 12 } else { 19 })),
        normalize_model_name(&text_at(model_ref, if step { 8 } else { 21 })),
    ];
    let model = names
        .iter()
        .find(|name| is_concrete_model(name))
        .or_else(|| {
            names.iter().find(|name| {
                !name.is_empty() && !name.starts_with("model_") && !name.starts_with("model-")
            })
        })
        .cloned()
        .unwrap_or_default();
    let model_id = {
        let own = number_at(model_ref, if step { 1 } else { 3 });
        if own > 0 { own } else { primary_model_id }
    };
    let timestamp_ms = if step {
        timestamp_ms(&nested(&data, 8, Some(&TIMESTAMP_FIELDS)))
            .or_else(|| timestamp_ms(&nested(&data, 1, Some(&TIMESTAMP_FIELDS))))
    } else {
        let wrapper = nested(&data, 9, Some(&TIME_WRAPPER_FIELDS));
        timestamp_ms(&nested(&wrapper, 4, Some(&TIMESTAMP_FIELDS)))
    };
    Some(Metadata {
        model,
        model_id,
        timestamp_ms,
        usages,
    })
}

fn read_table(db: &Connection, table: &str, column: &str, step: bool) -> Vec<(i64, Metadata)> {
    let sql =
        format!("SELECT idx, {column} FROM {table} WHERE typeof({column}) = 'blob' ORDER BY idx");
    let Ok(mut stmt) = db.prepare(&sql) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |row| {
        let idx: i64 = row.get(0)?;
        let blob: Vec<u8> = row.get(1)?;
        Ok((idx, blob))
    }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for row in rows.flatten() {
        if let Some(meta) = parse_metadata(&row.1, step) {
            out.push((row.0, meta));
        }
    }
    out
}

pub fn read_db(path: &Path) -> Option<Parsed> {
    let session_id: Arc<str> = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
        .into();
    let fallback_ts = std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0.0, |dur| {
            dur.as_secs() as f64 * 1000.0 + f64::from(dur.subsec_nanos()) / 1_000_000.0
        });
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(path, flags).ok()?;
    let _ = db.busy_timeout(std::time::Duration::from_millis(100));
    let mut tables: HashSet<String> = HashSet::new();
    if let Ok(mut stmt) = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        && let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0))
    {
        for name in rows.flatten() {
            tables.insert(name);
        }
    }
    // Skip non-conversation databases like conversation_summaries.db.
    if !tables.contains("gen_metadata") && !tables.contains("steps") {
        return Some(Parsed::default());
    }
    let generations = if tables.contains("gen_metadata") {
        read_table(&db, "gen_metadata", "data", false)
    } else {
        Vec::new()
    };
    let steps = if tables.contains("steps") {
        read_table(&db, "steps", "metadata", true)
    } else {
        Vec::new()
    };
    let mut trajectory_ts = None;
    if tables.contains("trajectory_metadata_blob")
        && let Ok(mut stmt) = db.prepare("SELECT data FROM trajectory_metadata_blob")
        && let Ok(rows) = stmt.query_map([], |row| row.get::<_, Vec<u8>>(0))
    {
        const TRAJ_FIELDS: [u32; 1] = [2];
        const TS_FIELDS: [u32; 2] = [1, 2];
        for bytes in rows.flatten() {
            if let Some(root) = decode_fields(&bytes, Some(&TRAJ_FIELDS))
                && let Some(ts) = timestamp_ms(&nested(&root, 2, Some(&TS_FIELDS)))
            {
                trajectory_ts = Some(ts);
                break;
            }
        }
    }

    // Learn model_id -> concrete model name from this conversation.
    let mut learned: HashMap<u64, String> = HashMap::new();
    for (_, meta) in generations.iter().chain(steps.iter()) {
        if meta.model_id > 0 && is_concrete_model(&meta.model) {
            learned
                .entry(meta.model_id)
                .or_insert_with(|| meta.model.clone());
        }
    }
    let gen_by_idx: HashMap<i64, &Metadata> =
        generations.iter().map(|(idx, m)| (*idx, m)).collect();

    struct Candidate {
        record: Record,
        keys: Vec<String>,
        model_quality: u8,
        ts_quality: u8,
    }

    let mut candidates: Vec<Candidate> = Vec::new();
    for (source, entries) in [("step", &steps), ("generation", &generations)] {
        for (index, (idx, meta)) in entries.iter().enumerate() {
            for (usage_index, usage) in meta.usages.iter().enumerate() {
                let model_id = if usage.model_id > 0 {
                    usage.model_id
                } else {
                    meta.model_id
                };
                let matches = |m: &Metadata| model_id == 0 || m.model_id == model_id;
                let mut model = if matches(meta) && !meta.model.is_empty() {
                    meta.model.clone()
                } else if source == "step"
                    && let Some(gen_meta) = gen_by_idx.get(idx)
                    && matches(gen_meta)
                {
                    gen_meta.model.clone()
                } else {
                    String::new()
                };
                if model.is_empty() && model_id > 0 {
                    if let Some(known) = learned.get(&model_id) {
                        model = known.clone();
                    } else if let Some(known) = fallback_model_name(model_id) {
                        model = known.to_owned();
                    }
                }
                if model.is_empty() {
                    model = if model_id > 0 {
                        format!("antigravity-model-{model_id}")
                    } else {
                        "gemini".to_owned()
                    };
                }
                let mapped_rate = rate_model(&model);
                let rate = (mapped_rate != model).then(|| Arc::<str>::from(mapped_rate));
                let dedupe_key = usage.keys.first().cloned().unwrap_or_else(|| {
                    format!("antigravity:{session_id}:{source}:{index}:{usage_index}")
                });
                let at = meta.timestamp_ms.or(trajectory_ts).unwrap_or(fallback_ts);
                let model_quality = if is_concrete_model(&model) {
                    4
                } else if !model.starts_with("antigravity-model-") && model != "gemini" {
                    1
                } else {
                    0
                };
                let ts_quality = if meta.timestamp_ms.is_some() {
                    2
                } else if trajectory_ts.is_some() {
                    1
                } else {
                    0
                };
                let record = Record {
                    at,
                    model: model.into(),
                    rate_model: rate,
                    session: session_id.clone(),
                    totals: usage.totals,
                    written_1h: 0.0,
                    reported: None,
                    speed: Speed::Standard,
                    calls: 1.0,
                    unknown_speed: None,
                    key: Some(dedupe_key.into()),
                };
                candidates.push(Candidate {
                    record,
                    keys: usage.keys.clone(),
                    model_quality,
                    ts_quality,
                });
            }
        }
    }

    // Deduplicate overlapping records reported in both `steps` and `gen_metadata`.
    let mut kept: Vec<Candidate> = Vec::new();
    let mut by_key: HashMap<String, usize> = HashMap::new();
    for candidate in candidates {
        let existing = candidate
            .keys
            .iter()
            .find_map(|key| by_key.get(key).copied());
        if let Some(at) = existing {
            let held = &mut kept[at];
            held.record.merge(&candidate.record);
            if candidate.model_quality > held.model_quality {
                held.record.model = candidate.record.model;
                held.record.rate_model = candidate.record.rate_model;
                held.model_quality = candidate.model_quality;
            }
            if candidate.ts_quality > held.ts_quality {
                held.record.at = candidate.record.at;
                held.ts_quality = candidate.ts_quality;
            }
            for key in candidate.keys {
                by_key.entry(key).or_insert(at);
            }
        } else {
            let place = kept.len();
            for key in &candidate.keys {
                by_key.entry(key.clone()).or_insert(place);
            }
            kept.push(candidate);
        }
    }

    let records = without_copies(kept.into_iter().map(|c| c.record).collect());
    Some(Parsed {
        records,
        tail: Vec::new(),
        malformed: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }

    fn pb_varint(field: u32, v: u64, out: &mut Vec<u8>) {
        encode_varint(u64::from(field) << 3, out);
        encode_varint(v, out);
    }

    fn pb_bytes(field: u32, data: &[u8], out: &mut Vec<u8>) {
        encode_varint((u64::from(field) << 3) | 2, out);
        encode_varint(data.len() as u64, out);
        out.extend_from_slice(data);
    }

    #[test]
    fn maps_antigravity_variants_to_rate_models() {
        assert_eq!(rate_model("gemini-4-neon-high"), "gemini-4-neon");
        assert_eq!(rate_model("gemini-4-neon-xhigh"), "gemini-4-neon");
        assert_eq!(rate_model("gemini-pro-orchestrator-neon"), "gemini-4-neon");
        assert_eq!(rate_model("gemini-pro-orchestrator"), "gemini-4-carbon");
        assert_eq!(rate_model("gemini-3.8-flash-high"), "gemini-3.8-flash");
        assert_eq!(rate_model("gemini-3-flash"), "gemini-3-flash-preview");
    }

    #[test]
    fn reads_and_deduplicates_antigravity_conversation_db() {
        let path = std::env::temp_dir().join(format!("agy-usage-{}.db", crate::time::uuid()));
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE gen_metadata (idx INTEGER, data BLOB);
             CREATE TABLE steps (idx INTEGER, metadata BLOB);",
        )
        .unwrap();

        let mut usage = Vec::new();
        pb_varint(1, 1532, &mut usage);
        pb_varint(2, 1200, &mut usage); // uncached input
        pb_varint(3, 350, &mut usage); // output
        pb_varint(5, 8000, &mut usage); // cached input
        pb_varint(9, 100, &mut usage); // thinking
        pb_bytes(11, b"req-abc", &mut usage);

        let mut ts = Vec::new();
        pb_varint(1, 1_798_000_000, &mut ts);
        let mut wrapper = Vec::new();
        pb_bytes(4, &ts, &mut wrapper);

        let mut gen_inner = Vec::new();
        pb_varint(3, 1532, &mut gen_inner);
        pb_bytes(4, &usage, &mut gen_inner);
        pb_bytes(9, &wrapper, &mut gen_inner);
        pb_bytes(19, b"gemini-4-neon-high", &mut gen_inner);

        let mut gen_root = Vec::new();
        pb_bytes(1, &gen_inner, &mut gen_root);

        let mut step_meta = Vec::new();
        pb_bytes(8, &ts, &mut step_meta);
        pb_bytes(9, &usage, &mut step_meta);

        db.execute("INSERT INTO gen_metadata VALUES (1, ?1)", [&gen_root])
            .unwrap();
        db.execute("INSERT INTO steps VALUES (1, ?1)", [&step_meta])
            .unwrap();
        drop(db);

        let parsed = read_db(&path).unwrap();
        let _ = std::fs::remove_file(&path);

        assert_eq!(parsed.records.len(), 1);
        let rec = &parsed.records[0];
        assert_eq!(&*rec.model, "gemini-4-neon-high");
        assert_eq!(rec.rate_model.as_deref(), Some("gemini-4-neon"));
        assert_eq!(rec.totals.input, 1200.0);
        assert_eq!(rec.totals.cached, 8000.0);
        assert_eq!(rec.totals.output, 350.0);
        assert_eq!(rec.totals.reasoning, 100.0);
        assert_eq!(rec.at, 1_798_000_000_000.0);
    }
}
