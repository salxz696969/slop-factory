//! The owner's own record of what they do in the app, and their ideas for it. Plain files beside
//! `settings.json`, in the form of `packages/shared/src/activityLog.ts`. They stay on this
//! computer: nothing here is printed, not even in an error. Only `tips.rs` uses the log for something else: how
//! often commands were used goes to a small model of the owner's own account.

use crate::App;
use crate::db::Failure;
use crate::registry::{Http, Registry};
use crate::time;
use crate::tips;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::MethodFilter;
use regex::Regex;
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

const MOST_BODY: usize = 256 * 1024;
const MOST_EVENTS: usize = 50_000;
const LONGEST_IDEA: usize = 10_000;

const INTRO: &str = "# Ideas\n\nWritten in Slop Factory with Alt+N, each with its project. A tick means it is done.\n";
/// Older ideas have the page they were written on in the place of a project.
const PAGES: [&str; 4] = ["activity", "settings", "usage", "t3 code updates"];

/// One writer at a time, so that two windows never mix their lines.
#[derive(Default)]
struct Files(Mutex<Option<IdeaUndo>>);

struct IdeaUndo {
    before: String,
    after: String,
}

pub fn register(registry: &mut Registry) {
    registry.share(Arc::new(Files::default()));
    // The scope that decides who may enter, so a client that was let in for less cannot read this.
    registry.route(
        MethodFilter::POST,
        "/api/activity",
        Some("access:write"),
        |http| answer(http, is_request),
    );
    // A phone is let in without the rights above. It gets the ideas, and never the log.
    registry.route(
        MethodFilter::POST,
        "/api/ideas",
        Some("orchestration:operate"),
        |http| answer(http, |asked| is_about_ideas(asked) && is_request(asked)),
    );
}

fn is_about_ideas(asked: &Value) -> bool {
    let op = asked["op"].as_str().unwrap_or_default();
    op == "ideas" || op.starts_with("idea.")
}

async fn answer(http: Http, may_ask: fn(&Value) -> bool) -> Response {
    // A page on another local port shares the cookie. Asking for JSON makes its browser ask first.
    let kind = http.request.headers().get("content-type");
    if !kind.is_some_and(|kind| kind.as_bytes().starts_with(b"application/json")) {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }
    let body = axum::body::to_bytes(http.request.into_body(), MOST_BODY).await;
    let asked = body
        .ok()
        .and_then(|body| serde_json::from_slice(&body).ok());
    let Some(asked) = asked.filter(may_ask) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let now = http.app.db.read(|tx| {
        // SQLite knows the time zone of the computer.
        Ok(tx.query_row(
            "SELECT strftime('%Y-%m-%d %H:%M', 'now', 'localtime')",
            [],
            |row| row.get::<_, String>(0),
        )?)
    });
    let Ok(now) = now.await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let (folder, files) = (
        http.app.identity.data_dir.clone(),
        http.app.shared::<Files>(),
    );
    if asked["op"] == "tips" && asked["ask"] == true {
        // Its answer is there the next time that a window looks.
        tokio::spawn(tips::ask_if_due(http.app.clone(), asked["keys"].clone()));
    }
    let done = tokio::task::spawn_blocking(move || {
        let mut undo = files.0.lock().unwrap_or_else(|held| held.into_inner());
        if is_about_ideas(&asked) {
            ideas_request(&folder, &asked, &now, &mut undo)
        } else {
            carry_out(&folder, &asked, &now)
        }
    });
    match done.await {
        Ok(Ok(answer)) => axum::Json(answer).into_response(),
        _ => {
            eprintln!("an activity request failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

fn ideas_request(
    folder: &Path,
    asked: &Value,
    now: &str,
    undo: &mut Option<IdeaUndo>,
) -> std::io::Result<Value> {
    let file = folder.join("ideas.md");
    let before = read_ideas(&file)?.unwrap_or_default();
    // External edits take precedence over the version recorded for Undo.
    if undo.as_ref().is_some_and(|last| last.after != before) {
        *undo = None;
    }
    if asked["op"] == "idea.undo" {
        if let Some(last) = undo.as_ref() {
            replace(&file, last.before.as_bytes())?;
            let restored = listed(&last.before);
            *undo = None;
            return Ok(json!({ "ideas": restored, "canUndo": false }));
        }
        return Ok(json!({ "ideas": listed(&before), "canUndo": false }));
    }
    if asked["op"] == "ideas" {
        return Ok(json!({ "ideas": listed(&before), "canUndo": undo.is_some() }));
    }
    let mut answer = carry_out(folder, asked, now)?;
    let after = read_ideas(&file)?.unwrap_or_default();
    if asked["op"] == "idea.edit" {
        answer["editSaved"] = json!(
            split(&before)
                .iter()
                .any(|(idea, source)| *idea && asked["source"] == *source)
        );
    }
    if before != after {
        *undo = Some(IdeaUndo { before, after });
    }
    answer["canUndo"] = json!(undo.is_some());
    Ok(answer)
}

fn carry_out(folder: &Path, asked: &Value, now: &str) -> std::io::Result<Value> {
    let text = |name: &str| asked[name].as_str().unwrap_or_default();
    let ideas = folder.join("ideas.md");
    match text("op") {
        "log" => {
            append(
                folder,
                asked["events"].as_array().map_or(&[], Vec::as_slice),
            )?;
            Ok(json!({}))
        }
        "read" => Ok(json!({ "events": read(folder, text("since"))? })),
        "tips" => tips::read(folder, time::now_ms()),
        "clear" => {
            for file in months(folder)? {
                std::fs::remove_file(file)?;
            }
            tips::forget(folder);
            Ok(json!({}))
        }
        "idea.add" => add_idea(&ideas, text("text"), asked["where"].as_str(), now),
        "idea.done" => {
            let tick = if asked["done"] == true {
                "- [x]"
            } else {
                "- [ ]"
            };
            change_idea(&ideas, text("source"), |idea| {
                format!("{tick}{}", &idea[5..])
            })
        }
        "idea.delete" => change_idea(&ideas, text("source"), |_| String::new()),
        "idea.edit" => change_idea(&ideas, text("source"), |source| {
            edited_idea(source, text("text"))
        }),
        "idea.done_many" => {
            let known = read_ideas(&ideas)?.unwrap_or_default();
            let selected = asked["sources"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            let mut next = String::with_capacity(known.len());
            for (idea, source) in split(&known) {
                if idea
                    && source.starts_with("- [ ]")
                    && selected.iter().any(|value| value == source)
                {
                    next.push_str("- [x]");
                    next.push_str(&source[5..]);
                } else {
                    next.push_str(source);
                }
            }
            if next != known {
                replace(&ideas, next.as_bytes())?;
            }
            Ok(json!({ "ideas": listed(&next) }))
        }
        _ => Ok(json!({ "ideas": listed(&read_ideas(&ideas)?.unwrap_or_default()) })),
    }
}

// --- What a request may hold. Free text has no field to go in. ---

fn is_request(asked: &Value) -> bool {
    let text = |name: &str| asked[name].as_str();
    let source = || text("source").is_some_and(|source| length(source) <= LONGEST_IDEA * 4);
    match text("op").unwrap_or_default() {
        "log" => asked["events"]
            .as_array()
            .is_some_and(|all| all.len() <= 200 && all.iter().all(is_event)),
        "read" => text("since").is_some_and(is_time),
        "clear" | "ideas" | "idea.undo" => true,
        "tips" => asked["ask"].is_boolean() && tips::is_keys(&asked["keys"]),
        "idea.add" => {
            text("text").is_some_and(|text| length(text) <= LONGEST_IDEA && !text.trim().is_empty())
                && is_name(&asked["where"])
        }
        "idea.done" => source() && asked["done"].is_boolean(),
        "idea.delete" => source(),
        "idea.edit" => {
            source()
                && text("text")
                    .is_some_and(|text| length(text) <= LONGEST_IDEA && !text.trim().is_empty())
        }
        "idea.done_many" => asked["sources"].as_array().is_some_and(|all| {
            !all.is_empty()
                && all.iter().all(|value| {
                    value
                        .as_str()
                        .is_some_and(|source| length(source) <= LONGEST_IDEA * 4)
                })
        }),
        _ => false,
    }
}

fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

fn is_time(text: &str) -> bool {
    static TIME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d{1,3})?Z$").expect("a valid pattern")
    });
    text.is_ascii() && TIME.is_match(text)
}

fn is_word(text: &str) -> bool {
    let letter = |byte: u8| byte.is_ascii_alphanumeric() || b"_.:+-".contains(&byte);
    (1..=80).contains(&text.len()) && text.bytes().all(letter)
}

fn is_host(text: &str) -> bool {
    let address = |text: &str| {
        text.bytes()
            .all(|byte| byte.is_ascii_hexdigit() || b":.".contains(&byte))
    };
    let inside = text
        .strip_prefix('[')
        .and_then(|text| text.strip_suffix(']'));
    let plain = |letter: char| letter.is_alphanumeric() || "._-".contains(letter);
    !text.is_empty()
        && length(text) <= 253
        && inside.map_or(text.chars().all(plain), |inside| {
            !inside.is_empty() && address(inside)
        })
}

/// A name that may be left out.
fn is_name(value: &Value) -> bool {
    value.is_null() || value.as_str().is_some_and(|name| length(name) <= 200)
}

fn is_event(event: &Value) -> bool {
    let text = |name: &str| event[name].as_str();
    let has = |name: &str, most: usize| text(name).is_some_and(|text| length(text) <= most);
    let seconds = || {
        event["seconds"]
            .as_u64()
            .is_some_and(|seconds| seconds <= 7 * 86_400)
    };
    let word = |name: &str| event[name].is_null() || text(name).is_some_and(is_word);
    let place = is_name(&event["project"]) && is_name(&event["threadId"]);
    let one_of = |name: &str, all: &[&str]| text(name).is_some_and(|text| all.contains(&text));
    let fields: &[&str] = match text("type").unwrap_or_default() {
        "app" if one_of("state", &["opened", "closed"]) => &["state"],
        "idle" if seconds() => &["seconds"],
        "time" if seconds() && word("page") && word("panel") => {
            &["project", "threadId", "page", "panel", "seconds"]
        }
        "message" if has("model", 200) && has("account", 200) => {
            &["project", "threadId", "model", "account"]
        }
        "thread"
            if one_of(
                "action",
                &["created", "finished", "failed", "stopped", "archived"],
            ) =>
        {
            &["project", "threadId", "action"]
        }
        "command"
            if text("name").is_some_and(is_word)
                && (event["keys"].is_null() || has("keys", 40)) =>
        {
            &["name", "keys"]
        }
        "file" if has("path", 400) => &["project", "threadId", "path"],
        "site" if text("host").is_some_and(is_host) => &["project", "threadId", "host"],
        _ => return false,
    };
    // Anything else could carry what was typed.
    let known =
        |name: &String| ["at", "type"].contains(&name.as_str()) || fields.contains(&name.as_str());
    place
        && text("at").is_some_and(is_time)
        && event
            .as_object()
            .is_some_and(|event| event.keys().all(known))
}

// --- The log: one line for each event, one file for each month. ---

fn months(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(folder.join("activity")) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let month = name.to_str().and_then(|name| name.strip_suffix(".ndjson"));
        if month.is_some_and(|month| is_time(&format!("{month}-01T00:00:00Z"))) {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

/// Only for this person, where the system knows such a thing. On Windows the home folder is.
fn private(options: &mut std::fs::OpenOptions) -> &mut std::fs::OpenOptions {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options
}

pub fn append(folder: &Path, events: &[Value]) -> std::io::Result<()> {
    if events.is_empty() {
        return Ok(());
    }
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(folder.join("activity"))?;
    let mut lines = std::collections::BTreeMap::<&str, String>::new();
    for event in events {
        let month = &event["at"].as_str().unwrap_or_default()[..7];
        let lines = lines.entry(month).or_default();
        lines.push_str(&event.to_string());
        lines.push('\n');
    }
    for (month, lines) in lines {
        let file = folder.join("activity").join(format!("{month}.ndjson"));
        private(std::fs::OpenOptions::new().append(true).create(true))
            .open(file)?
            .write_all(lines.as_bytes())?;
    }
    Ok(())
}

pub fn read(folder: &Path, since: &str) -> std::io::Result<Vec<Value>> {
    let mut events = Vec::new();
    for file in months(folder)? {
        if file.file_stem().and_then(|name| name.to_str()) < Some(&since[..7]) {
            continue;
        }
        let text = String::from_utf8_lossy(&std::fs::read(file)?).into_owned();
        // A line cut short by a crash, or one a person changed, must not hide the others.
        let lines = text
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok());
        events.extend(lines.filter(|event| is_event(event) && event["at"].as_str() >= Some(since)));
    }
    let too_many = events.len().saturating_sub(MOST_EVENTS);
    events.drain(..too_many);
    Ok(events)
}

// --- The ideas. People and agents change the file too, so it is read again for every change. ---

fn read_ideas(file: &Path) -> std::io::Result<Option<String>> {
    match std::fs::read(file) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        // A file that is not text is never replaced.
        read => String::from_utf8(read?)
            .map(Some)
            .map_err(|_| std::io::ErrorKind::InvalidData.into()),
    }
}

/// The file in parts, with `true` for each part that is an idea. Together they are the whole file.
fn split(file: &str) -> Vec<(bool, &str)> {
    let lines: Vec<&str> = file.split_inclusive('\n').collect();
    let is_start = |line: &str| {
        ["- [ ]", "- [x]", "- [X]"]
            .iter()
            .any(|start| line.starts_with(start))
    };
    let (mut parts, mut index, mut at) = (Vec::new(), 0, 0);
    while index < lines.len() {
        let start = is_start(lines[index]);
        let mut end = index + 1;
        if start {
            // Indented lines continue the idea; blank ones do too when an indented line follows.
            for (next, line) in lines.iter().enumerate().skip(end) {
                if line.trim().is_empty() {
                    continue;
                }
                if !line.starts_with(char::is_whitespace) {
                    break;
                }
                end = next + 1;
            }
        }
        let size: usize = lines[index..end].iter().map(|line| line.len()).sum();
        parts.push((start, &file[at..at + size]));
        (index, at) = (end, at + size);
    }
    parts
}

static WRITTEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^_([0-9]{4}-[0-9]{2}-[0-9]{2}.*)_$").expect("a valid pattern"));

fn listed(file: &str) -> Vec<Value> {
    let ideas = split(file).into_iter().filter(|(idea, _)| *idea);
    ideas
        .map(|(_, source)| {
            let mut lines: Vec<String> = source
                .split('\n')
                .enumerate()
                .map(|(index, line)| {
                    let line = line.strip_suffix('\r').unwrap_or(line);
                    if index > 0 {
                        return line.chars().skip(2).collect();
                    }
                    let first = &line[5..];
                    first.strip_prefix(' ').unwrap_or(first).to_owned()
                })
                .collect();
            while lines.len() > 1 && lines.last().is_some_and(String::is_empty) {
                lines.pop();
            }
            let last = lines.last().filter(|_| lines.len() > 1);
            let written = last
                .and_then(|line| WRITTEN.captures(line))
                .map(|found| found[1].to_owned());
            if written.is_some() {
                lines.pop();
            }
            let done = !source.starts_with("- [ ]");
            let place = written.as_deref().and_then(|written| written.split_once(", in "));
            let project = place.map(|(_, place)| place).filter(|place| !PAGES.contains(place));
            let project = project.map(|place| if place == "My laptop" { "Home" } else { place });
            json!({ "source": source, "text": lines.join("\n"), "done": done, "written": written, "project": project })
        })
        .collect()
}

fn edited_idea(source: &str, text: &str) -> String {
    let newline = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let metadata = source.lines().last().filter(|line| {
        line.strip_prefix("  ")
            .is_some_and(|line| WRITTEN.is_match(line))
    });
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = text.trim().split('\n');
    let mut idea = format!(
        "{} {}{newline}",
        &source[..5],
        lines.next().unwrap_or_default()
    );
    for line in lines {
        idea.push_str("  ");
        idea.push_str(line);
        idea.push_str(newline);
    }
    if let Some(line) = metadata {
        idea.push_str(line);
        idea.push_str(newline);
    }
    idea
}

fn add_idea(file: &Path, text: &str, place: Option<&str>, now: &str) -> std::io::Result<Value> {
    let saved = read_ideas(file)?;
    let text = text.replace("\r\n", "\n");
    let mut lines = text.trim().split('\n');
    let mut idea = format!("- [ ] {}\n", lines.next().unwrap_or_default());
    let place = place.map(|place| place.split_whitespace().collect::<Vec<_>>().join(" "));
    let place = place
        .filter(|place| !place.is_empty())
        .map(|place| format!(", in {place}"));
    let written = format!("_{now}{}_", place.unwrap_or_default());
    for line in lines.chain([written.as_str()]) {
        idea += &if line.is_empty() {
            "\n".to_owned()
        } else {
            format!("  {line}\n")
        };
    }
    let known = saved.as_deref().unwrap_or_default();
    // The same words in the same minute are one press of Enter that arrived twice.
    if split(known).iter().any(|(_, source)| *source == idea) {
        return Ok(json!({ "ideas": listed(known) }));
    }
    let before = match known {
        "" => format!("{INTRO}\n"),
        known if known.ends_with('\n') => String::new(),
        _ => "\n".to_owned(),
    };
    // Added at the end, so an edit made to the file at the same moment is not overwritten.
    private(std::fs::OpenOptions::new().append(true).create(true))
        .open(file)?
        .write_all(format!("{before}{idea}").as_bytes())?;
    Ok(json!({ "ideas": listed(&read_ideas(file)?.unwrap_or_default()) }))
}

/// Changes one idea and leaves every other line as it is. An idea that is not there any more
/// changes nothing; the answer shows the list as it is now.
fn change_idea(
    file: &Path,
    source: &str,
    change: impl Fn(&str) -> String,
) -> std::io::Result<Value> {
    let known = read_ideas(file)?.unwrap_or_default();
    let mut parts = split(&known);
    let found = parts
        .iter()
        .position(|(idea, part)| *idea && *part == source);
    let Some(found) = found else {
        return Ok(json!({ "ideas": listed(&known) }));
    };
    let changed = change(parts[found].1);
    parts[found].1 = &changed;
    let next: String = parts.iter().map(|(_, part)| *part).collect();
    if next != known {
        replace(file, next.as_bytes())?;
    }
    Ok(json!({ "ideas": listed(&next) }))
}

/// A new file takes the place of the old one, so a crash leaves one of the two and never a half.
pub fn replace(file: &Path, contents: &[u8]) -> std::io::Result<()> {
    // The owner may keep the real file elsewhere and link to it.
    let file = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_owned());
    let new = file.with_extension(format!("{}.tmp", time::uuid()));
    let written = private(std::fs::OpenOptions::new().write(true).create_new(true))
        .open(&new)
        .and_then(|mut file| file.write_all(contents).and_then(|()| file.sync_all()))
        .and_then(|()| std::fs::rename(&new, &file));
    if written.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    written
}

// --- What threads do, whichever window or agent did it. ---

/// Logs threads as they are created, finished and archived, until the server stops.
pub async fn follow_threads(app: App) {
    let mut newest = app.db.events();
    let mut seen = *newest.borrow_and_update();
    let since = time::now();
    let mut ended = std::collections::HashMap::new();
    while newest.changed().await.is_ok() {
        let now = *newest.borrow_and_update();
        let after = std::mem::replace(&mut seen, now);
        let found = match app.db.read(move |tx| happened(tx, after, now)).await {
            Ok(found) => found,
            Err(_) => continue,
        };
        let events: Vec<Value> = found
            .into_iter()
            .filter(|(run, at, event)| {
                // An ended run is written again later, such as after a restart.
                let thread = event["threadId"].as_str().unwrap_or_default().to_owned();
                run.as_ref().is_none_or(|run| {
                    *at >= since && ended.insert(thread, run.clone()).as_ref() != Some(run)
                })
            })
            .map(|(_, _, event)| event)
            .collect();
        if events.is_empty() {
            continue;
        }
        let (folder, files) = (app.identity.data_dir.clone(), app.shared::<Files>());
        let stored = tokio::task::spawn_blocking(move || {
            let _held = files.0.lock().unwrap_or_else(|held| held.into_inner());
            append(&folder, &events)
        });
        if !matches!(stored.await, Ok(Ok(()))) {
            eprintln!("the activity of a thread could not be written down");
        }
    }
}

/// The run that ended, if it is one, with when, and what to write down.
type Happened = (Option<String>, String, Value);

fn happened(tx: &rusqlite::Connection, after: i64, now: i64) -> Result<Vec<Happened>, Failure> {
    // Side work of an agent is not something the person did.
    let mut statement = tx.prepare_cached(
        "SELECT e.event_type, e.occurred_at, e.stream_id, p.title,
           json_extract(e.payload_json, '$.id'), json_extract(e.payload_json, '$.status'),
           json_extract(e.payload_json, '$.completedAt')
         FROM orchestration_events e
         JOIN orchestration_v2_projection_threads t ON t.thread_id = e.stream_id
         LEFT JOIN projection_projects p ON p.project_id = t.project_id
         WHERE e.sequence > ?1 AND e.sequence <= ?2
           AND e.event_type IN ('thread.created', 'thread.settled', 'thread.archived', 'run.updated')
           AND (e.event_type <> 'run.updated' OR (json_extract(e.payload_json, '$.startedAt') IS NOT NULL
             AND json_extract(e.payload_json, '$.completedAt') IS NOT NULL))
           AND coalesce(json_extract(t.payload_json, '$.lineage.relationshipToParent'), '') <> 'subagent'
         ORDER BY e.sequence",
    )?;
    let mut rows = statement.query([after, now])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let (kind, at, thread): (String, String, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
        let status: Option<String> = row.get(5)?;
        let run = kind == "run.updated";
        let action = match (kind.as_str(), status.as_deref()) {
            ("thread.created", _) => "created",
            ("run.updated", Some("completed")) => "finished",
            ("run.updated", Some("failed")) => "failed",
            ("run.updated", Some("interrupted")) => "stopped",
            ("run.updated", _) => continue,
            _ => "archived",
        };
        let mut event = json!({ "at": at, "type": "thread" });
        if let Some(project) = row.get::<_, Option<String>>(3)? {
            event["project"] = project.chars().take(200).collect::<String>().into();
        }
        event["threadId"] = thread.into();
        event["action"] = action.into();
        let id = if run { row.get(4)? } else { None };
        let ended = if run { row.get(6)? } else { at };
        out.push((id, ended, event));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let folder = std::env::temp_dir().join(time::uuid());
        std::fs::create_dir(&folder).unwrap();
        folder
    }

    #[test]
    fn edits_and_batch_completion_are_undone_without_losing_idea_metadata() {
        let folder = folder();
        let file = folder.join("ideas.md");
        let day = "2026-01-02 03:04";
        add_idea(&file, "One", Some("Project"), day).unwrap();
        let ideas = add_idea(&file, "Two", Some("Project"), day).unwrap();
        let before = read_ideas(&file).unwrap().unwrap();
        let mut undo = None;
        let edit = json!({ "op": "idea.edit", "source": ideas["ideas"][0]["source"], "text": "First\nSecond" });
        let edited = ideas_request(&folder, &edit, day, &mut undo).unwrap();
        assert_eq!(edited["ideas"][0]["text"], "First\nSecond");
        assert_eq!(
            edited["ideas"][0]["written"],
            "2026-01-02 03:04, in Project"
        );
        let undo_request = json!({ "op": "idea.undo" });
        ideas_request(&folder, &undo_request, day, &mut undo).unwrap();
        let sources: Vec<_> = split(&before)
            .into_iter()
            .filter_map(|(idea, source)| idea.then_some(source))
            .collect();
        let done_request = json!({ "op": "idea.done_many", "sources": sources });
        let done = ideas_request(&folder, &done_request, day, &mut undo).unwrap();
        assert!(
            done["ideas"]
                .as_array()
                .unwrap()
                .iter()
                .all(|idea| idea["done"] == true)
        );
        ideas_request(&folder, &undo_request, day, &mut undo).unwrap();
        assert_eq!(read_ideas(&file).unwrap().unwrap(), before);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn keeps_every_other_line_of_the_ideas() {
        let folder = folder();
        let file = folder.join("ideas.md");
        let day = "2026-01-02 03:04";
        add_idea(&file, " one\r\n\r\nmore ", Some("My  laptop"), day).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(
            text,
            format!("{INTRO}\n- [ ] one\n\n  more\n  _2026-01-02 03:04, in My laptop_\n")
        );
        std::fs::write(
            &file,
            format!("{text}Words of a person\r\n- [X] two\r\n   deeper\r\n\r\nend"),
        )
        .unwrap();
        let ideas = listed(&read_ideas(&file).unwrap().unwrap());
        assert_eq!(ideas[0]["text"], "one\n\nmore");
        assert_eq!(ideas[0]["written"], "2026-01-02 03:04, in My laptop");
        assert_eq!(
            (&ideas[0]["project"], &ideas[1]["project"]),
            (&json!("Home"), &Value::Null)
        );
        assert_eq!(
            (&ideas[1]["text"], &ideas[1]["done"]),
            (&json!("two\n deeper"), &json!(true))
        );
        let source = ideas[0]["source"].as_str().unwrap();
        let again = add_idea(&file, "one\n\nmore", Some("My laptop"), day).unwrap();
        assert_eq!(again["ideas"].as_array().unwrap().len(), 2);
        change_idea(&file, source, |idea| format!("- [x]{}", &idea[5..])).unwrap();
        change_idea(&file, "- [ ] not there", |_| String::new()).unwrap();
        let now = std::fs::read_to_string(&file).unwrap();
        assert_eq!(
            now,
            format!("{text}Words of a person\r\n- [X] two\r\n   deeper\r\n\r\nend")
                .replace("- [ ] one", "- [x] one")
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn takes_only_events_without_free_text() {
        let at = "2026-01-02T03:04:05.678Z";
        assert!(is_event(
            &json!({ "at": at, "type": "site", "host": "example.com" })
        ));
        assert!(is_event(
            &json!({ "at": at, "type": "command", "name": "chat.new", "keys": "Ctrl+N" })
        ));
        assert!(!is_event(
            &json!({ "at": at, "type": "site", "host": "example.com/secret" })
        ));
        assert!(!is_event(
            &json!({ "at": at, "type": "app", "state": "opened", "text": "typed" })
        ));
        assert!(!is_event(
            &json!({ "at": "today", "type": "app", "state": "opened" })
        ));
        assert!(!is_request(&json!({ "op": "idea.add", "text": " \n" })));
        assert!(
            is_about_ideas(&json!({ "op": "ideas" }))
                && is_about_ideas(&json!({ "op": "idea.add" }))
        );
        assert!(
            !is_about_ideas(&json!({ "op": "read" })) && !is_about_ideas(&json!({ "op": "clear" }))
        );
    }

    #[test]
    fn reads_the_log_from_a_moment() {
        let folder = folder();
        let event = |at: &str| json!({ "at": at, "type": "app", "state": "opened" });
        let (old, new) = (event("2026-01-31T00:00:00Z"), event("2026-02-01T00:00:00Z"));
        append(&folder, &[old.clone(), new.clone()]).unwrap();
        let file = folder.join("activity/2026-02.ndjson");
        std::fs::OpenOptions::new()
            .append(true)
            .open(file)
            .unwrap()
            .write_all(b"{\"cut\n")
            .unwrap();
        assert_eq!(
            read(&folder, "2026-01-31T12:00:00Z").unwrap(),
            std::slice::from_ref(&new)
        );
        assert_eq!(read(&folder, "2026-01-01T00:00:00Z").unwrap(), [old, new]);
        carry_out(&folder, &json!({ "op": "clear" }), "").unwrap();
        assert!(read(&folder, "2026-01-01T00:00:00Z").unwrap().is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
