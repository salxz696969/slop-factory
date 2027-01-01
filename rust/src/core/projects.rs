//! Adding, changing and removing projects, and the project behind "My laptop". The originals are
//! `ProjectService.ts`, `ProjectCommands.ts` and `ManagedProjectFolders.ts`.

use super::commands;
use super::events::{self, Receipt};
use super::runs::text;
use crate::App;
use crate::db::Failure;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use crate::time;
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Map, Value, json};
use std::path::Path;

pub fn register(registry: &mut Registry) {
    let operate = "orchestration:operate";
    registry.lasting("projects.mutate", operate, |call| async move {
        mutate(call).await
    });
    registry.lasting("projects.ensureScratch", operate, |call| async move {
        let id = ensure_scratch(&call.app).await?;
        Ok(Ok(json!({ "projectId": id }).to_string()))
    });
}

fn refused(command: &str, name: &str, message: &str) -> Value {
    failed(json!({
        "_tag": "ProjectMutationError",
        "commandId": command,
        "message": "Failed to mutate project.",
        "cause": { "name": name, "message": message },
    }))
}

/// A project as the app gets it back.
fn read(tx: &Connection, id: &str) -> Result<Option<Value>, Failure> {
    let json = |text: Option<String>| {
        text.and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null)
    };
    Ok(tx
        .prepare_cached(
            "SELECT title, workspace_root, favicon_path, project_icon_json, default_model_selection_json,
               default_thread_env_mode, auto_pull, scripts_json, tracked_folders_json, pinned_at,
               archived_at, created_at, updated_at, deleted_at, has_custom_title
             FROM projection_projects WHERE project_id = ?1",
        )?
        .query_row([id], |row| {
            let nullable = |index: usize| row.get::<_, Option<String>>(index);
            Ok(json!({
                "id": id, "title": nullable(0)?, "workspaceRoot": nullable(1)?, "repositoryIdentity": null,
                "faviconPath": nullable(2)?, "projectIcon": json(nullable(3)?),
                "defaultModelSelection": json(nullable(4)?), "defaultThreadEnvMode": nullable(5)?,
                "autoPull": row.get::<_, bool>(6)?, "scripts": json(nullable(7)?),
                "trackedFolders": json(nullable(8)?), "pinnedAt": nullable(9)?, "archivedAt": nullable(10)?,
                "createdAt": nullable(11)?, "updatedAt": nullable(12)?, "deletedAt": nullable(13)?,
                "hasCustomTitle": row.get::<_, bool>(14)?,
            }))
        })
        .optional()?)
}

/// Stores one event of a project and its row.
fn append(
    tx: &Transaction,
    id: &str,
    command: &str,
    kind: &str,
    payload: &Value,
) -> Result<i64, Failure> {
    tx.execute(
        "INSERT INTO orchestration_events (event_id, aggregate_kind, stream_id, stream_version,
           event_type, occurred_at, command_id, causation_event_id, correlation_id, actor_kind,
           payload_json, metadata_json, application_event_version)
         VALUES (?1, 'project', ?2, coalesce((SELECT max(stream_version) + 1 FROM orchestration_events
           WHERE aggregate_kind = 'project' AND stream_id = ?2), 0), ?3, ?4, ?5, NULL, ?5, 'client', ?6, '{}', 2)",
        params![time::event_id(), id, kind, time::now(), command, payload.to_string()],
    )?;
    let sequence = tx.last_insert_rowid();
    let of = |name: &str| payload[name].as_str().map(str::to_owned);
    match kind {
        "project.created" => {
            tx.execute(
                "INSERT INTO projection_projects (project_id, title, workspace_root, scripts_json,
                   default_model_selection_json, tracked_folders_json, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
                params![
                    id,
                    of("title"),
                    of("workspaceRoot"),
                    payload["scripts"].to_string(),
                    payload["defaultModelSelection"]
                        .is_object()
                        .then(|| payload["defaultModelSelection"].to_string()),
                    payload
                        .get("trackedFolders")
                        .map_or("[]".to_owned(), Value::to_string),
                    of("createdAt"),
                ],
            )?;
        }
        "project.deleted" => {
            tx.execute(
                "UPDATE projection_projects SET deleted_at = ?1, updated_at = ?1 WHERE project_id = ?2",
                params![of("deletedAt"), id],
            )?;
        }
        _ => {
            for (name, column, as_json) in [
                ("title", "title", false),
                ("workspaceRoot", "workspace_root", false),
                (
                    "defaultModelSelection",
                    "default_model_selection_json",
                    true,
                ),
                ("defaultThreadEnvMode", "default_thread_env_mode", false),
                ("autoPull", "auto_pull", false),
                ("faviconPath", "favicon_path", false),
                ("projectIcon", "project_icon_json", true),
                ("scripts", "scripts_json", true),
                ("trackedFolders", "tracked_folders_json", true),
                ("pinnedAt", "pinned_at", false),
                ("archivedAt", "archived_at", false),
                ("updatedAt", "updated_at", false),
            ] {
                let Some(value) = payload.get(name) else {
                    continue;
                };
                let value = match value {
                    Value::Null => Sql::Null,
                    Value::Bool(yes) => i64::from(*yes).into(),
                    Value::String(text) if !as_json => text.clone().into(),
                    other => other.to_string().into(),
                };
                tx.execute(
                    &format!("UPDATE projection_projects SET {column} = ?1 WHERE project_id = ?2"),
                    params![value, id],
                )?;
            }
            if payload.get("title").is_some() {
                tx.execute(
                    "UPDATE projection_projects SET has_custom_title = 1 WHERE project_id = ?1",
                    [id],
                )?;
            }
        }
    }
    Ok(sequence)
}

pub fn taken(tx: &Connection, root: &str, id: &str) -> Result<Option<String>, Failure> {
    // Windows does not tell capital letters apart in names of folders.
    let same = if cfg!(windows) { "COLLATE NOCASE" } else { "" };
    Ok(tx
        .query_row(
            &format!(
                "SELECT project_id FROM projection_projects
                 WHERE workspace_root = ?1 {same} AND project_id <> ?2 AND deleted_at IS NULL"
            ),
            [root, id],
            |row| row.get(0),
        )
        .optional()?)
}

type Decided = Result<(Value, Vec<(String, Vec<commands::Then>)>), (&'static str, String)>;

fn decide(tx: &Transaction, input: &Value) -> Result<Decided, Failure> {
    let (id, command) = (text(input, "projectId"), text(input, "commandId"));
    let now = time::now();
    let known = read(tx, id)?;
    match events::receipt(tx, command)? {
        Some(Receipt::Accepted(_)) => {
            return Ok(Ok((known.unwrap_or_default(), Vec::new())));
        }
        Some(Receipt::Rejected(message)) => return Ok(Err(("ProjectInvalidError", message))),
        None => {}
    }
    let kind = text(input, "type");
    let mut then = Vec::new();
    if kind != "project.create"
        && known
            .as_ref()
            .is_none_or(|known| !known["deletedAt"].is_null())
    {
        return Ok(Err((
            "ProjectNotFoundError",
            format!("Project {id} was not found."),
        )));
    }
    if let Some(root) = input["workspaceRoot"].as_str()
        && let Some(other) = taken(tx, root, id)?
    {
        let message = format!("Workspace {root} already belongs to project {other}.");
        return Ok(Err(("ProjectConflictError", message)));
    }
    let (event, payload) = match kind {
        "project.create" => {
            if known.is_some() {
                let message = format!("Project '{id}' already exists and cannot be created twice.");
                return Ok(Err(("ProjectInvalidError", message)));
            }
            let mut payload = json!({
                "projectId": id, "title": input["title"], "workspaceRoot": input["workspaceRoot"],
                "defaultModelSelection": input["defaultModelSelection"], "faviconPath": null,
                "projectIcon": null, "scripts": input["scripts"].as_array().cloned().unwrap_or_default(),
                "createdAt": now, "updatedAt": now,
            });
            if input["trackedFolders"]
                .as_array()
                .is_some_and(|folders| !folders.is_empty())
            {
                payload["trackedFolders"] = input["trackedFolders"].clone();
            }
            ("project.created", payload)
        }
        "project.update" => {
            let known = known.unwrap_or_default();
            let mut payload = Map::from_iter([("projectId".to_owned(), json!(id))]);
            for name in [
                "title",
                "workspaceRoot",
                "defaultModelSelection",
                "defaultThreadEnvMode",
                "autoPull",
                "faviconPath",
                "projectIcon",
                "scripts",
                "trackedFolders",
            ] {
                if let Some(value) = input.get(name) {
                    payload.insert(name.to_owned(), value.clone());
                }
            }
            let mut folders = known["trackedFolders"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if let Some(remove) = input["untrackFolders"].as_array() {
                folders.retain(|folder| !remove.contains(&folder["path"]));
                payload.insert("trackedFolders".into(), json!(folders));
            }
            if let Some(add) = input["trackFolders"].as_array() {
                for folder in add {
                    folders.retain(|known| known["path"] != folder["path"]);
                    folders.push(folder.clone());
                }
                payload.insert("trackedFolders".into(), json!(folders));
            }
            for (name, column) in [("pinned", "pinnedAt"), ("archived", "archivedAt")] {
                if let Some(yes) = input[name].as_bool() {
                    // Doing it again keeps the first time.
                    let at = if known[column].is_null() {
                        json!(now)
                    } else {
                        known[column].clone()
                    };
                    payload.insert(column.to_owned(), if yes { at } else { Value::Null });
                }
            }
            payload.insert("updatedAt".into(), json!(now));
            ("project.meta-updated", Value::Object(payload))
        }
        "project.delete" => {
            let mut statement = tx.prepare(
                "SELECT thread_id FROM orchestration_v2_projection_threads WHERE project_id = ?1 AND deleted_at IS NULL",
            )?;
            let threads: Vec<String> = statement
                .query_map([id], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            if !threads.is_empty() && input["force"] != true {
                return Ok(Err((
                    "ProjectNotEmptyError",
                    format!("Project {id} is not empty."),
                )));
            }
            for thread in threads {
                let delete = json!({
                    "type": "thread.delete", "commandId": format!("{command}:thread:{thread}"), "threadId": thread,
                });
                if let Ok((_, more)) = commands::run_command(tx, &delete, &[])? {
                    then.push((thread, more));
                }
            }
            (
                "project.deleted",
                json!({ "projectId": id, "deletedAt": now }),
            )
        }
        other => {
            return Ok(Err((
                "ProjectInvalidError",
                format!("The Rust server does not know {other}."),
            )));
        }
    };
    let sequence = append(tx, id, command, event, &payload)?;
    let kind = if kind == "project.update" {
        "project.meta.update"
    } else {
        kind
    };
    events::write_receipt(tx, (command, kind), ("project", id), Ok(sequence))?;
    Ok(Ok((read(tx, id)?.unwrap_or_default(), then)))
}

async fn mutate(call: Call) -> Outcome {
    let command = text(&call.payload, "commandId").to_owned();
    Ok(match change(&call.app, call.payload).await? {
        Ok(project) => Ok(project.to_string()),
        Err((name, message)) => Err(refused(&command, name, &message)),
    })
}

/// Carries out a command about a project. Gives the project, or the name of the error and its message.
pub async fn change(
    app: &App,
    mut input: Value,
) -> Result<Result<Value, (&'static str, String)>, Failure> {
    if let Some(asked) = input["workspaceRoot"].as_str() {
        let path = crate::paths::from_client(asked);
        let path = crate::paths::tidy(&std::path::absolute(&path).unwrap_or(path));
        if !path.is_dir() {
            if input["createWorkspaceRootIfMissing"] != true {
                let message = format!("Workspace root does not exist: {}", path.display());
                return Ok(Err(("ProjectInvalidError", message)));
            }
            if let Err(error) = tokio::fs::create_dir_all(&path).await {
                let message = format!("The folder {} could not be made: {error}", path.display());
                return Ok(Err(("ProjectInvalidError", message)));
            }
        }
        input["workspaceRoot"] = json!(crate::paths::plain(path));
    }
    let removed = (input["type"] == "project.delete").then(|| text(&input, "projectId").to_owned());
    match app.db.write(move |tx| decide(tx, &input)).await? {
        Ok((mut project, then)) => {
            for (thread, then) in then {
                let _ = commands::carry_out(app, &thread, then).await;
            }
            if let Some(id) = removed {
                super::clones::forget(app, &id).await;
            }
            if let Some(project) = project.as_object_mut() {
                project.remove("hasCustomTitle");
            }
            Ok(Ok(project))
        }
        Err(refused) => Ok(Err(refused)),
    }
}

/// The project of threads that belong to none. It is made when it is first needed.
pub async fn ensure_scratch(app: &App) -> Result<String, Failure> {
    let root = app.identity.scratch.to_string();
    tokio::fs::create_dir_all(Path::new(&root)).await?;
    app.db
        .write(move |tx| {
            if let Some(known) = taken(tx, &root, "")? {
                return Ok(known);
            }
            let id = time::uuid();
            for (command, input) in [
                (format!("scratch-project:{id}"), json!({ "type": "project.create", "title": "No project", "workspaceRoot": root })),
                (
                    format!("scratch-project-icon:{id}"),
                    json!({ "type": "project.update", "projectIcon": { "kind": "lucide", "name": "laptop", "color": "gray" } }),
                ),
            ] {
                let mut input = input;
                input["projectId"] = json!(id);
                input["commandId"] = json!(command);
                if let Err((_, message)) = decide(tx, &input)? {
                    return Err(message.into());
                }
            }
            Ok(id)
        })
        .await
}
