//! What Claude and Codex wrote down about each request, from the transcripts in their own folders.
//! As `claudeUsage.ts`, `codexUsage.ts` and `usageTranscriptReader.ts`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Totals {
    pub input: f64,
    pub cached: f64,
    pub written: f64,
    pub output: f64,
    pub reasoning: f64,
}

impl Totals {
    pub fn all(&self) -> f64 {
        self.input + self.cached + self.written + self.output
    }

    fn largest(&self, other: &Self) -> Self {
        Self {
            input: self.input.max(other.input),
            cached: self.cached.max(other.cached),
            written: self.written.max(other.written),
            output: self.output.max(other.output),
            reasoning: self.reasoning.max(other.reasoning),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Hash, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Speed {
    #[default]
    Standard,
    Fast,
    Ultrafast,
}

pub const SPEEDS: [Speed; 3] = [Speed::Standard, Speed::Fast, Speed::Ultrafast];

/// One request to a model.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub at: f64,
    pub model: Arc<str>,
    pub rate_model: Option<Arc<str>>,
    pub session: Arc<str>,
    pub totals: Totals,
    /// The part of `written` that is kept for an hour.
    pub written_1h: f64,
    pub reported: Option<f64>,
    pub speed: Speed,
    pub calls: f64,
    /// The turn of Codex whose speed the transcript does not say.
    pub unknown_speed: Option<Box<str>>,
    /// Equal for copies of one request.
    pub key: Option<Box<str>>,
}

impl Record {
    /// Copies can be cut short, so the largest number of each kind counts. The first copy says
    /// when and where it was.
    pub fn merge(&mut self, copy: &Self) {
        self.reported = match (self.reported, copy.reported) {
            (Some(one), Some(other)) => Some(one.max(other)),
            (one, other) => one.or(other),
        };
        self.totals = self.totals.largest(&copy.totals);
        self.written_1h = self.written_1h.max(copy.written_1h);
        self.calls = self.calls.max(copy.calls);
    }
}

pub fn without_copies(records: Vec<Record>) -> Vec<Record> {
    let mut kept: Vec<Record> = Vec::with_capacity(records.len());
    let mut first: HashMap<Box<str>, usize> = HashMap::new();
    for record in records {
        if let Some(key) = &record.key {
            if let Some(at) = first.get(key) {
                kept[*at].merge(&record);
                continue;
            }
            first.insert(key.clone(), kept.len());
        }
        kept.push(record);
    }
    kept.shrink_to_fit();
    kept
}

pub fn millis(value: &Value) -> Option<f64> {
    let time: jiff::Timestamp = value.as_str()?.trim().parse().ok()?;
    Some(time.as_millisecond() as f64)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Agent {
    Claude,
    Codex,
    Antigravity,
}

impl Agent {
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
        }
    }
}

/// What a file says.
#[derive(Default)]
pub struct Parsed {
    pub records: Vec<Record>,
    /// Of a last line that is not finished yet.
    pub tail: Vec<Record>,
    pub malformed: Vec<f64>,
}

// --- Claude ---

#[derive(Default, Deserialize)]
#[serde(default)]
struct ClaudeLine {
    #[serde(rename = "type")]
    kind: Value,
    timestamp: Value,
    #[serde(rename = "requestId")]
    request: Value,
    #[serde(rename = "sessionId")]
    session: Value,
    #[serde(rename = "costUSD")]
    cost: Value,
    message: Option<ClaudeMessage>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ClaudeMessage {
    id: Value,
    model: Value,
    usage: Value,
}

const PLACEHOLDER: &str = "<synthetic>";

fn count(value: &Value) -> f64 {
    let count = value.as_f64().unwrap_or(0.0);
    if count > 0.0 { count.trunc() } else { 0.0 }
}

fn claude_totals(usage: &Value) -> Totals {
    let output = count(&usage["output_tokens"]);
    Totals {
        input: count(&usage["input_tokens"]),
        cached: count(&usage["cache_read_input_tokens"]),
        written: count(&usage["cache_creation_input_tokens"]),
        output,
        reasoning: output.min(count(&usage["output_tokens_details"]["thinking_tokens"])),
    }
}

fn claude(line: &[u8], names: &mut Names, out: &mut Vec<Record>) {
    let Some(line) = parse::<ClaudeLine>(line).filter(|line| line.kind == "assistant") else {
        return;
    };
    let message = line.message.unwrap_or_default();
    let usage = &message.usage;
    let model = message.model.as_str().unwrap_or_default();
    let Some(at) = millis(&line.timestamp) else {
        return;
    };
    if !(usage.is_object() || usage.is_array()) || model.is_empty() || model == PLACEHOLDER {
        return;
    }
    let key = match (message.id.as_str(), line.request.as_str()) {
        (None, None) => None,
        (id, request) => Some(format!(
            "{}:{}",
            id.unwrap_or_default(),
            request.unwrap_or_default()
        )),
    };
    let session = names.of(line.session.as_str().unwrap_or_default());
    let speed = if usage["speed"] == "fast" {
        Speed::Fast
    } else {
        Speed::Standard
    };
    let mut add = |model: &str, usage: &Value, reported, key: Option<String>| {
        out.push(Record {
            at,
            model: names.of(model),
            rate_model: None,
            session: session.clone(),
            totals: claude_totals(usage),
            written_1h: count(&usage["cache_creation"]["ephemeral_1h_input_tokens"]),
            reported,
            speed,
            calls: 1.0,
            unknown_speed: None,
            key: key.map(Into::into),
        });
    };
    add(model, usage, line.cost.as_f64(), key.clone());
    // An advisor is another model with prices of its own, and is only named here.
    let steps = usage["iterations"].as_array().into_iter().flatten();
    for (index, step) in steps.enumerate() {
        let model = step["model"].as_str().unwrap_or_default();
        if step["type"] == "advisor_message" && !model.is_empty() && model != PLACEHOLDER {
            let key = key.as_ref().map(|key| format!("{key}:advisor:{index}"));
            add(model, step, None, key);
        }
    }
}

// --- Codex ---

#[derive(Default, Deserialize)]
#[serde(default)]
struct CodexLine {
    #[serde(rename = "type")]
    kind: Value,
    timestamp: Value,
    payload: Option<CodexPayload>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct CodexPayload {
    #[serde(rename = "type")]
    kind: Value,
    id: Value,
    session_id: Value,
    model_provider: Value,
    turn_id: Value,
    response_id: Value,
    model: Value,
    thread_settings: Value,
    forked_from_id: Value,
    source: Value,
    info: Value,
    usage: Value,
}

/// input, cached input, cache writes, output, reasoning, total
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tokens([i64; 6]);

const TOKEN_FIELDS: [&str; 6] = [
    "input_tokens",
    "cached_input_tokens",
    "cache_write_input_tokens",
    "output_tokens",
    "reasoning_output_tokens",
    "total_tokens",
];

impl Tokens {
    fn read(value: &Value) -> Option<Self> {
        let whole = |value: &Value| {
            let count = value.as_f64()?;
            (count.fract() == 0.0 && count.abs() <= 9_007_199_254_740_991.0).then_some(count as i64)
        };
        let input = whole(&value["input_tokens"])?;
        let output = whole(&value["output_tokens"])?;
        let or = |name: &str, usual: i64| match value.get(name) {
            None => Some(usual),
            Some(value) => whole(value),
        };
        Self::checked([
            input,
            or(TOKEN_FIELDS[1], 0)?,
            or(TOKEN_FIELDS[2], 0)?,
            output,
            or(TOKEN_FIELDS[4], 0)?,
            or(TOKEN_FIELDS[5], input + output)?,
        ])
    }

    fn checked(all: [i64; 6]) -> Option<Self> {
        let [input, cached, written, output, reasoning, total] = all;
        let valid = all.iter().all(|count| *count >= 0)
            && cached + written <= input
            && reasoning <= output
            && total >= input + output;
        valid.then_some(Self(all))
    }

    fn each(self, other: Self, with: impl Fn(i64, i64) -> i64) -> [i64; 6] {
        std::array::from_fn(|at| with(self.0[at], other.0[at]))
    }

    fn plus(before: Option<Self>, more: Self) -> Option<Self> {
        let before = before.unwrap_or(Self([0; 6]));
        Self::checked(before.each(more, |a, b| a + b))
    }

    fn less(self, other: Self) -> [i64; 6] {
        self.each(other, |a, b| a - b)
    }

    fn is_empty(self) -> bool {
        self.0[0] + self.0[3] == 0
    }
}

#[derive(Clone, Default)]
struct Told {
    at: f64,
    model: Arc<str>,
    turn: Box<str>,
    speed: Speed,
    saw_settings: bool,
}

/// What earlier lines of a file say about the next ones.
#[derive(Clone, Default)]
struct Codex {
    model: Arc<str>,
    speed: Speed,
    session: Arc<str>,
    last: Option<Tokens>,
    total: Option<Tokens>,
    start: Option<(f64, Tokens)>,
    total_at: Option<f64>,
    /// Requests since the last total.
    unreported: Option<Vec<(Told, Tokens)>>,
    has_ledger: bool,
    malformed: Vec<f64>,
    saw_session: bool,
    provider: String,
    turn: Box<str>,
    saw_settings: bool,
    /// A fork begins with a copy of what was used before it, all within a moment.
    copied_until: Option<f64>,
}

const COPY_GAP: f64 = 1000.0;

impl Codex {
    fn line(&mut self, line: &[u8], names: &mut Names, out: &mut Vec<Record>) {
        let Some(line) = parse::<CodexLine>(line) else {
            return;
        };
        let Some(payload) = line.payload else { return };
        let at = millis(&line.timestamp);
        match line.kind.as_str() {
            Some("session_meta") => return self.session(&payload, at, names),
            Some("turn_context") => {
                self.has_ledger = false;
                let model = payload.model.as_str();
                if let Some(model) = model {
                    self.model = names.of(model);
                }
                self.turn = payload
                    .turn_id
                    .as_str()
                    .filter(|_| model.is_some_and(|model| !model.is_empty()))
                    .unwrap_or_default()
                    .into();
                return;
            }
            Some("token_usage_record") => return self.request(&payload, at, out),
            _ => {}
        }
        match payload.kind.as_str() {
            Some("thread_settings_applied") => {
                self.saw_settings = true;
                let settings = &payload.thread_settings;
                if settings.is_object() {
                    self.speed = match settings["service_tier"].as_str() {
                        Some("priority" | "fast") => Speed::Fast,
                        Some("ultrafast") => Speed::Ultrafast,
                        _ => Speed::Standard,
                    };
                }
            }
            Some("token_count") if payload.info.is_object() => self.count(&payload.info, at, out),
            _ => {}
        }
    }

    fn session(&mut self, payload: &CodexPayload, at: Option<f64>, names: &mut Names) {
        // Later ones were copied from the conversation this one came from.
        if std::mem::replace(&mut self.saw_session, true) {
            return;
        }
        let id = if payload.id.is_null() {
            &payload.session_id
        } else {
            &payload.id
        };
        if let Some(id) = id.as_str() {
            self.session = names.of(id);
        }
        if let Some(provider) = payload.model_provider.as_str() {
            provider.clone_into(&mut self.provider);
        }
        let parent = &payload.source["subagent"]["thread_spawn"]["parent_thread_id"];
        if payload.forked_from_id.is_string() || parent.is_string() {
            self.copied_until = at;
        }
    }

    fn is_copy(&mut self, at: f64) -> bool {
        let Some(until) = self.copied_until else {
            return false;
        };
        if at - until < COPY_GAP {
            self.copied_until = Some(at);
            return true;
        }
        self.copied_until = None;
        self.last = None;
        false
    }

    fn told(&self, at: f64) -> Told {
        Told {
            at,
            model: self.model.clone(),
            turn: self.turn.clone(),
            speed: self.speed,
            saw_settings: self.saw_settings,
        }
    }

    fn record(&self, tokens: Tokens, told: &Told) -> Record {
        let [input, cached, written, output, reasoning, _] = tokens.0;
        let unknown = !told.saw_settings
            && self.provider == "openai"
            && !self.session.is_empty()
            && !told.turn.is_empty();
        Record {
            at: told.at,
            model: told.model.clone(),
            rate_model: None,
            session: self.session.clone(),
            totals: Totals {
                input: (input - cached - written) as f64,
                cached: cached as f64,
                written: written as f64,
                output: output as f64,
                reasoning: reasoning as f64,
            },
            written_1h: 0.0,
            reported: None,
            speed: told.speed,
            calls: 1.0,
            unknown_speed: unknown.then(|| told.turn.clone()),
            key: None,
        }
    }

    fn date(&mut self, at: f64) {
        self.total_at = Some(self.total_at.map_or(at, |before| before.max(at)));
    }

    fn rebase(&mut self, total: Tokens, at: f64) {
        self.total = Some(total);
        self.date(at);
        self.unreported = None;
        if total.is_empty() {
            self.start = None;
        }
    }

    /// A request by itself, in newer versions of Codex.
    fn request(&mut self, payload: &CodexPayload, at: Option<f64>, out: &mut Vec<Record>) {
        let (Some(at), Some(tokens)) = (at, Tokens::read(&payload.usage)) else {
            return;
        };
        if self.model.is_empty() || self.is_copy(at) {
            return;
        }
        let told = self.told(at);
        let Some(id) = payload.response_id.as_str().filter(|id| !id.is_empty()) else {
            self.has_ledger = false;
            self.unreported.get_or_insert_default().push((told, tokens));
            return;
        };
        self.has_ledger = true;
        for (told, tokens) in self.unreported.take().unwrap_or_default() {
            self.total = Tokens::plus(self.total, tokens);
            out.push(self.record(tokens, &told));
        }
        self.total = Tokens::plus(self.total, tokens);
        self.date(at);
        let mut record = self.record(tokens, &told);
        let key = serde_json::json!(["codex", &*self.session, id]).to_string();
        record.key = Some(key.into());
        out.push(record);
    }

    /// The totals so far and those of the last request.
    fn count(&mut self, info: &Value, at: Option<f64>, out: &mut Vec<Record>) {
        let Some(at) = at.filter(|_| !self.model.is_empty()) else {
            return;
        };
        let last = Tokens::read(&info["last_token_usage"]);
        let has_total = !info["total_token_usage"].is_null();
        let total = Tokens::read(&info["total_token_usage"]);
        if self.is_copy(at) {
            match (total, last) {
                (Some(total), _) => self.rebase(total, at),
                (None, Some(last)) if !has_total && self.last != Some(last) => {
                    self.total = Tokens::plus(self.total, last);
                    self.date(at);
                }
                _ => {}
            }
            self.last = last;
            return;
        }
        if self.has_ledger {
            if let Some(total) = total {
                self.rebase(total, at);
            }
            return;
        }
        let (before, before_at) = (self.total, self.total_at);
        let pending = self.unreported.clone();
        if let Some(total) = total {
            self.rebase(total, at);
        }
        let Some(last) = last.filter(|_| !has_total || total.is_some()) else {
            self.malformed.push(at);
            return;
        };
        // The size of the conversation, not a request.
        if last.is_empty() {
            self.last = None;
            return;
        }
        if total.is_some() && total == before {
            return;
        }
        if last.0[5] != last.0[0] + last.0[3] {
            self.malformed.push(at);
            return;
        }
        let mut unreported = Vec::new();
        if let Some(total) = total {
            // Another program went on with the conversation and counts from here.
            let restarted = total == last;
            if restarted && self.start == Some((at, last)) {
                self.total = before;
                if before_at.is_none() {
                    self.total_at = None;
                }
                return;
            }
            let lowered = before.is_some_and(|before| total.less(before).iter().any(|by| *by < 0));
            let rewound = lowered && before_at.is_some_and(|before| at > before);
            let fits = match before.filter(|_| !rewound) {
                Some(before) => total.less(before) == last.0,
                None => Tokens::checked(total.less(last)).is_some(),
            };
            if !restarted && !fits {
                let Some(missed) = missed(before, total, last, pending.as_deref()) else {
                    let replayed = before_at.is_some_and(|before| {
                        at < before || (at == before && lowered && !total.is_empty())
                    });
                    if replayed {
                        self.total = before;
                        if pending.is_some() {
                            self.unreported = pending;
                        }
                    }
                    self.malformed.push(at);
                    return;
                };
                unreported = missed;
            } else if !restarted && rewound {
                let pending = pending.unwrap_or_default();
                let known = pending.last().is_some_and(|(_, tokens)| *tokens == last);
                let lost = pending.len() - usize::from(known);
                self.malformed.extend(std::iter::repeat_n(at, lost));
            }
            if restarted {
                self.start = Some((at, last));
            }
        } else {
            if self.last == Some(last) {
                return;
            }
            let Some(advanced) = Tokens::plus(before, last) else {
                self.malformed.push(at);
                return;
            };
            self.total = Some(advanced);
            self.date(at);
        }
        self.last = Some(last);
        for (told, tokens) in unreported {
            out.push(self.record(tokens, &told));
        }
        out.push(self.record(last, &self.told(at)));
    }
}

/// Requests that no total named, when they explain all of the difference.
fn missed(
    before: Option<Tokens>,
    total: Tokens,
    last: Tokens,
    pending: Option<&[(Told, Tokens)]>,
) -> Option<Vec<(Told, Tokens)>> {
    let pending = pending?;
    let mut sum = [0; 6];
    for (_, tokens) in pending {
        for (sum, count) in sum.iter_mut().zip(tokens.0) {
            *sum += count;
        }
    }
    if total.less(before?) != sum {
        return None;
    }
    let mut out = pending.to_vec();
    let end = out.last_mut()?;
    end.1 = Tokens::checked(end.1.less(last))?;
    out.retain(|(_, tokens)| !tokens.is_empty());
    Some(out)
}

// --- Files ---

/// Models and conversations repeat in thousands of records, so each name is kept once.
#[derive(Default)]
struct Names(HashSet<Arc<str>>);

impl Names {
    fn of(&mut self, name: &str) -> Arc<str> {
        if let Some(known) = self.0.get(name) {
            return known.clone();
        }
        let name: Arc<str> = name.into();
        self.0.insert(name.clone());
        name
    }
}

fn parse<T: serde::de::DeserializeOwned>(line: &[u8]) -> Option<T> {
    match std::str::from_utf8(line) {
        Ok(line) => serde_json::from_str(line).ok(),
        Err(_) => serde_json::from_str(&String::from_utf8_lossy(line)).ok(),
    }
}

/// Most lines are messages and output of tools, so they are not read as JSON.
static MARKERS: LazyLock<[regex::bytes::Regex; 2]> = LazyLock::new(|| {
    [
        r#""usage""#,
        r#""(token_count|token_usage_record|turn_context|thread_settings_applied|session_meta)""#,
    ]
    .map(|words| regex::bytes::Regex::new(words).expect("a valid expression"))
});

fn parse_lines(mut from: impl BufRead, agent: Agent) -> std::io::Result<Parsed> {
    let mut names = Names::default();
    let mut state = Codex::default();
    let mut parsed = Parsed::default();
    let mut line = Vec::new();
    loop {
        line.clear();
        if from.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        let whole = line.last() == Some(&b'\n');
        let out = if whole {
            &mut parsed.records
        } else {
            &mut parsed.tail
        };
        if MARKERS[agent as usize].is_match(&line) {
            match agent {
                Agent::Claude => claude(&line, &mut names, out),
                Agent::Codex => state.line(&line, &mut names, out),
                Agent::Antigravity => {}
            }
        }
    }
    parsed.records = without_copies(parsed.records);
    parsed.malformed = state.malformed;
    Ok(parsed)
}

/// A file that Codex put away. It can hold several parts, one after the other.
fn unpack(path: &Path) -> Option<Vec<u8>> {
    let packed = std::fs::read(path).ok()?;
    let mut rest = packed.as_slice();
    let mut out = Vec::new();
    if rest.is_empty() {
        return None;
    }
    while !rest.is_empty() {
        let magic = u32::from_le_bytes(rest.get(..4)?.try_into().ok()?);
        if magic & 0xffff_fff0 == 0x184d_2a50 {
            let size = u32::from_le_bytes(rest.get(4..8)?.try_into().ok()?);
            rest = rest.get(8 + size as usize..)?;
            continue;
        }
        let mut part = ruzstd::decoding::StreamingDecoder::new(&mut rest).ok()?;
        part.read_to_end(&mut out).ok()?;
    }
    Some(out)
}

pub fn file(path: &Path, agent: Agent) -> Option<Parsed> {
    if agent == Agent::Antigravity {
        return super::antigravity::read_db(path);
    }
    if path.extension().is_some_and(|ending| ending == "zst") {
        return parse_lines(unpack(path)?.as_slice(), agent).ok();
    }
    parse_lines(
        BufReader::with_capacity(256 * 1024, File::open(path).ok()?),
        agent,
    )
    .ok()
}

pub struct Found {
    pub path: PathBuf,
    pub size: f64,
    pub changed: f64,
}

fn modified_ms(meta: &std::fs::Metadata) -> Option<f64> {
    let changed = meta.modified().ok()?;
    let changed = changed.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(changed.as_secs() as f64 * 1000.0 + f64::from(changed.subsec_nanos()) / 1_000_000.0)
}

/// All transcripts below some folders that were changed since a time, and how many places could
/// not be read. Folders behind links come last, and none is read twice.
pub fn find(roots: &[PathBuf], since: f64, agent: Agent) -> (Vec<Found>, usize) {
    let mut found = Vec::new();
    let mut failed = 0;
    let mut seen = HashSet::new();
    let mut waiting: std::collections::VecDeque<PathBuf> = roots.iter().cloned().collect();
    while let Some(folder) = waiting.pop_front() {
        match folder.canonicalize() {
            Ok(real) => walk(
                &folder,
                &real,
                agent,
                &mut seen,
                &mut found,
                &mut waiting,
                &mut failed,
            ),
            Err(_) => failed += 1,
        }
    }
    let files = found.into_iter().filter_map(|path: PathBuf| {
        let known = match std::fs::metadata(&path) {
            Ok(known) => known,
            Err(error) => {
                failed += usize::from(error.kind() != std::io::ErrorKind::NotFound);
                return None;
            }
        };
        let mut changed = modified_ms(&known)?;
        let mut size = known.len() as f64;
        // Antigravity SQLite WAL files hold newly written rows before checkpointing.
        if agent == Agent::Antigravity {
            let mut wal = path.as_os_str().to_os_string();
            wal.push("-wal");
            if let Ok(wal_meta) = std::fs::metadata(PathBuf::from(wal))
                && wal_meta.is_file()
            {
                size += wal_meta.len() as f64;
                if let Some(wal_changed) = modified_ms(&wal_meta) {
                    changed = changed.max(wal_changed);
                }
            }
        }
        // A pipe could block for ever.
        (known.is_file() && changed >= since).then_some(Found {
            path,
            size,
            changed,
        })
    });
    let files = files.collect();
    (files, failed)
}

fn walk(
    folder: &Path,
    real: &Path,
    agent: Agent,
    seen: &mut HashSet<PathBuf>,
    found: &mut Vec<PathBuf>,
    links: &mut std::collections::VecDeque<PathBuf>,
    failed: &mut usize,
) {
    if !seen.insert(real.to_owned()) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(folder) else {
        *failed += 1;
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    if !cfg!(windows) {
        entries.sort_by_key(std::fs::DirEntry::file_name);
    }
    for entry in entries {
        let (path, name) = (entry.path(), entry.file_name());
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name_text = name.to_string_lossy();
        if kind.is_dir() {
            walk(&path, &real.join(&name), agent, seen, found, links, failed);
        } else if agent == Agent::Antigravity {
            if name_text.ends_with(".db") && name_text != "conversation_summaries.db" {
                found.push(path);
            }
        } else if name_text.ends_with(".jsonl") || name_text.ends_with(".jsonl.zst") {
            found.push(path);
        } else if kind.is_symlink() {
            match std::fs::metadata(&path) {
                Ok(target) if target.is_dir() => links.push_back(path),
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => *failed += 1,
                _ => {}
            }
        }
    }
}
