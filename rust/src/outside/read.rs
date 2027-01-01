//! Reads the files in which the agents keep their conversations: a JSON object on each line. A file can be larger
//! than the memory, so only its ends are read for the list, and a conversation from its end as far as it is shown.

use crate::core::claude::{content_text, tool_fields_of};
use crate::db::Failure;
use crate::time;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const HEAD: u64 = 128 * 1024;
const TAIL: u64 = 256 * 1024;
/// How far back the list looks for the last words, and a page for its entries.
const FARTHEST: u64 = 16 * 1024 * 1024;
const FARTHEST_PAGE: u64 = 128 * 1024 * 1024;
const FIRST_PAGE: u64 = 1024 * 1024;
const PAGE_ITEMS: usize = 150;
/// The most of one output that the timeline gets.
const LONGEST: usize = 24 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
    Copilot,
}

impl Agent {
    pub fn name(self) -> &'static str {
        match self {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
            Agent::Copilot => "Copilot",
        }
    }

    pub fn driver(self) -> &'static str {
        match self {
            Agent::Claude => crate::core::accounts::CLAUDE,
            Agent::Codex => crate::core::accounts::CODEX,
            Agent::Copilot => "copilot",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
            Agent::Copilot => "copilot",
        }
    }
}

/// A conversation as the list shows it.
#[derive(Debug)]
pub struct Entry {
    pub agent: Agent,
    pub path: PathBuf,
    pub id: String,
    /// What its agent calls it.
    pub native: String,
    pub folder: String,
    pub title: String,
    pub model: String,
    pub branch: Option<String>,
    /// In milliseconds.
    pub first: i64,
    pub last: i64,
    /// The last thing in it is a finished answer.
    pub ended: bool,
}

/// What a line says that matters here.
enum Said {
    /// Words of the person, with the id of the message.
    Person(String, String),
    Answer {
        id: String,
        text: String,
    },
    Thought {
        id: String,
        text: String,
    },
    Call {
        id: String,
        name: String,
        input: Value,
    },
    Result {
        id: String,
        failed: bool,
        content: Value,
        extra: Value,
    },
    Compacted(String),
    /// The turn is over.
    End,
}

fn part(file: &mut File, start: u64, end: u64) -> std::io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::with_capacity(usize::try_from(end - start).unwrap_or(0));
    file.take(end - start).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn text(value: &Value, name: &str) -> String {
    value[name].as_str().unwrap_or_default().to_owned()
}

/// What the person wrote, without what the program put around it. `None` for a line that is only from the program.
fn clean(text: &str) -> Option<String> {
    const HIDDEN: [&str; 8] = [
        "system-reminder",
        "local-command-caveat",
        "local-command-stdout",
        "local-command-stderr",
        "command-message",
        "command-contents",
        "task-notification",
        "environment_context",
    ];
    let mut out = text.to_owned();
    for tag in HIDDEN {
        let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
        while let Some(start) = out.find(&open) {
            let end = out[start..].find(&close);
            let end = end.map_or(out.len(), |end| start + end + close.len());
            out.replace_range(start..end, "");
        }
    }
    for tag in ["command-name", "command-args", "bash-input"] {
        out = out
            .replace(&format!("<{tag}>"), "")
            .replace(&format!("</{tag}>"), " ");
    }
    let out = out.trim();
    (!out.is_empty()).then(|| out.to_owned())
}

/// The words of a message with parts. A picture is only named.
fn words(content: &Value) -> String {
    let Value::Array(parts) = content else {
        return content.as_str().unwrap_or_default().to_owned();
    };
    let words = parts.iter().filter_map(|part| match part["type"].as_str() {
        Some("text" | "input_text" | "output_text") => part["text"].as_str().map(str::to_owned),
        Some("image" | "input_image") => Some("[Image]".to_owned()),
        Some("document") => Some("[File]".to_owned()),
        _ => None,
    });
    words.collect::<Vec<_>>().join("\n")
}

fn read_claude(line: &Value) -> Vec<Said> {
    if line["isSidechain"] == true || line["isMeta"] == true {
        return Vec::new();
    }
    let (id, content) = (text(line, "uuid"), &line["message"]["content"]);
    let mut out = Vec::new();
    match line["type"].as_str() {
        Some("system") if line["subtype"] == "compact_boundary" => out.push(Said::Compacted(id)),
        // The summary is for the agent.
        Some("user") if line["isCompactSummary"] == true => {}
        Some("user") => {
            for block in content.as_array().into_iter().flatten() {
                if block["type"] == "tool_result" {
                    out.push(Said::Result {
                        id: text(block, "tool_use_id"),
                        failed: block["is_error"] == true,
                        content: block["content"].clone(),
                        extra: line["toolUseResult"].clone(),
                    });
                }
            }
            let words = if out.is_empty() {
                words(content)
            } else {
                String::new()
            };
            out.extend(clean(&words).map(|words| Said::Person(id, words)));
        }
        Some("assistant") => {
            for (at, block) in content.as_array().into_iter().flatten().enumerate() {
                let id = format!("{id}:{at}");
                match block["type"].as_str() {
                    Some("text") => out.push(Said::Answer {
                        id,
                        text: text(block, "text"),
                    }),
                    Some("thinking") => out.push(Said::Thought {
                        id,
                        text: text(block, "thinking"),
                    }),
                    Some("tool_use") => out.push(Said::Call {
                        id: text(block, "id"),
                        name: text(block, "name"),
                        input: block["input"].clone(),
                    }),
                    _ => {}
                }
            }
            if matches!(
                line["message"]["stop_reason"].as_str(),
                Some("end_turn" | "stop_sequence")
            ) {
                out.push(Said::End);
            }
        }
        _ => {}
    }
    out
}

fn read_codex(line: &Value, at: u64) -> Vec<Said> {
    let (one, id) = (&line["payload"], format!("{at}"));
    let call = |input: Value| Said::Call {
        id: text(one, "call_id"),
        name: text(one, "name"),
        input,
    };
    match (line["type"].as_str(), one["type"].as_str()) {
        (Some("event_msg"), Some("task_complete" | "turn_aborted")) => vec![Said::End],
        (Some("compacted"), _) => vec![Said::Compacted(id)],
        (Some("response_item"), Some("message")) => {
            let words = words(&one["content"]);
            match one["role"].as_str() {
                Some("assistant") => vec![Said::Answer { id, text: words }],
                Some("user") if !words.starts_with("# AGENTS.md instructions") => clean(&words)
                    .map(|words| Said::Person(id, words))
                    .into_iter()
                    .collect(),
                _ => Vec::new(),
            }
        }
        (Some("response_item"), Some("reasoning")) => {
            let parts = one["summary"].as_array().into_iter().flatten();
            let parts: Vec<_> = parts.filter_map(|part| part["text"].as_str()).collect();
            vec![Said::Thought {
                id,
                text: parts.join("\n\n"),
            }]
        }
        (Some("response_item"), Some("function_call")) => {
            let input: Value = serde_json::from_str(&text(one, "arguments")).unwrap_or_default();
            // A command is a text, or a list of its words.
            let command = match &input["command"] {
                Value::Array(words) => {
                    let words: Vec<_> = words.iter().filter_map(Value::as_str).collect();
                    Some(words.join(" "))
                }
                _ => input["cmd"]
                    .as_str()
                    .or(input["command"].as_str())
                    .map(str::to_owned),
            };
            match command {
                Some(command) => vec![Said::Call {
                    id: text(one, "call_id"),
                    name: "Bash".into(),
                    input: json!({ "command": command }),
                }],
                None => vec![call(input)],
            }
        }
        (Some("response_item"), Some("custom_tool_call")) => vec![call(one["input"].clone())],
        (Some("response_item"), Some("function_call_output" | "custom_tool_call_output")) => {
            vec![Said::Result {
                id: text(one, "call_id"),
                failed: false,
                content: one["output"].clone(),
                extra: Value::Null,
            }]
        }
        _ => Vec::new(),
    }
}

fn read_copilot(line: &Value) -> Vec<Said> {
    let (one, id) = (&line["data"], text(line, "id"));
    match line["type"].as_str() {
        Some("user.message") => {
            let words = clean(&text(one, "content"));
            words
                .map(|words| Said::Person(id, words))
                .into_iter()
                .collect()
        }
        Some("assistant.message") => vec![Said::Answer {
            id,
            text: text(one, "content"),
        }],
        Some("tool.execution_start") => {
            let name = text(one, "toolName");
            let name = if matches!(&*name, "bash" | "powershell") {
                "Bash".into()
            } else {
                name
            };
            let input = one["arguments"].clone();
            vec![Said::Call {
                id: text(one, "toolCallId"),
                name,
                input,
            }]
        }
        Some("tool.execution_complete") => vec![Said::Result {
            id: text(one, "toolCallId"),
            failed: one["success"] == false,
            content: one["result"]["content"].clone(),
            extra: Value::Null,
        }],
        Some("session.shutdown") => vec![Said::End],
        _ => Vec::new(),
    }
}

fn read(agent: Agent, line: &Value, at: u64) -> Vec<Said> {
    match agent {
        Agent::Claude => read_claude(line),
        Agent::Codex => read_codex(line, at),
        Agent::Copilot => read_copilot(line),
    }
}

/// Whole lines with their places in the file. The first one of a part that begins inside a line is left out.
fn lines(bytes: &[u8], start: u64) -> impl Iterator<Item = (u64, &[u8])> {
    let skip = match bytes.iter().position(|byte| *byte == b'\n') {
        _ if start == 0 => 0,
        Some(place) => place + 1,
        None => bytes.len(),
    };
    let mut at = skip;
    std::iter::from_fn(move || {
        let end = at + bytes[at..].iter().position(|byte| *byte == b'\n')?;
        let line = (start + at as u64, &bytes[at..end]);
        at = end + 1;
        Some(line)
    })
}

fn first_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty());
    let line = line
        .unwrap_or_default()
        .trim_start_matches(['#', '*', '>', ' ']);
    match line.char_indices().nth(90) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line.to_owned(),
    }
}

/// What the list says about a file. `None` when nobody said anything in it, or when this app wrote it.
pub fn entry(agent: Agent, path: &Path) -> Option<Entry> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let (mut folder, mut branch, mut model) = (None, None, String::new());
    let (mut own, mut given, mut asked) = (String::new(), String::new(), None);
    let (mut first, mut last, mut ended) = (None, None, false);
    let mut native = match agent {
        Agent::Copilot => path.parent()?.file_name()?,
        _ => path.file_stem()?,
    }
    .to_string_lossy()
    .into_owned();
    let mut is_ours = false;
    let mut take = |bytes: &[u8], start: u64, is_head: bool| {
        for (at, line) in lines(bytes, start) {
            let Ok(line) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            is_ours |= line["entrypoint"] == "slop-factory";
            match line["type"].as_str() {
                Some("custom-title") => own = text(&line, "customTitle"),
                Some("ai-title") => given = text(&line, "aiTitle"),
                Some("session_meta") => {
                    let id = text(&line["payload"], "id");
                    if !id.is_empty() {
                        native = id;
                    }
                }
                _ => {}
            }
            let places = [
                &line["cwd"],
                &line["payload"]["cwd"],
                &line["data"]["context"]["cwd"],
            ];
            if folder.is_none() {
                folder = places
                    .iter()
                    .find_map(|place| place.as_str())
                    .map(str::to_owned);
            }
            if let Some(name) = line["gitBranch"]
                .as_str()
                .filter(|name| !matches!(*name, "" | "HEAD"))
            {
                branch = Some(name.to_owned());
            }
            let models = [
                &line["message"]["model"],
                &line["payload"]["model"],
                &line["data"]["model"],
            ];
            let named = models.iter().find_map(|model| model.as_str());
            if let Some(name) = named.filter(|name| !name.starts_with('<')) {
                name.clone_into(&mut model);
            }
            let when = line["timestamp"].as_str().and_then(time::millis);
            for said in read(agent, &line, at) {
                if first.is_none() && is_head {
                    first = when;
                }
                last = when.or(last);
                ended = matches!(said, Said::End);
                if let (Said::Person(_, words), true, true) = (said, asked.is_none(), is_head) {
                    asked = Some(words);
                }
            }
        }
    };
    let head = part(&mut file, 0, size.min(HEAD)).ok()?;
    take(&head, 0, true);
    if size > HEAD {
        let mut reach = TAIL;
        loop {
            let start = size.saturating_sub(reach).max(HEAD);
            let tail = part(&mut file, start, size).ok()?;
            let says = lines(&tail, start).any(|(at, line)| {
                let line = serde_json::from_slice::<Value>(line);
                line.is_ok_and(|line| !read(agent, &line, at).is_empty())
            });
            if says || start == HEAD || reach >= FARTHEST {
                take(&tail, start, false);
                break;
            }
            reach *= 4;
        }
    }
    let changed = file.metadata().ok()?.modified().ok()?;
    let changed = changed
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis();
    let last = last.or_else(|| i64::try_from(changed).ok())?;
    let titles = [
        own,
        given,
        asked.as_deref().map(first_line).unwrap_or_default(),
    ];
    let title = titles.into_iter().find(|title| !title.trim().is_empty())?;
    if is_ours {
        return None;
    }
    Some(Entry {
        agent,
        path: path.to_owned(),
        id: format!("{}{}:{native}", super::PREFIX, agent.key()),
        native,
        folder: folder?,
        title,
        model,
        branch,
        first: first.unwrap_or(last),
        last,
        ended,
    })
}

struct Call {
    name: String,
    input: Value,
    place: usize,
}

/// A conversation as the timeline shows it, from some place in the file on.
pub struct Reader {
    agent: Agent,
    path: PathBuf,
    thread: String,
    /// Up to where the file was read.
    end: u64,
    pub items: Vec<Value>,
    pub runs: Vec<Value>,
    calls: HashMap<String, Call>,
    changed: Vec<usize>,
    changed_runs: Vec<usize>,
}

fn shorten(fields: &mut Value) {
    match fields {
        Value::String(text) if text.len() > LONGEST => {
            let mut end = LONGEST;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            let end = text[..end].rfind('\n').unwrap_or(end);
            text.truncate(end);
            text.push_str("\n…");
        }
        Value::Array(all) => all.iter_mut().for_each(shorten),
        Value::Object(all) => all.values_mut().for_each(shorten),
        _ => {}
    }
}

impl Reader {
    fn new(entry: &Entry) -> Self {
        Reader {
            agent: entry.agent,
            path: entry.path.clone(),
            thread: entry.id.clone(),
            end: 0,
            items: Vec::new(),
            runs: Vec::new(),
            calls: HashMap::new(),
            changed: Vec::new(),
            changed_runs: Vec::new(),
        }
    }

    /// The entries before a place, or the last ones of all. Also gives where they begin.
    pub fn last(entry: &Entry, before: Option<u64>) -> Result<(Self, u64), Failure> {
        let mut file = File::open(&entry.path)?;
        let size = file.metadata()?.len();
        let end = before.unwrap_or(size).min(size);
        let mut reach = FIRST_PAGE;
        loop {
            let start = end.saturating_sub(reach);
            let bytes = part(&mut file, start, end)?;
            let mut reader = Reader::new(entry);
            let begin = lines(&bytes, start).next().map(|(at, _)| at);
            reader.end = start;
            for (at, line) in lines(&bytes, start) {
                reader.take(at, line);
                reader.end = at + line.len() as u64 + 1;
            }
            if reader.items.len() >= PAGE_ITEMS || start == 0 || reach >= FARTHEST_PAGE {
                reader.changed.clear();
                reader.changed_runs.clear();
                if before.is_some() || entry.ended {
                    reader.finish(None);
                }
                return Ok((
                    reader,
                    if start == 0 {
                        0
                    } else {
                        begin.unwrap_or(start)
                    },
                ));
            }
            reach *= 4;
        }
    }

    /// What was added to the file since, as the events of a thread.
    pub fn more(&mut self) -> std::io::Result<Vec<(&'static str, Value)>> {
        let mut file = File::open(&self.path)?;
        let size = file.metadata()?.len();
        if size > self.end {
            let start = self.end;
            let bytes = part(&mut file, start, size.min(start + FARTHEST_PAGE))?;
            // It begins with a whole line, as the last one ended here.
            for (at, line) in lines(&bytes, 0) {
                self.take(start + at, line);
                self.end = start + at + line.len() as u64 + 1;
            }
        }
        let (mut items, mut runs) = (
            std::mem::take(&mut self.changed),
            std::mem::take(&mut self.changed_runs),
        );
        items.sort_unstable();
        items.dedup();
        runs.sort_unstable();
        runs.dedup();
        let runs = runs
            .into_iter()
            .map(|at| ("run.updated", self.runs[at].clone()));
        let items = items
            .into_iter()
            .map(|at| ("turn-item.updated", self.items[at].clone()));
        Ok(runs.chain(items).collect())
    }

    /// The last run is over, and nothing in it goes on.
    fn finish(&mut self, when: Option<&str>) {
        let Some(at) = self.runs.len().checked_sub(1) else {
            return;
        };
        let run = &mut self.runs[at];
        if run["status"] == "running" {
            let last = self.items.last().map(|item| item["startedAt"].clone());
            run["status"] = json!("completed");
            run["completedAt"] = when.map_or(last.unwrap_or_default(), |when| json!(when));
            self.changed_runs.push(at);
        }
    }

    fn begin(&mut self, id: &str, when: &str) {
        self.finish(Some(when));
        self.changed_runs.push(self.runs.len());
        self.runs.push(json!({
            "id": format!("run:{id}"), "ordinal": self.runs.len() + 1, "status": "running",
            "userMessageId": id, "requestedAt": when, "startedAt": when,
        }));
    }

    fn put(
        &mut self,
        at: u64,
        id: &str,
        when: &str,
        kind: &str,
        status: &str,
        fields: &Value,
    ) -> usize {
        if self.runs.is_empty() {
            self.begin(&format!("before:{at}"), when);
        }
        let run = &self.runs[self.runs.len() - 1]["id"];
        let ordinal = at * 16 + self.items.len() as u64 % 16;
        let mut item = json!({
            "id": format!("{}:{id}", self.thread), "threadId": self.thread, "runId": run, "ordinal": ordinal,
            "status": status, "title": null, "startedAt": when, "updatedAt": when, "type": kind,
            "completedAt": (status != "running").then_some(when), "parentItemId": null,
        });
        crate::core::turn::merge(&mut item, fields);
        shorten(&mut item);
        self.changed.push(self.items.len());
        self.items.push(item);
        self.items.len() - 1
    }

    fn take(&mut self, at: u64, line: &[u8]) {
        let Ok(line) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        let when = text(&line, "timestamp");
        for said in read(self.agent, &line, at) {
            match said {
                Said::Person(id, words) => {
                    self.begin(&id, &when);
                    let fields = json!({
                        "messageId": id, "text": words, "inputIntent": "turn_start", "createdBy": "user",
                        "attachments": [],
                    });
                    self.put(at, &id, &when, "user_message", "completed", &fields);
                }
                Said::Answer { id, text } if !text.trim().is_empty() => {
                    let fields = json!({ "messageId": id, "text": text, "streaming": false });
                    self.put(at, &id, &when, "assistant_message", "completed", &fields);
                }
                Said::Thought { id, text } if !text.trim().is_empty() => {
                    let fields = json!({ "text": text, "streaming": false });
                    self.put(at, &id, &when, "reasoning", "completed", &fields);
                }
                Said::Answer { .. } | Said::Thought { .. } => {}
                Said::Call { id, name, input } => {
                    let (kind, fields) = tool_fields_of(&name, &input, "running", None);
                    let place = self.put(at, &id, &when, kind, "running", &fields);
                    self.calls.insert(id, Call { name, input, place });
                }
                Said::Result {
                    id,
                    failed,
                    content,
                    extra,
                } => {
                    // The call can be on the page before.
                    let Some(call) = self.calls.remove(&id) else {
                        continue;
                    };
                    let status = if failed { "failed" } else { "completed" };
                    let output = Some((&content, &extra));
                    let (_, mut fields) = tool_fields_of(&call.name, &call.input, status, output);
                    shorten(&mut fields);
                    let item = &mut self.items[call.place];
                    crate::core::turn::merge(item, &fields);
                    item["status"] = json!(status);
                    item["completedAt"] = json!(when);
                    if item["type"] == "dynamic_tool" && item["output"].is_null() {
                        item["output"] = json!(content_text(&content));
                    }
                    self.changed.push(call.place);
                }
                Said::Compacted(id) => {
                    let fields = json!({ "title": "Context compacted" });
                    self.put(at, &id, &when, "compaction", "completed", &fields);
                }
                Said::End => self.finish(Some(&when)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn file(lines: &[Value]) -> PathBuf {
        let folder = std::env::temp_dir().join(time::uuid());
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("session.jsonl");
        let lines: Vec<String> = lines.iter().map(Value::to_string).collect();
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        path
    }

    fn person(id: &str, content: Value) -> Value {
        json!({ "type": "user", "uuid": id, "cwd": "/w", "timestamp": "2026-12-30T10:00:00.000Z",
            "message": { "content": content } })
    }

    fn agent(id: &str, block: Value, stop: Value) -> Value {
        json!({ "type": "assistant", "uuid": id, "timestamp": "2026-12-30T10:00:05.000Z",
            "message": { "model": "claude-x", "stop_reason": stop, "content": [block] } })
    }

    fn kinds(items: &[Value]) -> Vec<&str> {
        items
            .iter()
            .map(|item| item["type"].as_str().unwrap())
            .collect()
    }

    #[test]
    fn a_conversation_of_claude_goes_on_while_it_is_open() {
        let call =
            json!({ "type": "tool_use", "id": "t1", "name": "Bash", "input": { "command": "ls" } });
        let path = file(&[
            json!({ "type": "ai-title", "aiTitle": "A look around" }),
            person(
                "u0",
                json!("<command-name>/clear</command-name><command-args></command-args>"),
            ),
            person(
                "u1",
                json!("<system-reminder>no</system-reminder>What is here?"),
            ),
            agent(
                "a1",
                json!({ "type": "thinking", "thinking": "" }),
                Value::Null,
            ),
            agent("a2", call, json!("tool_use")),
        ]);
        let entry = entry(Agent::Claude, &path).unwrap();
        assert_eq!(
            (entry.title.as_str(), entry.folder.as_str()),
            ("A look around", "/w")
        );
        assert!(!entry.ended);
        let (mut reader, start) = Reader::last(&entry, None).unwrap();
        assert_eq!(start, 0);
        assert_eq!(
            kinds(&reader.items),
            ["user_message", "user_message", "command_execution"]
        );
        assert_eq!(reader.items[0]["text"], "/clear");
        assert_eq!(reader.items[1]["text"], "What is here?");
        assert_eq!(reader.runs[1]["status"], "running");
        assert!(reader.more().unwrap().is_empty());

        let result = json!([{ "type": "tool_result", "tool_use_id": "t1", "content": "a.txt" }]);
        let mut open = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        writeln!(open, "{}", person("u2", result)).unwrap();
        // Half a line waits for its end.
        let end = agent(
            "a3",
            json!({ "type": "text", "text": "One file." }),
            json!("end_turn"),
        )
        .to_string();
        write!(open, "{}", &end[..40]).unwrap();
        let events = reader.more().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(
            (&events[0].1["output"], &events[0].1["status"]),
            (&json!("a.txt"), &json!("completed"))
        );
        writeln!(open, "{}", &end[40..]).unwrap();
        let events = reader.more().unwrap();
        let names: Vec<_> = events.iter().map(|(kind, _)| *kind).collect();
        assert_eq!(names, ["run.updated", "turn-item.updated"]);
        assert_eq!(events[0].1["status"], "completed");
        assert_eq!(events[1].1["text"], "One file.");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_long_conversation_comes_in_pages() {
        let filler = "x".repeat(20_000);
        let lines: Vec<Value> = (0..400)
            .map(|at| {
                let text = json!({ "type": "text", "text": format!("{at} {filler}") });
                if at == 0 {
                    person("u", json!("Go"))
                } else {
                    agent(&format!("a{at}"), text, Value::Null)
                }
            })
            .collect();
        let path = file(&lines);
        let entry = entry(Agent::Claude, &path).unwrap();
        assert_eq!(
            (entry.title.as_str(), entry.model.as_str()),
            ("Go", "claude-x")
        );
        let (last, mut start) = Reader::last(&entry, None).unwrap();
        let mut ids: Vec<Value> = last.items.iter().map(|item| item["id"].clone()).collect();
        assert!(ids.len() >= PAGE_ITEMS && ids.len() < 400);
        while start > 0 {
            let (page, begin) = Reader::last(&entry, Some(start)).unwrap();
            assert!(begin < start);
            ids.splice(0..0, page.items.iter().map(|item| item["id"].clone()));
            start = begin;
        }
        let unique: std::collections::HashSet<String> = ids.iter().map(Value::to_string).collect();
        assert_eq!(
            (ids.len(), unique.len()),
            (400, 400),
            "each entry is on one page"
        );
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn reads_codex_and_copilot_too() {
        let at = |kind: &str, payload: Value| json!({ "timestamp": "2026-12-30T10:00:00Z", "type": kind, "payload": payload });
        let said = |role: &str, text: &str| json!({ "type": "message", "role": role, "content": [{ "type": "input_text", "text": text }] });
        let path = file(&[
            at("session_meta", json!({ "id": "c-1", "cwd": "/w" })),
            at(
                "response_item",
                said("user", "<environment_context>x</environment_context>"),
            ),
            at("response_item", said("user", "Count them")),
            at(
                "response_item",
                json!({ "type": "function_call", "name": "shell", "call_id": "k",
                "arguments": "{\"command\":[\"wc\",\"-l\"]}" }),
            ),
            at(
                "response_item",
                json!({ "type": "function_call_output", "call_id": "k", "output": "3" }),
            ),
            at("response_item", said("assistant", "Three.")),
            at("event_msg", json!({ "type": "task_complete" })),
        ]);
        let codex = entry(Agent::Codex, &path).unwrap();
        assert_eq!(
            (codex.native.as_str(), codex.title.as_str(), codex.ended),
            ("c-1", "Count them", true)
        );
        let (reader, _) = Reader::last(&codex, None).unwrap();
        assert_eq!(
            kinds(&reader.items),
            ["user_message", "command_execution", "assistant_message"]
        );
        assert_eq!(
            (&reader.items[1]["input"], &reader.items[1]["output"]),
            (&json!("wc -l"), &json!("3"))
        );

        let at = |kind: &str, data: Value| json!({ "id": kind, "timestamp": "2026-12-30T10:00:00Z", "type": kind, "data": data });
        let path = file(&[
            at("session.start", json!({ "context": { "cwd": "/w" } })),
            at("user.message", json!({ "content": "Explain it" })),
            at(
                "tool.execution_start",
                json!({ "toolCallId": "k", "toolName": "view", "arguments": { "path": "a" } }),
            ),
            at(
                "tool.execution_complete",
                json!({ "toolCallId": "k", "success": true, "result": { "content": "b" } }),
            ),
            at(
                "assistant.message",
                json!({ "content": "It is b.", "model": "m" }),
            ),
        ]);
        let copilot = entry(Agent::Copilot, &path).unwrap();
        assert_eq!(
            (copilot.title.as_str(), copilot.model.as_str()),
            ("Explain it", "m")
        );
        let (reader, _) = Reader::last(&copilot, None).unwrap();
        assert_eq!(
            kinds(&reader.items),
            ["user_message", "dynamic_tool", "assistant_message"]
        );
        assert_eq!(reader.items[1]["output"], "b");
    }
}
