//! Starting a thread with its first message, which the app asks for in one request. The original
//! is `ThreadLaunchService.ts`.

use super::branch_names;
use super::commands::{NewRun, Then, carry_out, message_row, new_conversation};
use super::events::{self, Event, Receipt, Table, get, leave_work, list};
use super::ids;
use super::runs::text;
use super::titles;
use super::turn::merge;
use crate::App;
use crate::db::Failure;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use crate::time;
use rusqlite::{Connection, OptionalExtension, Transaction};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub fn register(registry: &mut Registry) {
    registry.lasting(
        "orchestration.launchThread",
        "orchestration:operate",
        |call| async move { launch(call).await },
    );
}

/// Everything about a thread, in the shape of its opening snapshot.
fn projection(tx: &Connection, thread: &str) -> Result<Option<Value>, Failure> {
    let Some((_, snapshot)) = crate::thread::snapshot(tx, thread, false, false)? else {
        return Ok(None);
    };
    let mut snapshot: Value = serde_json::from_str(&snapshot)?;
    Ok(Some(snapshot["projection"].take()))
}

/// What the app needs to know that a thread with the wanted id is there already.
const TAKEN: &str = "already exists.";

fn refused(input: &Value, message: &str) -> Value {
    let mut error = json!({
        "_tag": "OrchestrationV2ThreadLaunchError",
        "commandId": input["commandId"],
        "projectId": input["projectId"],
        "message": message,
    });
    if message.starts_with("Thread ") && message.ends_with(TAKEN) {
        error["threadIdTaken"] = json!(true);
    }
    failed(error)
}

/// The first words of a message, for the name of a folder.
fn words(message: &str) -> String {
    let lower = message.to_lowercase();
    let mut out = String::new();
    for word in lower
        .split(|letter: char| !letter.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
    {
        if out.len() + word.len() > 40 {
            break;
        }
        if !out.is_empty() {
            out.push('-');
        }
        out.push_str(word);
    }
    out
}

/// A folder of its own for a thread that belongs to no project.
pub async fn scratch_folder(root: &Path, message: &str, thread: &str) -> Result<PathBuf, Failure> {
    let id: String = thread
        .to_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    tokio::fs::create_dir_all(root).await?;
    let (date, words) = (time::now()[..10].to_owned(), words(message));
    for end in [&id[id.len().saturating_sub(8)..], &id, &time::uuid()] {
        let parts = [date.as_str(), &words, end];
        let name = parts
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let folder = root.join(name);
        match tokio::fs::create_dir(&folder).await {
            Ok(()) => return Ok(folder),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    Err("no free name for the folder of the thread".into())
}

/// A copy of the project on a branch of its own, made by Git.
async fn worktree(
    app: &App,
    project_root: &str,
    strategy: &Value,
    branch: String,
) -> Result<(PathBuf, String), String> {
    use crate::extra::run_git;
    let root = Path::new(project_root);
    let base_folder = app
        .identity
        .data_dir
        .parent()
        .unwrap_or(&app.identity.data_dir)
        .join("worktrees");
    let name = root.file_name().unwrap_or_default();
    // Two branches can look the same once their slashes are gone.
    let end: String = time::random::<8>()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let folder = base_folder
        .join(name)
        .join(format!("{}-{end}", branch.replace(['/', '\\', ':'], "-")));
    tokio::fs::create_dir_all(folder.parent().unwrap_or(&base_folder))
        .await
        .map_err(|error| format!("The folder for the worktree could not be made: {error}"))?;
    let mut base = strategy["baseRef"].as_str().unwrap_or("HEAD").to_owned();
    if strategy["startFromOrigin"] == true && base != "HEAD" && !base.starts_with("origin/") {
        // Without a network it starts from what is known here.
        let _ = run_git(root, &["fetch", "origin", &base]).await;
        let remote = format!("origin/{base}");
        if run_git(root, &["rev-parse", "--verify", "--quiet", &remote])
            .await
            .is_ok()
        {
            base = remote;
        }
    }
    let path = folder.to_string_lossy().into_owned();
    run_git(root, &["worktree", "add", "-b", &branch, &path, &base]).await?;
    Ok((folder, branch))
}

async fn launch(call: Call) -> Outcome {
    let (app, mut input) = (call.app, call.payload);
    if input["outside"].is_string()
        && let Err(message) = crate::outside::prepare(&app, &mut input).await?
    {
        return Ok(Err(refused(&input, &message)));
    }
    let (thread, project) = (
        text(&input, "threadId").to_owned(),
        text(&input, "projectId").to_owned(),
    );
    let command = text(&input, "commandId").to_owned();
    // Both ids may be left to the server.
    if input["initialMessage"].is_object() && input["initialMessage"]["messageId"].is_null() {
        input["initialMessage"]["messageId"] = json!(time::uuid());
    }
    let thread = if thread.is_empty() {
        // Asked again, it is the thread that was made the first time.
        let asked = command.clone();
        let made: Option<String> = app
            .db
            .read(move |tx| {
                let mut statement = tx.prepare_cached(
                    "SELECT aggregate_id FROM orchestration_command_receipts
                     WHERE command_id = ?1 AND aggregate_kind = 'thread' AND status = 'accepted'",
                )?;
                Ok(statement.query_row([asked], |row| row.get(0)).optional()?)
            })
            .await?;
        made.unwrap_or_else(time::uuid)
    } else {
        thread
    };
    input["threadId"] = json!(thread);
    if [&thread, &project, &command]
        .iter()
        .any(|text| text.is_empty())
        || !input["initialMessage"].is_object()
        || !super::is_access_mode(text(&input, "runtimeMode"))
        || !super::is_interaction_mode(text(&input, "interactionMode"))
    {
        return Ok(Err(crate::rpc::defect("Invalid input.")));
    }
    let (asked, id) = (command.clone(), project.clone());
    let (known, root) = app
        .db
        .write(move |tx| {
            let root: Option<String> = tx
                .query_row(
                    "SELECT workspace_root FROM projection_projects WHERE project_id = ?1 AND deleted_at IS NULL",
                    [&id],
                    |row| row.get(0),
                )
                .optional()?;
            Ok((events::receipt(tx, &asked)?, root))
        })
        .await?;
    match known {
        // The app asks again when it did not get the answer.
        Some(Receipt::Accepted(sequence)) => return answer(&app, &thread, sequence, true).await,
        Some(Receipt::Rejected(message)) => return Ok(Err(refused(&input, &message))),
        None => {}
    }
    let Some(root) = root else {
        return Ok(Err(refused(
            &input,
            &format!("Project {project} was not found."),
        )));
    };
    let instance = text(&input["modelSelection"], "instanceId").to_owned();
    let accounts = super::accounts::all(&app.settings.get());
    if !super::accounts::is_on(&accounts, &project, &instance) {
        let message = super::accounts::off(&project, &instance);
        return Ok(Err(refused(&input, &message)));
    }
    let Some(driver) = super::accounts::driver_of(&accounts, &instance) else {
        let message = format!("The Rust server cannot run {instance} yet, only Claude and Codex.");
        return Ok(Err(refused(&input, &message)));
    };
    let strategy = input["workspaceStrategy"].clone();
    let said = text(&input["initialMessage"], "text").to_owned();
    // A folder with a part missing would look complete to the agent.
    let several = strategy["repositories"].as_array().is_some_and(|all| {
        all.iter()
            .any(|one| Path::new(text(one, "path")) != Path::new(&root))
    });
    if several {
        let message = "The Rust server cannot make a worktree of several repositories yet. Choose the project folder itself.";
        return Ok(Err(refused(&input, message)));
    }
    let mut branch = strategy["branch"].clone();
    let chosen = branch.as_str().map(str::to_owned);
    let own_folder = match text(&strategy, "type") {
        "worktree" => true,
        "existing_worktree" => chosen.is_some(),
        _ => false,
    };
    // It takes a while, so it begins before the worktree.
    let making = own_folder
        .then(|| branch_names::make(&app, &project, &input["initialMessage"], chosen.as_deref()))
        .flatten();
    let (folder, preparation) = match text(&strategy, "type") {
        "worktree" => match worktree(
            &app,
            &root,
            &strategy,
            chosen.unwrap_or_else(|| branch_names::first_name(&app, &project, &thread)),
        )
        .await
        {
            Ok((folder, name)) => {
                branch = json!(name);
                (
                    Some(folder.to_string_lossy().into_owned()),
                    strategy.clone(),
                )
            }
            Err(message) => return Ok(Err(refused(&input, &message))),
        },
        "existing_worktree" => (
            strategy["worktreePath"].as_str().map(str::to_owned),
            strategy.clone(),
        ),
        _ if root == *app.identity.scratch => {
            let folder = scratch_folder(Path::new(&root), &said, &thread).await?;
            let folder = folder.to_string_lossy().into_owned();
            let preparation = json!({ "type": "existing_worktree", "worktreePath": folder });
            (Some(folder), preparation)
        }
        _ => {
            if branch.is_null() {
                let head = ["symbolic-ref", "--quiet", "--short", "HEAD"];
                if let Ok(name) = crate::extra::run_git(Path::new(&root), &head).await {
                    branch = json!(name.trim());
                }
            }
            (None, strategy.clone())
        }
    };
    let attachments = input["initialMessage"]["attachments"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut files = Vec::new();
    let before = attachments.clone();
    if !attachments.is_empty() {
        let (data_dir, owner) = (app.identity.data_dir.clone(), thread.clone());
        let claimed = tokio::task::spawn_blocking(move || {
            crate::attachments::claim(&data_dir, &owner, &attachments)
        })
        .await?;
        match claimed {
            Ok(claimed) => {
                let first = &mut input["initialMessage"];
                crate::attachments::follow_ids(first, &before, &claimed.attachments);
                first["attachments"] = claimed.attachments.into();
                files = claimed.files;
            }
            Err(message) => return Ok(Err(refused(&input, &message))),
        }
    }
    let place = Place {
        cwd: folder.clone().unwrap_or(root),
        worktree: folder,
        branch,
        preparation,
        driver,
    };
    let naming = making.zip(
        place
            .worktree
            .clone()
            .zip(place.branch.as_str().map(str::to_owned)),
    );
    let asked = input.clone();
    let stored = app.db.write(move |tx| store(tx, &asked, &place)).await?;
    match stored {
        Ok((run, sequence)) => {
            let mut then = Vec::new();
            match naming {
                Some((making, (folder, old))) => {
                    branch_names::rename_and_start(&app, &thread, &run, folder.into(), old, making);
                }
                None => then.push(Then::Start(run)),
            }
            if makes_title(&input) {
                then.push(Then::Title(text(&input, "commandId").to_owned()));
            }
            let _ = carry_out(&app, &thread, then).await;
            answer(&app, &thread, sequence, false).await
        }
        Err(message) => {
            crate::attachments::release(&files);
            Ok(Err(refused(&input, &message)))
        }
    }
}

/// `sequence` is of the command that stored the message; `resumed` says that it was stored before.
async fn answer(app: &App, thread: &str, sequence: i64, resumed: bool) -> Outcome {
    let id = thread.to_owned();
    let projection = app.db.read(move |tx| projection(tx, &id)).await?;
    let answer = json!({
        "threadId": thread, "projection": projection, "resumed": resumed, "sequence": sequence,
    });
    Ok(Ok(answer.to_string()))
}

/// `/compact` says nothing about what the thread is for.
fn makes_title(input: &Value) -> bool {
    let first = text(&input["initialMessage"], "text").trim();
    input["generateTitle"] == true && first != "/compact"
}

struct Place {
    cwd: String,
    worktree: Option<String>,
    branch: Value,
    preparation: Value,
    driver: &'static str,
}

fn store(
    tx: &Transaction,
    input: &Value,
    place: &Place,
) -> Result<Result<(String, i64), String>, Failure> {
    let (id, command, now) = (
        text(input, "threadId"),
        text(input, "commandId"),
        time::now(),
    );
    let selection = &input["modelSelection"];
    let instance = text(selection, "instanceId");
    let meta = json!({ "providerInstanceId": instance });
    let mut events = Vec::new();
    let fields = json!({
        "title": input["title"], "projectId": input["projectId"], "providerInstanceId": instance,
        "modelSelection": selection, "runtimeMode": input["runtimeMode"],
        "interactionMode": input["interactionMode"], "branch": place.branch,
        "worktreePath": place.worktree, "updatedAt": now,
    });
    let mut thread = match get(tx, Table::Threads, id)? {
        Some(known) if input["reuseExistingThread"] == true && known["deletedAt"].is_null() => {
            if !list(tx, Table::Runs, id, "LIMIT 1")?.is_empty() {
                return Ok(Err(format!("Thread {id} already has messages.")));
            }
            known
        }
        Some(_) => return Ok(Err(format!("Thread {id} {TAKEN}"))),
        None => json!({
            "id": id, "createdBy": "user", "creationSource": input["creationSource"].as_str().unwrap_or("web"),
            "pullRequests": [], "activeProviderThreadId": null,
            "lineage": { "parentThreadId": null, "relationshipToParent": null, "rootThreadId": id },
            "forkedFrom": null, "createdAt": now, "archivedAt": null, "settledOverride": null,
            "settledAt": null, "snoozedUntil": null, "snoozedAt": null, "lastVisitedAt": null,
            "deletedAt": null,
        }),
    };
    let is_new = thread["title"].is_null();
    merge(&mut thread, &fields);
    if input["group"].is_object() {
        thread["group"] = input["group"].clone();
    }
    if input["continues"].is_object() {
        thread["continues"] = input["continues"].clone();
    }
    if is_new {
        events.push(Event::new("thread.created", thread.clone(), meta.clone()));
    }
    thread["lastVisitedAt"] = json!(now);
    let conversation = new_conversation(id, instance, place.driver, 1, &now);
    let conversation_id = text(&conversation, "id").to_owned();
    thread["activeProviderThreadId"] = json!(conversation_id);
    events.push(Event::new(
        "provider-thread.updated",
        conversation,
        json!({ "driver": place.driver, "providerInstanceId": instance }),
    ));
    if makes_title(input) {
        thread["titleRegeneration"] = titles::wanted(command, &now);
        let kind = json!({ "type": "initial", "messageId": input["initialMessage"]["messageId"] });
        titles::ask(tx, id, command, &kind)?;
    }
    events.push(Event::new("thread.metadata-updated", thread, meta));
    let first = &input["initialMessage"];
    let new = NewRun {
        thread: id,
        ordinal: 1,
        selection,
        instance,
        conversation: &conversation_id,
        message: text(first, "messageId"),
        status: "starting",
        queue_position: None,
        now: &now,
    };
    let (mut run_events, run_id, name) = new.events(tx, &place.cwd)?;
    run_events[0].payload["workspacePreparation"] = place.preparation.clone();
    let (run, meta) = (run_events[0].payload.clone(), run_events[0].meta.clone());
    events.append(&mut run_events);
    let mut message = json!({
        "id": first["messageId"], "threadId": id, "runId": run_id, "nodeId": format!("node:run:{name}"),
        "role": "user", "text": first["text"], "streaming": false, "createdBy": "user",
        "attachments": first["attachments"].as_array().cloned().unwrap_or_default(),
        "creationSource": input["creationSource"].as_str().unwrap_or("web"), "createdAt": now, "updatedAt": now,
    });
    if first["context"].is_object() {
        message["context"] = first["context"].clone();
    }
    let row = message_row(&message, &run, "turn_start", "completed", None);
    events.push(Event::new("message.updated", message, meta.clone()));
    events.push(Event::new("turn-item.updated", row, meta.clone()));
    let preparing = format!("workspace-preparation:{run_id}");
    events.push(Event::new(
        "turn-item.updated",
        json!({
            "id": ids::item("turn-item", place.driver, &preparing), "threadId": id, "runId": run_id,
            "nodeId": run["rootNodeId"], "providerThreadId": conversation_id, "providerTurnId": null,
            "nativeItemRef": null, "parentItemId": null, "ordinal": 0, "status": "completed",
            "title": "Workspace ready", "startedAt": now, "completedAt": now, "updatedAt": now,
            "type": "command_execution", "input": "Preparing workspace", "exitCode": 0,
            "output": "Workspace preparation completed.",
        }),
        meta,
    ));
    let last = events::append(tx, id, Some(command), events)?;
    events::write_receipt(tx, (command, "thread.create"), ("thread", id), Ok(last))?;
    leave_work(tx, id, command, "provider-turn.start", &run_id, &[])?;
    Ok(Ok((run_id, last)))
}

#[cfg(test)]
mod tests {
    use super::words;

    #[test]
    fn names_a_folder_after_the_message() {
        assert_eq!(words("Hello there, friend!"), "hello-there-friend");
        assert_eq!(words("ü"), "");
    }
}
