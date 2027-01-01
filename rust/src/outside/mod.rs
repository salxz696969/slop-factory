//! Conversations of agents that this app did not start, such as Claude Code in a terminal. With the setting
//! `outsideChats` they are in the thread list too, by their folders. Their files are only read, never changed: a
//! message to one starts a thread of this app that goes on from a copy.

mod read;

use crate::App;
use crate::core::accounts;
use crate::db::Failure;
use crate::registry::Registry;
use crate::rpc::Reply;
use crate::time;
use read::{Agent, Entry, Reader};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

const PREFIX: &str = "outside:";
/// How often the folders are looked at while an app shows the list, and the file of an open conversation.
const LOOK: Duration = Duration::from_secs(4);
const FOLLOW: Duration = Duration::from_secs(1);
/// An answer that did not end counts as in progress for so long after the last word, in milliseconds.
const QUIET: i64 = 5 * 60_000;

type Known = HashMap<PathBuf, (u64, Option<SystemTime>, Option<Arc<Entry>>)>;

/// What was read of the files, so that an unchanged one is not read again.
#[derive(Default)]
pub struct Outside {
    known: Mutex<Known>,
}

pub fn register(registry: &mut Registry) {
    registry.share(Arc::new(Outside::default()));
}

pub fn is_outside(thread: &str) -> bool {
    thread.starts_with(PREFIX)
}

pub fn is_on(settings: &Value) -> bool {
    settings["outsideChats"] == true
}

/// A folder with conversations, and the account that can go on with them.
struct Home {
    agent: Agent,
    folder: PathBuf,
    instance: String,
}

fn homes(app: &App) -> Vec<Home> {
    let mut out: Vec<Home> = Vec::new();
    for account in accounts::known(app) {
        let home = account.conversations_home();
        let (agent, folder) = match account.driver {
            accounts::CLAUDE => (Agent::Claude, home.join("projects")),
            accounts::CODEX => (Agent::Codex, home.join("sessions")),
            _ => continue,
        };
        if !out.iter().any(|known| known.folder == folder) {
            let instance = account.id;
            out.push(Home {
                agent,
                folder,
                instance,
            });
        }
    }
    if let Some(home) = std::env::home_dir() {
        let folder = home.join(".copilot").join("session-state");
        out.push(Home {
            agent: Agent::Copilot,
            folder,
            instance: String::new(),
        });
    }
    out
}

/// The files of a home. Those of helpers are in folders further down, and are left out.
fn files(home: &Home) -> Vec<PathBuf> {
    let list = |folder: &Path| -> Vec<PathBuf> {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        entries.map(|entry| entry.path()).collect()
    };
    let ends = |path: &PathBuf| path.extension().is_some_and(|ending| ending == "jsonl");
    let below = |folders: Vec<PathBuf>| -> Vec<PathBuf> {
        folders.iter().flat_map(|folder| list(folder)).collect()
    };
    match home.agent {
        Agent::Claude => below(list(&home.folder)).into_iter().filter(ends).collect(),
        // By year, month and day.
        Agent::Codex => {
            let days = below(below(list(&home.folder)));
            below(days).into_iter().filter(ends).collect()
        }
        Agent::Copilot => {
            let all = list(&home.folder).into_iter();
            all.map(|folder| folder.join("events.jsonl"))
                .filter(|file| file.is_file())
                .collect()
        }
    }
}

/// Where tests and tools work for a moment.
fn is_temporary(folder: &str) -> bool {
    let own = std::env::temp_dir();
    let begins = [
        "/tmp/",
        "/private/tmp/",
        "/var/folders/",
        "/private/var/folders/",
    ];
    Path::new(folder).starts_with(own) || begins.iter().any(|begin| folder.starts_with(begin))
}

impl Outside {
    /// Reads what is new, and gives every conversation there is with the account of its home.
    fn look(&self, homes: &[Home]) -> Vec<(String, Arc<Entry>)> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let mut before = std::mem::take(&mut *known);
        let mut out = Vec::new();
        for home in homes {
            for path in files(home) {
                let Ok(about) = std::fs::metadata(&path) else {
                    continue;
                };
                let (size, changed) = (about.len(), about.modified().ok());
                let kept = before
                    .remove(&path)
                    .filter(|(len, at, _)| *len == size && *at == changed);
                let entry = match kept {
                    Some((.., entry)) => entry,
                    None => read::entry(home.agent, &path).map(Arc::new),
                };
                if let Some(entry) = &entry {
                    out.push((home.instance.clone(), entry.clone()));
                }
                known.insert(path, (size, changed, entry));
            }
        }
        out
    }

    fn find(&self, id: &str) -> Option<Arc<Entry>> {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let entries = known.values().filter_map(|(.., entry)| entry.as_ref());
        let mut entries = entries.filter(|entry| entry.id == id);
        entries.next().cloned()
    }
}

/// What the list needs of this app: its projects, and the conversations that it started itself.
struct Own {
    projects: Vec<(String, String, String)>,
    natives: HashSet<String>,
    /// The conversations that a thread of this app went on from, and when.
    continued: HashMap<String, i64>,
    scratch: String,
}

async fn own(app: &App) -> Result<Own, Failure> {
    let scratch = app.identity.scratch.to_string();
    app.db
        .read(move |tx| {
            let mut statement = tx.prepare_cached(
                "SELECT project_id, title, workspace_root FROM projection_projects WHERE deleted_at IS NULL",
            )?;
            let projects = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<Result<_, _>>()?;
            let mut statement = tx.prepare_cached(
                "SELECT json_extract(payload_json, '$.nativeThreadRef.nativeId')
                 FROM orchestration_v2_projection_provider_threads
                 WHERE json_extract(payload_json, '$.nativeThreadRef.nativeId') IS NOT NULL",
            )?;
            let natives = statement
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            let mut statement = tx.prepare_cached(
                "SELECT json_extract(payload_json, '$.continues.native'), json_extract(payload_json, '$.createdAt')
                 FROM orchestration_v2_projection_threads
                 WHERE deleted_at IS NULL AND json_extract(payload_json, '$.continues.native') IS NOT NULL
                   AND json_extract(payload_json, '$.createdAt') IS NOT NULL",
            )?;
            let continued = statement
                .query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?
                .collect::<Result<Vec<(String, String)>, _>>()?;
            let continued = continued.into_iter().filter_map(|(native, at)| Some((native, time::millis(&at)?)));
            Ok(Own { projects, natives, continued: continued.collect(), scratch })
        })
        .await
}

/// The last part of a folder, with the one above it when another folder has the same.
fn name_of(folder: &str, all: &HashSet<String>) -> String {
    let last = |folder: &str| {
        let name = Path::new(folder).file_name();
        name.map_or(folder.to_owned(), |name| {
            name.to_string_lossy().into_owned()
        })
    };
    if std::env::home_dir().is_some_and(|home| home == Path::new(folder)) {
        return "Home folder".to_owned();
    }
    let name = last(folder);
    let shared = all
        .iter()
        .any(|other| other != folder && last(other) == name);
    match Path::new(folder).parent().filter(|_| shared) {
        Some(above) => format!("{}/{name}", last(&above.to_string_lossy())),
        None => name,
    }
}

/// The rows of the list, by their ids.
fn rows(
    found: &[(String, Arc<Entry>)],
    own: &Own,
    place: impl Fn(&str) -> String,
    now: i64,
) -> HashMap<String, Value> {
    let shown = found.iter().filter(|(_, entry)| {
        // Its copy is in the list, until somebody says more in the original.
        let goes_on = own
            .continued
            .get(&entry.native)
            .is_some_and(|at| entry.last <= *at);
        !own.natives.contains(&entry.native)
            && !goes_on
            && !is_temporary(&entry.folder)
            && !Path::new(&entry.folder).starts_with(&own.scratch)
    });
    let shown: Vec<_> = shown
        .map(|(instance, entry)| (instance, entry, place(&entry.folder)))
        .collect();
    // The deepest project that holds the folder.
    let project = |folder: &str| {
        let holds = own.projects.iter().filter(|(_, _, root)| {
            *root != own.scratch && !root.is_empty() && Path::new(folder).starts_with(root)
        });
        holds.max_by_key(|(_, _, root)| root.len())
    };
    let folders = shown.iter().map(|(.., folder)| folder.clone());
    let folders: HashSet<String> = folders.filter(|folder| project(folder).is_none()).collect();
    let mut out = HashMap::new();
    for (instance, entry, folder) in shown {
        let (group, name, id) = match project(&folder) {
            Some((id, title, root)) => (root.clone(), title.clone(), Some(id)),
            None => (folder.clone(), name_of(&folder, &folders), None),
        };
        let runs = !entry.ended && now - entry.last < QUIET;
        let (last, begun) = (time::iso(entry.last), time::iso(entry.first));
        let continues = entry.agent != Agent::Copilot && Path::new(&folder).is_dir();
        let row = json!({
            "id": entry.id, "projectId": "", "title": entry.title, "providerInstanceId": instance,
            "modelSelection": { "instanceId": instance, "model": entry.model },
            "runtimeMode": "full-access", "interactionMode": "default", "branch": entry.branch,
            "worktreePath": folder, "lineage": {}, "latestRunId": "outside",
            "status": if runs { "running" } else { "completed" }, "latestRunStartedAt": (!runs).then_some(&begun),
            "latestRunCompletedAt": (!runs).then_some(&last), "latestUserMessageAt": last, "lastVisitedAt": last,
            "createdAt": begun, "updatedAt": last,
            "outside": {
                "agent": entry.agent.name(), "group": group, "name": name, "project": id, "continues": continues,
            },
        });
        out.insert(entry.id.clone(), row);
    }
    out
}

async fn look(app: &App) -> Result<HashMap<String, Value>, Failure> {
    let own = own(app).await?;
    let (shared, homes) = (app.shared::<Outside>(), homes(app));
    let found = tokio::task::spawn_blocking(move || shared.look(&homes)).await?;
    let moved = app.shared::<crate::moved::Moved>();
    Ok(rows(
        &found,
        &own,
        |folder| moved.place(folder),
        time::now_ms(),
    ))
}

/// The folders of all conversations that were read so far.
pub fn folders(app: &App) -> Vec<String> {
    let shared = app.shared::<Outside>();
    let known = shared.known.lock().unwrap_or_else(PoisonError::into_inner);
    let entries = known.values().filter_map(|(.., entry)| entry.as_ref());
    entries
        .map(|entry| entry.folder.clone())
        .filter(|folder| !is_temporary(folder))
        .collect()
}

/// Tells an app about the conversations as they come, change and go, as long as it listens.
pub async fn tell(app: &App, reply: &Reply) {
    let mut settings = app.settings.changes();
    let mut told: HashMap<String, Value> = HashMap::new();
    // The app waits for the first list, also when there is nothing on it.
    let mut is_first = true;
    loop {
        let on = is_on(&app.settings.get());
        let rows = if on {
            match look(app).await {
                Ok(rows) => rows,
                Err(error) => {
                    eprintln!("the chats from outside could not be listed: {error}");
                    HashMap::new()
                }
            }
        } else {
            HashMap::new()
        };
        let changed: Vec<&Value> = rows
            .iter()
            .filter(|(id, row)| told.get(*id) != Some(row))
            .map(|(_, row)| row)
            .collect();
        let removed: Vec<&String> = told.keys().filter(|id| !rows.contains_key(*id)).collect();
        if std::mem::take(&mut is_first) || !(changed.is_empty() && removed.is_empty()) {
            let item = json!({ "kind": "outside", "threads": changed, "removed": removed });
            if !reply.chunk(&item.to_string()).await {
                return;
            }
        }
        told = rows;
        settings.mark_unchanged();
        tokio::select! {
            () = tokio::time::sleep(LOOK), if on => {}
            changed = settings.changed() => if changed.is_err() { return },
        }
    }
}

async fn entry(app: &App, id: &str) -> Result<Option<Arc<Entry>>, Failure> {
    if !is_on(&app.settings.get()) {
        return Ok(None);
    }
    let shared = app.shared::<Outside>();
    if let Some(entry) = shared.find(id) {
        return Ok(Some(entry));
    }
    look(app).await?;
    Ok(shared.find(id))
}

/// The newest part of a conversation, and then what is added to its file. `None` without such a conversation.
pub async fn follow(app: &App, id: &str, reply: &Reply) -> Result<Option<()>, Failure> {
    let Some(entry) = entry(app, id).await? else {
        return Ok(None);
    };
    let row = look(app).await?.remove(id).unwrap_or_default();
    let opened = entry.clone();
    let (mut reader, start) =
        tokio::task::spawn_blocking(move || Reader::last(&opened, None)).await??;
    let projection = json!({
        "thread": row, "runs": reader.runs, "turnItems": reader.items, "visibleTurnItems": [], "messages": [],
        "runtimeRequests": [], "checkpoints": [], "checkpointScopes": [], "providerTurns": [],
    });
    let opening = json!({
        "kind": "snapshot", "snapshotSequence": 1, "projection": projection,
        "historyCursor": start.to_string(), "hasMoreHistory": start > 0,
    });
    if !reply.chunk(&opening.to_string()).await {
        return Ok(Some(()));
    }
    let mut sequence = 1;
    loop {
        tokio::time::sleep(FOLLOW).await;
        if !is_on(&app.settings.get()) {
            return Ok(Some(()));
        }
        let changes;
        (reader, changes) = tokio::task::spawn_blocking(move || {
            let changes = reader.more().unwrap_or_default();
            (reader, changes)
        })
        .await?;
        let events: Vec<String> = changes
            .into_iter()
            .map(|(kind, payload)| {
                sequence += 1;
                let event = json!({ "type": kind, "payload": payload });
                json!({ "kind": "event", "sequence": sequence, "event": event }).to_string()
            })
            .collect();
        // An empty chunk would say nothing, but it finds out whether anybody still listens.
        if !events.is_empty() && !reply.chunk(&events.join(",")).await {
            return Ok(Some(()));
        }
    }
}

/// The page before a place in the file.
pub async fn older(app: &App, id: &str, cursor: &str) -> Result<Option<String>, Failure> {
    let (Some(entry), Ok(end)) = (entry(app, id).await?, cursor.parse::<u64>()) else {
        return Ok(None);
    };
    let (reader, start) =
        tokio::task::spawn_blocking(move || Reader::last(&entry, Some(end))).await??;
    let items = reader.items.into_iter().map(|item| json!({ "item": item }));
    let page = json!({
        "snapshotSequence": 1, "items": items.collect::<Vec<_>>(), "messages": [],
        "nextCursor": start.to_string(), "hasMoreHistory": start > 0,
    });
    Ok(Some(page.to_string()))
}

/// The edits in the newest pages of a conversation, the first one first.
pub async fn edits(app: &App, id: &str) -> Result<Vec<Value>, Failure> {
    const PAGES: usize = 12;
    let Some(entry) = entry(app, id).await? else {
        return Ok(Vec::new());
    };
    let read = move || {
        let (mut pages, mut before) = (Vec::new(), None);
        for _ in 0..PAGES {
            let (reader, start) = Reader::last(&entry, before)?;
            let mut items = reader.items;
            items.retain(|item| item["type"] == "file_change" && item["status"] == "completed");
            pages.push(items);
            if start == 0 {
                break;
            }
            before = Some(start);
        }
        Ok(pages.into_iter().rev().flatten().collect())
    };
    tokio::task::spawn_blocking(read).await?
}

/// Prepares the start of a thread that goes on from a copy of such a conversation: its project, which is made when
/// there is none, its folder, and what its agent copies. Gives why it is not possible.
pub async fn prepare(app: &App, input: &mut Value) -> Result<Result<(), String>, Failure> {
    let id = input["outside"].as_str().unwrap_or_default().to_owned();
    let Some(entry) = entry(app, &id).await? else {
        return Ok(Err("This chat is not there any more.".into()));
    };
    let row = look(app).await?.remove(&id).unwrap_or_default();
    if row["outside"]["continues"] != true {
        return Ok(Err("This chat can only be read here.".into()));
    }
    let selection = &input["modelSelection"]["instanceId"];
    let accounts = accounts::known(app);
    let of = |id: &Value| accounts.iter().find(|account| *id == account.id.as_str());
    let fits = of(selection).zip(of(&row["providerInstanceId"]));
    if !fits.is_some_and(|(one, other)| {
        one.driver == other.driver && one.conversations_home() == other.conversations_home()
    }) {
        let name = entry.agent.name();
        return Ok(Err(format!(
            "Only an account of {name} with this chat can go on with it."
        )));
    }
    let folder = row["worktreePath"]
        .as_str()
        .unwrap_or(&entry.folder)
        .to_owned();
    let project = match row["outside"]["project"].as_str() {
        Some(project) => project.to_owned(),
        None => {
            let project = time::uuid();
            let made = json!({
                "type": "project.create", "commandId": time::uuid(), "projectId": project,
                "title": row["outside"]["name"], "workspaceRoot": folder, "scripts": [],
            });
            match crate::core::projects::change(app, made).await? {
                Ok(_) => project,
                Err((_, message)) => return Ok(Err(message)),
            }
        }
    };
    let is_root = row["outside"]["project"].is_null() || row["outside"]["group"] == folder.as_str();
    input["projectId"] = json!(project);
    input["title"] = json!(entry.title);
    input["generateTitle"] = json!(false);
    input["workspaceStrategy"] = if is_root {
        json!({ "type": "root" })
    } else {
        json!({ "type": "existing_worktree", "worktreePath": folder })
    };
    input["continues"] = json!({ "driver": entry.agent.driver(), "native": entry.native });
    Ok(Ok(()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, lines: &[Value]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let lines: Vec<String> = lines.iter().map(Value::to_string).collect();
        std::fs::write(path, lines.join("\n") + "\n").unwrap();
    }

    fn said(cwd: &str, text: &str) -> Value {
        json!({ "type": "user", "uuid": "u1", "cwd": cwd, "timestamp": "2026-12-30T10:00:00.000Z",
            "entrypoint": "cli", "message": { "role": "user", "content": text } })
    }

    #[test]
    fn lists_what_was_not_started_here_by_its_folder() {
        let root = std::env::temp_dir().join(time::uuid());
        let file = |folder: &str, name: &str| root.join(folder).join(format!("{name}.jsonl"));
        write(
            &file("a", "one"),
            &[
                said("/work/shop/api", "Fix the login"),
                json!({
            "type": "assistant", "uuid": "a1", "timestamp": "2026-12-30T10:01:00.000Z",
            "message": { "id": "m", "model": "claude-x", "stop_reason": "end_turn",
                "content": [{ "type": "text", "text": "Done." }] } }),
            ],
        );
        write(&file("a", "ours"), &[said("/work/shop", "Mine")]);
        write(&file("b", "two"), &[said("/old/shop", "Look around")]);
        write(&file("b", "three"), &[said("/tmp/try", "A test")]);
        write(&file("b", "empty"), &[json!({ "type": "mode" })]);
        write(
            &root.join("a").join("one").join("subagents").join("x.jsonl"),
            &[said("/work", "Help")],
        );
        let homes = [Home {
            agent: Agent::Claude,
            folder: root.clone(),
            instance: "claude".into(),
        }];
        let outside = Outside::default();
        let found = outside.look(&homes);
        let own = Own {
            projects: vec![("p".into(), "Shop".into(), "/work/shop".into())],
            natives: HashSet::from(["ours".to_owned()]),
            continued: HashMap::new(),
            scratch: "/scratch".into(),
        };
        let same = |folder: &str| folder.to_owned();
        let at = |text: &str| time::millis(text).unwrap();
        let shown = rows(&found, &own, same, at("2026-12-30T10:02:00.000Z"));
        let mut ids: Vec<_> = shown.keys().map(String::as_str).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["outside:claude:one", "outside:claude:two"]);
        let one = &shown["outside:claude:one"];
        assert_eq!(
            (&one["title"], &one["status"]),
            (&json!("Fix the login"), &json!("completed"))
        );
        assert_eq!(one["modelSelection"]["model"], "claude-x");
        assert_eq!(
            (&one["outside"]["name"], &one["outside"]["project"]),
            (&json!("Shop"), &json!("p"))
        );
        let two = &shown["outside:claude:two"];
        assert_eq!(
            (&two["outside"]["name"], &two["status"]),
            (&json!("shop"), &json!("running"))
        );
        // Nobody answered for a long time, so nothing goes on there.
        let later = rows(&found, &own, same, at("2026-12-30T11:00:00.000Z"));
        assert_eq!(later["outside:claude:two"]["status"], "completed");
        // The old folder went into the project.
        let went = |folder: &str| folder.replace("/old/shop", "/work/shop/old");
        let moved = rows(&found, &own, went, at("2026-12-30T11:00:00.000Z"));
        let two = &moved["outside:claude:two"];
        assert_eq!(
            (&two["outside"]["project"], &two["worktreePath"]),
            (&json!("p"), &json!("/work/shop/old"))
        );
        // A thread here went on from it, and later somebody said more there.
        let mut own = own;
        for (when, there) in [
            ("2026-12-30T10:30:00.000Z", false),
            ("2026-12-30T09:30:00.000Z", true),
        ] {
            own.continued = HashMap::from([("one".to_owned(), at(when))]);
            let shown = rows(&found, &own, same, at("2026-12-30T11:00:00.000Z"));
            assert_eq!(shown.contains_key("outside:claude:one"), there);
        }
        assert_eq!(outside.find("outside:claude:one").unwrap().native, "one");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn folders_with_one_name_say_where_they_are() {
        let all = HashSet::from([
            "/a/web".to_owned(),
            "/b/web".to_owned(),
            "/b/api".to_owned(),
        ]);
        assert_eq!(name_of("/a/web", &all), "a/web");
        assert_eq!(name_of("/b/api", &all), "api");
    }
}
