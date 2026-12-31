//! "Move to project...": the thread goes on in another project. Only its record changes. No file is
//! moved, changed or deleted: the old folder stays as it is, also a worktree of its own. The
//! original is `ThreadWorkspaceService.ts`.

use super::commands::{closed, run_command};
use super::events::{Table, get};
use super::runs::{self, text};
use super::{Core, launch, projects, recovery};
use crate::App;
use crate::db::Failure;
use crate::registry::{Call, Registry};
use crate::rpc::failed;
use crate::time;
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::path::Path;

pub fn register(registry: &mut Registry) {
    registry.lasting(
        "threads.moveWorkspace",
        "orchestration:operate",
        |call| async move {
            let (thread, target) = (call.text("threadId"), call.payload["target"].clone());
            Ok(match move_thread(&call, &thread, &target).await? {
                Ok(moved) => Ok(moved.to_string()),
                Err(message) => Err(failed(json!({
                    "_tag": "OrchestrationDispatchCommandError", "message": message,
                }))),
            })
        },
    );
}

/// A thread, and the folder of a project that is still in use.
type Known = (Option<Value>, Option<String>);

async fn look(app: &App, thread: &str, project: &str) -> Result<Known, Failure> {
    let (thread, project) = (thread.to_owned(), project.to_owned());
    app.db
        .read(move |tx| {
            let root = tx
                .query_row(
                    "SELECT workspace_root FROM projection_projects
                     WHERE project_id = ?1 AND deleted_at IS NULL AND archived_at IS NULL",
                    [project],
                    |row| row.get(0),
                )
                .optional()?;
            Ok((get(tx, Table::Threads, &thread)?, root))
        })
        .await
}

async fn move_thread(
    call: &Call,
    thread: &str,
    target: &Value,
) -> Result<Result<Value, String>, Failure> {
    let app = &call.app;
    let to_laptop = match text(target, "type") {
        "project" => false,
        "scratch" => true,
        _ => return Ok(Err("The Rust server cannot do this yet.".to_owned())),
    };
    let project = if to_laptop {
        projects::ensure_scratch(app).await?
    } else {
        text(target, "projectId").to_owned()
    };
    let slot = app.shared::<Core>().slot(thread);
    // Held to the end, so that no turn begins in the old folder.
    let mut agent = slot.lock().await;
    // The snapshot after the last run belongs to the old folder.
    let id = thread.to_owned();
    let open = app
        .db
        .read(move |tx| recovery::open_captures(tx, Some(&id)))
        .await?;
    for turn in open {
        runs::capture(app, &turn).await;
    }
    let (known, root) = look(app, thread, &project).await?;
    let Some(known) = known else {
        return Ok(Err("Thread is unavailable.".to_owned()));
    };
    let Some(root) = root else {
        return Ok(Err("The destination project is unavailable.".to_owned()));
    };
    let is_laptop = root == *app.identity.scratch;
    let before = (known["projectId"].clone(), known["worktreePath"].clone());
    if is_laptop && before.0 == project.as_str() {
        let cwd = before.1.as_str().unwrap_or(&root);
        return Ok(Ok(json!({ "projectId": project, "cwd": cwd })));
    }
    let mut command = json!({
        "type": "thread.workspace.move", "commandId": format!("thread-workspace-move:{}", time::uuid()),
        "threadId": thread, "projectId": project, "worktreePath": null,
        "expectedProjectId": before.0, "expectedWorktreePath": before.1,
    });
    let cwd = if is_laptop {
        // Only tried, so that a refused move leaves no empty folder behind.
        if let Err(message) = store(app, &command, true).await? {
            return Ok(Err(message));
        }
        let folder = launch::scratch_folder(Path::new(&root), text(&known, "title"), thread);
        let folder = folder.await?.to_string_lossy().into_owned();
        command["worktreePath"] = json!(folder);
        folder
    } else {
        root
    };
    if !Path::new(&cwd).is_dir() {
        return Ok(Err(format!(
            "The destination directory is unavailable: {cwd}"
        )));
    }
    if let Err(message) = store(app, &command, false).await? {
        return Ok(Err(message));
    }
    if let Some(agent) = agent.take() {
        agent.close().await;
    }
    closed(app, thread).await;
    app.shared::<crate::branches::Changed>().tell();
    Ok(Ok(json!({ "projectId": project, "cwd": cwd })))
}

/// The folder of a thread was moved, and the thread goes along. One that is busy stays for now.
pub async fn follow(
    app: &App,
    thread: &str,
    project: &str,
    from: &str,
    to: &str,
) -> Result<(), Failure> {
    let slot = app.shared::<Core>().slot(thread);
    let Ok(mut agent) = slot.try_lock() else {
        return Ok(());
    };
    let command = json!({
        "type": "thread.workspace.move", "commandId": format!("thread-workspace-move:{}", time::uuid()),
        "threadId": thread, "projectId": project, "worktreePath": to,
        "expectedProjectId": project, "expectedWorktreePath": from,
    });
    if store(app, &command, false).await?.is_ok() {
        if let Some(agent) = agent.take() {
            agent.close().await;
        }
        app.shared::<crate::branches::Changed>().tell();
    }
    Ok(())
}

/// Stores the move, or with `tries` only says whether it can be.
async fn store(app: &App, command: &Value, tries: bool) -> Result<Result<(), String>, Failure> {
    let command = command.clone();
    let accounts = super::accounts::all(&app.settings.get());
    app.db
        .write(move |tx| {
            if tries {
                return super::commands::cannot_move(tx, &command);
            }
            let stored = run_command(tx, &command, &accounts)?;
            if stored.is_ok() {
                // What today's app would send into the thread by itself belongs to the same project.
                tx.execute(
                    "UPDATE scheduled_tasks SET project_id = ?1 WHERE thread_id = ?2 AND project_id <> ?1",
                    [text(&command, "projectId"), text(&command, "threadId")],
                )?;
            }
            Ok(stored.map(|_| ()))
        })
        .await
}
