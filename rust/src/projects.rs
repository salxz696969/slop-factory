//! Projects and new threads: adding, changing and removing a project, "My laptop", the folder
//! picker, and the launch of a thread with its first message.

use crate::App;
use crate::commands::{self, NewRun};
use crate::db::Failure;
use crate::events::{self, Event, record, text};
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use crate::time::{self, part};
use crate::turn::merge;
use crate::{process, thread};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub fn register(registry: &mut Registry) {
    let operate = "orchestration:operate";
    registry.method("orchestration.dispatchCommand", operate, dispatch);
    registry.method("orchestration.launchThread", operate, launch);
    registry.method("projects.ensureScratch", operate, |call| async move {
        let id = ensure_scratch(&call.app).await?;
        Ok(Ok(json!({ "projectId": id }).to_string()))
    });
    registry.method("projects.mutate", operate, mutate);
    registry.method("projects.createNew", operate, create_new);
    registry.method("filesystem.browse", "filesystem:read", |call| async move {
        Ok(browse(&call.text("partialPath"), call.payload["cwd"].as_str()).await)
    });
}

async fn dispatch(call: Call) -> Outcome {
    let (id, kind) = (
        call.payload["commandId"].clone(),
        call.payload["type"].clone(),
    );
    Ok(match commands::dispatch(&call.app, call.payload).await? {
        Ok(sequence) => Ok(json!({ "sequence": sequence }).to_string()),
        Err(why) => Err(failed(json!({
            "_tag": "OrchestrationV2DispatchCommandError", "commandId": id, "commandType": kind, "message": why,
        }))),
    })
}

fn project_event(
    transaction: &Transaction,
    command: &str,
    kind: &'static str,
    project: &str,
    payload: &Value,
) -> Result<i64, Failure> {
    Ok(transaction
        .prepare_cached(
            "INSERT INTO orchestration_events (event_id, aggregate_kind, stream_id, stream_version, event_type,
               occurred_at, command_id, causation_event_id, correlation_id, actor_kind, payload_json, metadata_json,
               application_event_version)
             VALUES (?1, 'project', ?2, coalesce((SELECT stream_version + 1 FROM orchestration_events
                 WHERE aggregate_kind = 'project' AND stream_id = ?2 ORDER BY stream_version DESC LIMIT 1), 0),
               ?3, ?4, ?5, NULL, ?5, 'client', ?6, '{}', 2) RETURNING sequence",
        )?
        .query_row(
            params![time::event_id(), project, kind, time::now(), command, payload.to_string()],
            |row| row.get(0),
        )?)
}

/// The columns of a project by the names its changes use.
const COLUMNS: [(&str, &str); 11] = [
    ("title", "title"),
    ("workspaceRoot", "workspace_root"),
    ("defaultModelSelection", "default_model_selection_json"),
    ("defaultThreadEnvMode", "default_thread_env_mode"),
    ("autoPull", "auto_pull"),
    ("faviconPath", "favicon_path"),
    ("projectIcon", "project_icon_json"),
    ("scripts", "scripts_json"),
    ("trackedFolders", "tracked_folders_json"),
    ("pinnedAt", "pinned_at"),
    ("archivedAt", "archived_at"),
];

fn change(transaction: &Transaction, project: &str, fields: &Value) -> Result<(), Failure> {
    for (name, column) in COLUMNS {
        let Some(value) = fields.get(name) else {
            continue;
        };
        let stored = match value {
            Value::Null => None,
            Value::String(text) if !column.ends_with("_json") => Some(text.clone()),
            Value::Bool(flag) => Some(i64::from(*flag).to_string()),
            other => Some(other.to_string()),
        };
        transaction
            .prepare_cached(&format!(
                "UPDATE projection_projects SET {column} = ?1 WHERE project_id = ?2"
            ))?
            .execute(params![stored, project])?;
        if name == "title" {
            transaction.execute(
                "UPDATE projection_projects SET has_custom_title = 1 WHERE project_id = ?1",
                [project],
            )?;
        }
    }
    transaction
        .prepare_cached("UPDATE projection_projects SET updated_at = ?1 WHERE project_id = ?2")?
        .execute([time::now().as_str(), project])?;
    Ok(())
}

fn create(
    transaction: &Transaction,
    command: &str,
    input: &Value,
) -> Result<Result<i64, String>, Failure> {
    let (id, root) = (text(input, "projectId"), text(input, "workspaceRoot"));
    let known: bool = transaction.query_row(
        "SELECT EXISTS (SELECT 1 FROM projection_projects WHERE project_id = ?1)",
        [id],
        |row| row.get(0),
    )?;
    if known {
        return Ok(Err(format!(
            "Project '{id}' already exists and cannot be created twice."
        )));
    }
    let owner: Option<String> = transaction
        .query_row(
            "SELECT project_id FROM projection_projects WHERE workspace_root = ?1 AND deleted_at IS NULL",
            [root],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(owner) = owner {
        return Ok(Err(format!(
            "Project '{owner}' already uses workspace root '{root}'."
        )));
    }
    let now = time::now();
    let scripts = if input["scripts"].is_array() {
        input["scripts"].clone()
    } else {
        json!([])
    };
    let folders = if input["trackedFolders"].is_array() {
        input["trackedFolders"].clone()
    } else {
        json!([])
    };
    let mut payload = json!({
        "projectId": id, "title": input["title"], "workspaceRoot": root, "defaultModelSelection": input["defaultModelSelection"],
        "faviconPath": null, "projectIcon": null, "scripts": scripts, "createdAt": now, "updatedAt": now,
    });
    if folders != json!([]) {
        payload["trackedFolders"] = folders.clone();
    }
    let sequence = project_event(transaction, command, "project.created", id, &payload)?;
    let model = (!input["defaultModelSelection"].is_null())
        .then(|| input["defaultModelSelection"].to_string());
    transaction.execute(
        "INSERT INTO projection_projects (project_id, title, workspace_root, default_model_selection_json,
           scripts_json, tracked_folders_json, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
        params![id, text(input, "title"), root, model, scripts.to_string(), folders.to_string(), now],
    )?;
    Ok(Ok(sequence))
}

fn update(
    transaction: &Transaction,
    command: &str,
    input: &Value,
) -> Result<Result<i64, String>, Failure> {
    let id = text(input, "projectId");
    let found: Option<(Option<String>, Option<String>, String)> = transaction
        .query_row(
            "SELECT pinned_at, archived_at, tracked_folders_json FROM projection_projects WHERE project_id = ?1 AND deleted_at IS NULL",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((pinned, archived, folders)) = found else {
        return Ok(Err(format!("Project '{id}' does not exist.")));
    };
    let now = time::now();
    let mut payload = json!({ "projectId": id });
    for (name, _) in COLUMNS {
        if let Some(value) = input.get(name) {
            payload[name] = value.clone();
        }
    }
    for (flag, name, before) in [
        ("pinned", "pinnedAt", pinned),
        ("archived", "archivedAt", archived),
    ] {
        if let Some(on) = input[flag].as_bool() {
            payload[name] = if on {
                before.unwrap_or_else(|| now.clone()).into()
            } else {
                Value::Null
            };
        }
    }
    let mut list: Vec<Value> = serde_json::from_str(&folders).unwrap_or_default();
    let before = list.clone();
    for folder in input["trackFolders"].as_array().into_iter().flatten() {
        if !list.contains(folder) {
            list.push(folder.clone());
        }
    }
    if let Some(gone) = input["untrackFolders"].as_array() {
        list.retain(|folder| !gone.contains(folder) && !gone.contains(&folder["path"]));
    }
    if list != before {
        payload["trackedFolders"] = list.into();
    }
    payload["updatedAt"] = now.into();
    let sequence = project_event(transaction, command, "project.meta-updated", id, &payload)?;
    change(transaction, id, &payload)?;
    Ok(Ok(sequence))
}

fn delete(
    transaction: &Transaction,
    drivers: &commands::Drivers,
    command: &str,
    input: &Value,
) -> Result<Result<i64, String>, Failure> {
    let id = text(input, "projectId");
    let mut statement = transaction.prepare(
        "SELECT thread_id FROM orchestration_v2_projection_threads WHERE project_id = ?1 AND deleted_at IS NULL",
    )?;
    let threads: Vec<String> = statement
        .query_map([id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    drop(statement);
    if !threads.is_empty() && input["force"] != true {
        return Ok(Err(format!(
            "Project '{id}' still has {} threads.",
            threads.len()
        )));
    }
    if let Some(expected) = input["expectedThreadIds"].as_array()
        && threads
            .iter()
            .any(|thread| !expected.iter().any(|known| known == thread.as_str()))
    {
        return Ok(Err(
            "The project got a new thread meanwhile. Look at it and try again.".into(),
        ));
    }
    for thread in threads {
        let delete = json!({ "type": "thread.delete", "commandId": format!("{command}:thread:{thread}"), "threadId": thread });
        if let Err(why) = commands::commit(transaction, drivers, &delete)? {
            return Ok(Err(why));
        }
    }
    let now = time::now();
    let payload = json!({ "projectId": id, "deletedAt": now });
    let changed = transaction.execute(
        "UPDATE projection_projects SET deleted_at = ?1, updated_at = ?1 WHERE project_id = ?2 AND deleted_at IS NULL",
        [&now, id],
    )?;
    if changed == 0 {
        return Ok(Err(format!("Project '{id}' does not exist.")));
    }
    Ok(Ok(project_event(
        transaction,
        command,
        "project.deleted",
        id,
        &payload,
    )?))
}

/// One project as the app reads it back after a change.
fn project(transaction: &Transaction, id: &str) -> Result<Value, Failure> {
    let json: Option<String> = transaction
        .query_row(
            "SELECT json_object('id', project_id, 'title', title, 'workspaceRoot', workspace_root, 'faviconPath', favicon_path,
               'projectIcon', json(coalesce(project_icon_json, 'null')), 'defaultModelSelection', json(coalesce(default_model_selection_json, 'null')),
               'defaultThreadEnvMode', default_thread_env_mode, 'autoPull', json(iif(auto_pull, 'true', 'false')), 'scripts', json(scripts_json),
               'trackedFolders', json(tracked_folders_json), 'pinnedAt', pinned_at, 'archivedAt', archived_at,
               'createdAt', created_at, 'updatedAt', updated_at, 'deletedAt', deleted_at)
             FROM projection_projects WHERE project_id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(json.map_or(Ok(Value::Null), |json| serde_json::from_str(&json))?)
}

pub async fn apply(app: &App, input: Value) -> Result<Result<Value, String>, Failure> {
    let drivers = commands::drivers(app);
    let done = app
        .db
        .write(move |transaction| {
            let command = text(&input, "commandId");
            let id = text(&input, "projectId");
            let kind = match text(&input, "type") {
                "project.update" => "project.meta.update",
                kind => kind,
            };
            let outcome = match events::receipt(transaction, command)? {
                Some(known) => known,
                None => {
                    let outcome = match kind {
                        "project.create" => create(transaction, command, &input)?,
                        "project.meta.update" => update(transaction, command, &input)?,
                        "project.delete" => delete(transaction, &drivers, command, &input)?,
                        _ => return Ok(Err("The Rust server does not do this yet.".to_owned())),
                    };
                    events::accept(
                        transaction,
                        command,
                        kind,
                        ("project", id),
                        outcome
                            .as_ref()
                            .map(|sequence| *sequence)
                            .map_err(String::as_str),
                    )?;
                    outcome
                }
            };
            Ok(match outcome {
                Ok(sequence) => {
                    Ok(json!({ "sequence": sequence, "project": project(transaction, id)? }))
                }
                Err(why) => Err(why),
            })
        })
        .await?;
    crate::engine::wake(app);
    Ok(done)
}

async fn mutate(call: Call) -> Outcome {
    let mut input = call.payload;
    let problem = |id: &Value, why: String| {
        failed(json!({ "_tag": "ProjectMutationError", "commandId": id, "message": why }))
    };
    let id = input["commandId"].clone();
    if let Some(root) = input["workspaceRoot"].as_str() {
        let path = process::expand(root);
        if input["createWorkspaceRootIfMissing"] == true {
            tokio::fs::create_dir_all(&path).await?;
        }
        // The same folder under two names would be two projects.
        let real = match tokio::fs::canonicalize(&path).await {
            Ok(real) if real.is_dir() => real,
            _ => {
                return Ok(Err(problem(
                    &id,
                    format!("The folder {root} does not exist."),
                )));
            }
        };
        // The path stays as the person wrote it unless it needed more than that to be found.
        let shown = if path.is_absolute() {
            plain_root(&path)
        } else {
            process::plain(&real)
        };
        input["workspaceRoot"] = shown.into();
    }
    Ok(match apply(&call.app, input).await? {
        Ok(answer) => Ok(answer.to_string()),
        Err(why) => Err(problem(&id, why)),
    })
}

fn plain_root(path: &Path) -> String {
    let text = process::plain(path);
    let short = text.trim_end_matches(['/', '\\']);
    // `/` and `C:\` are nothing without their slash.
    if short.is_empty() || short.ends_with(':') {
        text
    } else {
        short.to_owned()
    }
}

/// "My laptop": the project for work that belongs to no other.
pub async fn ensure_scratch(app: &App) -> Result<String, Failure> {
    let root = app.identity.scratch.to_string();
    tokio::fs::create_dir_all(&root).await?;
    let known: Option<String> = {
        let root = root.clone();
        app.db
            .read(move |connection| {
                Ok(connection
                    .query_row(
                        "SELECT project_id FROM projection_projects WHERE workspace_root = ?1 AND deleted_at IS NULL",
                        [root],
                        |row| row.get(0),
                    )
                    .optional()?)
            })
            .await?
    };
    if let Some(id) = known {
        return Ok(id);
    }
    let id = time::uuid();
    let made = apply(
        app,
        json!({ "type": "project.create", "commandId": format!("scratch-project:{id}"), "projectId": id, "title": "No project", "workspaceRoot": root }),
    )
    .await?;
    if made.is_err() {
        // Two windows asked at once, and the other one was first.
        return Box::pin(ensure_scratch(app)).await;
    }
    let icon = json!({ "kind": "lucide", "name": "laptop", "color": "gray" });
    let icon = json!({ "type": "project.update", "commandId": format!("scratch-project-icon:{id}"), "projectId": id, "projectIcon": icon });
    if let Err(why) = apply(app, icon).await? {
        return Err(why.into());
    }
    app.db
        .write({
            let id = id.clone();
            move |transaction| {
                // Its name is not one that a person chose.
                transaction.execute(
                    "UPDATE projection_projects SET has_custom_title = 0 WHERE project_id = ?1",
                    [id],
                )?;
                Ok(())
            }
        })
        .await?;
    Ok(id)
}

/// A new, empty project in the folder for new projects.
async fn create_new(call: Call) -> Outcome {
    let name = call.text("name");
    let folder = slug(&name, 60);
    if folder.is_empty() {
        return Ok(Err(crate::rpc::defect(
            "Choose a name with letters or digits.",
        )));
    }
    let root = call
        .app
        .identity
        .data_dir
        .parent()
        .unwrap_or(&call.app.identity.data_dir)
        .join("projects");
    let mut path = root.join(&folder);
    let mut number = 2;
    while path.exists() {
        path = root.join(format!("{folder}-{number}"));
        number += 1;
    }
    tokio::fs::create_dir_all(&path).await?;
    let _ = crate::files::git(&path).args(["init", "-q"]).output().await;
    let (id, root) = (time::uuid(), process::plain(&path));
    let input = json!({ "type": "project.create", "commandId": time::uuid(), "projectId": id, "title": name.trim(), "workspaceRoot": root });
    Ok(match apply(&call.app, input).await? {
        Ok(_) => Ok(json!({ "projectId": id, "workspaceRoot": root }).to_string()),
        Err(why) => Err(crate::rpc::defect(&why)),
    })
}

/// Folders that begin with what the person typed, to choose a project's folder from.
async fn browse(partial: &str, cwd: Option<&str>) -> Result<String, Value> {
    let problem = |why: String, parent: Option<&Path>, missing: bool| {
        let mut error = json!({ "_tag": "FilesystemBrowseError", "partialPath": partial, "message": why, "failure": "read_directory_failed", "pathMissing": missing });
        if let Some(parent) = parent {
            error["parentPath"] = process::plain(parent).into();
        }
        failed(error)
    };
    let mut path = process::expand(partial);
    if path.is_relative() {
        let Some(cwd) = cwd else {
            return Err(problem(
                format!(
                    "A current project is required to browse relative workspace path '{partial}'."
                ),
                None,
                false,
            ));
        };
        path = Path::new(cwd).join(path);
    }
    let whole = partial.ends_with(['/', '\\']) || partial == "~";
    let (parent, prefix) = if whole {
        (path.clone(), String::new())
    } else {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        (path.parent().unwrap_or(&path).to_owned(), name)
    };
    let mut entries: Vec<(String, PathBuf)> = Vec::new();
    match tokio::fs::read_dir(&parent).await {
        Ok(mut folder) => {
            let wanted = prefix.to_lowercase();
            while let Ok(Some(entry)) = folder.next_entry().await {
                let name = entry.file_name().to_string_lossy().into_owned();
                let hidden = name.starts_with('.') && !(whole || prefix.starts_with('.'));
                if hidden || !name.to_lowercase().starts_with(&wanted) || name.trim_end() != name {
                    continue;
                }
                // Follows a link, so a link to a folder counts as one.
                if tokio::fs::metadata(entry.path())
                    .await
                    .is_ok_and(|kind| kind.is_dir())
                {
                    entries.push((name, entry.path()));
                }
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {}
        Err(error) => {
            let missing = error.kind() == std::io::ErrorKind::NotFound;
            return Err(problem(
                format!("Unable to browse '{}'.", process::plain(&parent)),
                Some(&parent),
                missing,
            ));
        }
    }
    entries.sort_by_key(|(name, _)| natural(name));
    let entries: Vec<Value> = entries
        .into_iter()
        .map(|(name, path)| json!({ "name": name, "fullPath": process::plain(&path) }))
        .collect();
    Ok(json!({ "parentPath": process::plain(&parent), "entries": entries }).to_string())
}

/// A key that sorts `a2` before `a10` and does not mind capitals.
fn natural(name: &str) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    let (mut number, mut word) = (String::new(), String::new());
    for letter in name.to_lowercase().chars() {
        if letter.is_ascii_digit() {
            if !word.is_empty() {
                out.push((u64::MAX, std::mem::take(&mut word)));
            }
            number.push(letter);
        } else {
            if !number.is_empty() {
                out.push((number.parse().unwrap_or(u64::MAX - 1), String::new()));
                number.clear();
            }
            word.push(letter);
        }
    }
    if !number.is_empty() {
        out.push((number.parse().unwrap_or(u64::MAX - 1), String::new()));
    }
    if !word.is_empty() {
        out.push((u64::MAX, word));
    }
    out
}

/// Words of a text joined by dashes, for the name of a folder.
fn slug(text: &str, longest: usize) -> String {
    let mut out = String::new();
    for letter in text.to_lowercase().chars() {
        if letter.is_ascii_alphanumeric() {
            out.push(letter);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(longest);
    out.trim_matches('-').to_owned()
}

fn day(now: &str) -> &str {
    now.get(..10).unwrap_or(now)
}

/// A new thread with its first message. What the original does in steps is done in the same steps
/// here, so the app shows "Preparing workspace" in the same way.
async fn launch(call: Call) -> Outcome {
    let app = call.app;
    let mut input = call.payload;
    let command = text(&input, "commandId").to_owned();
    let thread_id = text(&input, "threadId").to_owned();
    let refused = |why: String| {
        failed(json!({
            "_tag": "OrchestrationV2DispatchCommandError", "commandId": command, "commandType": "thread.launch", "message": why,
        }))
    };
    let known = {
        let command = command.clone();
        app.db
            .read(move |connection| events::receipt(connection, &command))
            .await?
    };
    match known {
        Some(Ok(_)) => return answer(&app, &thread_id).await,
        Some(Err(why)) => return Ok(Err(refused(why))),
        None => {}
    }
    let project = {
        let id = text(&input, "projectId").to_owned();
        app.db
            .read(move |connection| {
                Ok(connection
                    .query_row(
                        "SELECT workspace_root FROM projection_projects WHERE project_id = ?1 AND deleted_at IS NULL",
                        [id],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()?)
            })
            .await?
    };
    let Some(root) = project else {
        return Ok(Err(refused("The project does not exist any more.".into())));
    };
    let now = time::now();
    let strategy = input["workspaceStrategy"].clone();
    let words = text(&input["initialMessage"], "text").to_owned();
    let mut preparation = strategy.clone();
    match text(&strategy, "type") {
        // Each thread of "My laptop" works in a folder of its own.
        "root" if root == *app.identity.scratch => {
            let title = if words.is_empty() {
                text(&input, "title")
            } else {
                &words
            };
            let end: String = thread_id
                .chars()
                .rev()
                .take(8)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            let name = [day(&now), &slug(title, 40), &end]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join("-");
            let folder = Path::new(&root).join(name);
            tokio::fs::create_dir_all(&folder).await?;
            let folder = process::plain(&folder);
            preparation = json!({ "type": "existing_worktree", "worktreePath": folder });
            input["worktreePath"] = folder.into();
        }
        "root" | "" => {
            preparation = json!({ "type": "root" });
            let branch = crate::files::branch(&root).await;
            input["branch"] = branch["refName"].clone();
        }
        "existing_worktree" => {
            input["worktreePath"] = strategy["worktreePath"].clone();
            let branch = crate::files::branch(text(&strategy, "worktreePath")).await;
            input["branch"] = branch["refName"].clone();
        }
        _ => {
            return Ok(Err(refused(
                "The Rust server cannot make worktrees yet. Start the thread in the project's own folder.".into(),
            )));
        }
    }
    let drivers = commands::drivers(&app);
    if !drivers.contains_key(text(&input["modelSelection"], "instanceId")) {
        return Ok(Err(refused(
            "The Rust server runs only Claude and Codex so far. Choose one of them.".into(),
        )));
    }
    let outcome = {
        let (command, preparation) = (command.clone(), preparation.clone());
        app.db
            .write(move |transaction| {
                begin(transaction, &drivers, &command, &input, &preparation, &now)
            })
            .await?
    };
    if let Err(why) = outcome {
        return Ok(Err(refused(why)));
    }
    if !words.is_empty() {
        release(&app, &command, &thread_id, &root).await?;
        crate::engine::wake(&app);
    }
    answer(&app, &thread_id).await
}

fn begin(
    transaction: &Transaction,
    drivers: &commands::Drivers,
    command: &str,
    input: &Value,
    preparation: &Value,
    now: &str,
) -> Result<Result<(), String>, Failure> {
    let id = text(input, "threadId");
    if record(transaction, "threads", id)?.is_some() {
        let why = format!("Thread {id} already exists. Use a new thread id.");
        events::accept(
            transaction,
            command,
            "thread.create",
            ("thread", id),
            Err(&why),
        )?;
        return Ok(Err(why));
    }
    let mut thread = commands::new_thread(input, now);
    let mut out = vec![commands::thread_event("thread.created", &thread)];
    let message = &input["initialMessage"];
    if message.is_object() {
        thread["lastVisitedAt"] = now.into();
        out.push(commands::thread_event("thread.metadata-updated", &thread));
        let mut extra = json!({});
        for name in ["context", "sourcePlanRef"] {
            if let Some(value) = message.get(name).filter(|value| !value.is_null()) {
                extra[name] = value.clone();
            }
        }
        let attachments = if message["attachments"].is_array() {
            message["attachments"].clone()
        } else {
            json!([])
        };
        let source = input["creationSource"].as_str().unwrap_or("web");
        let (events, mut run) = commands::new_run(
            transaction,
            drivers,
            &mut thread,
            NewRun {
                message: text(message, "messageId"),
                text: text(message, "text"),
                attachments: &attachments,
                created_by: "user",
                source,
                selection: input["modelSelection"].clone(),
                status: "preparing",
                explicit_queue: false,
                extra,
            },
            now,
        )?;
        run["workspacePreparation"] = preparation.clone();
        for mut event in events {
            if event.kind == "run.created" {
                event.payload["workspacePreparation"] = preparation.clone();
            }
            out.push(event);
        }
        let driver = drivers
            .get(text(&run, "providerInstanceId"))
            .copied()
            .unwrap_or_default();
        let item = json!({
            "id": preparation_item(driver, text(&run, "id")), "threadId": id, "runId": run["id"], "nodeId": run["rootNodeId"],
            "providerThreadId": run["providerThreadId"], "providerTurnId": null, "nativeItemRef": null, "parentItemId": null,
            "ordinal": 0, "status": "running", "title": "Preparing workspace", "startedAt": now, "completedAt": null,
            "updatedAt": now, "type": "command_execution", "input": "Preparing workspace",
        });
        out.push(Event {
            payload: item,
            ..commands::run_event("turn-item.updated", &run)
        });
    }
    let sequence = events::store(transaction, Some(command), out)?;
    events::accept(
        transaction,
        command,
        "thread.create",
        ("thread", id),
        Ok(sequence),
    )?;
    Ok(Ok(()))
}

fn preparation_item(driver: &str, run: &str) -> String {
    format!(
        "turn-item:provider:{driver}:native-item:{}",
        part(&format!("workspace-preparation:{run}"))
    )
}

/// The folder is ready, so the first run may start.
async fn release(app: &App, command: &str, thread_id: &str, root: &str) -> Result<(), Failure> {
    let (command, thread_id, root) = (command.to_owned(), thread_id.to_owned(), root.to_owned());
    app.db
        .write(move |transaction| {
            let run_id = format!("run:thread:{thread_id}:ordinal:1");
            let (Some(thread), Some(run)) = (record(transaction, "threads", &thread_id)?, record(transaction, "runs", &run_id)?) else {
                return Ok(());
            };
            let Some(scope) = commands::scope(transaction, &run)? else {
                return Ok(());
            };
            let item = preparation_item(scope.driver, &run_id);
            let now = time::now();
            let step = |suffix: &str, kind: &str, events: Vec<Event>| -> Result<(), Failure> {
                let id = format!("{command}:{suffix}");
                let sequence = events::store(transaction, Some(&id), events)?;
                events::accept(transaction, &id, kind, ("thread", &thread_id), Ok(sequence))
            };
            let mut moved = thread.clone();
            moved["updatedAt"] = now.as_str().into();
            step("workspace", "thread.metadata.update", vec![commands::thread_event("thread.metadata-updated", &moved)])?;
            let of_run = |kind, payload: Value| Event { payload, ..commands::run_event(kind, &run) };
            let mut shown = record(transaction, "turn_items", &item)?.unwrap_or_default();
            if !thread["worktreePath"].is_null() {
                merge(&mut shown, &json!({ "title": "Starting setup script", "updatedAt": now }));
                step("progress:setup", "prepared-run.progress", vec![of_run("turn-item.updated", shown.clone())])?;
            }
            let mut checkpoints = commands::root_scope(&thread_id, &thread, &scope.provider_thread, &now);
            merge(&mut checkpoints, &json!({ "nodeId": scope.root, "runId": run_id }));
            if checkpoints["cwd"].is_null() {
                checkpoints["cwd"] = root.as_str().into();
            }
            let mut node = record(transaction, "nodes", &scope.root)?.unwrap_or_default();
            node["checkpointScopeId"] = checkpoints["id"].clone();
            merge(
                &mut shown,
                &json!({
                    "title": "Workspace ready", "status": "completed", "completedAt": now, "updatedAt": now, "exitCode": 0,
                    "output": "Workspace preparation completed.",
                }),
            );
            let mut ready = run.clone();
            ready["status"] = "starting".into();
            step(
                "release",
                "prepared-run.release",
                vec![
                    of_run("checkpoint-scope.created", checkpoints),
                    of_run("node.updated", node),
                    of_run("turn-item.updated", shown),
                    of_run("run.updated", ready),
                ],
            )?;
            let id = format!("{command}:release");
            events::effect(
                transaction,
                &format!("effect:{id}:provider-turn.start:{run_id}"),
                &id,
                &thread_id,
                "provider-turn.start",
                json!({ "runId": run_id }),
            )
        })
        .await
}

/// What a launch answers: the thread as a window would load it.
async fn answer(app: &App, thread_id: &str) -> Outcome {
    let id = thread_id.to_owned();
    let found = app
        .db
        .read(move |connection| thread::projection(connection, &id))
        .await?;
    Ok(match found {
        Some(projection) => Ok(format!(
            r#"{{"threadId":{},"projection":{projection}}}"#,
            Value::from(thread_id)
        )),
        None => Err(crate::rpc::defect("The new thread is gone.")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_folders() {
        assert_eq!(
            slug("Hello, there! What's up?", 40),
            "hello-there-what-s-up"
        );
        assert_eq!(slug("ääää", 40), "");
        assert_eq!(slug("a-very-long-name", 7), "a-very");
        assert_eq!(plain_root(Path::new("/a/b/")), "/a/b");
        assert_eq!(plain_root(Path::new("/")), "/");
    }

    #[test]
    fn sorts_numbers_by_value() {
        let mut names = vec!["b", "a10", "A2", "a"];
        names.sort_by_key(|name| natural(name));
        assert_eq!(names, ["a", "A2", "a10", "b"]);
    }

    #[tokio::test]
    async fn offers_folders_only() {
        let base = std::env::temp_dir().join(time::uuid());
        for name in ["one", "One2", ".hidden", "two"] {
            std::fs::create_dir_all(base.join(name)).unwrap();
        }
        std::fs::write(base.join("only-a-file"), "").unwrap();
        let ask = |text: String| async move {
            let answer: Value = serde_json::from_str(&browse(&text, None).await.unwrap()).unwrap();
            let names = answer["entries"]
                .as_array()
                .unwrap()
                .iter()
                .map(|entry| entry["name"].as_str().unwrap().to_owned());
            names.collect::<Vec<_>>()
        };
        assert_eq!(ask(format!("{}/on", base.display())).await, ["one", "One2"]);
        assert_eq!(
            ask(format!("{}/", base.display())).await,
            [".hidden", "one", "One2", "two"]
        );
        assert!(
            browse(&format!("{}/gone/", base.display()), None)
                .await
                .is_err()
        );
        assert!(browse("relative", None).await.is_err());
        std::fs::remove_dir_all(base).unwrap();
    }
}
