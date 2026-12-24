//! Keeps the state of a project's files after each run, as hidden Git commits that belong to no
//! branch. The names are those of `CheckpointService.ts`, so both servers find them.

use crate::App;
use crate::commands;
use crate::db::Failure;
use crate::events::{self, Event, record, text};
use crate::files::git;
use crate::time::{self, part};
use crate::turn::{Write, merge};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A project too large for this gets no checkpoint, and the thread goes on.
const LIMIT: Duration = Duration::from_secs(60);
/// The agent waits for the first one, so it may not take long.
const FIRST_LIMIT: Duration = Duration::from_secs(5);

/// The hidden Git name of a thread's checkpoint.
pub fn reference(scope: &str, ordinal: i64) -> String {
    let digest: String = Sha256::digest(scope)
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!(
        "refs/t3/orchestration-v2/checkpoints/{}/ordinal/{ordinal}",
        URL_SAFE_NO_PAD.encode(digest)
    )
}

async fn run(cwd: &Path, index: Option<&Path>, arguments: &[&str]) -> Option<String> {
    let mut command = git(cwd);
    if let Some(index) = index {
        command.env("GIT_INDEX_FILE", index);
    }
    for who in ["AUTHOR", "COMMITTER"] {
        command.env(format!("GIT_{who}_NAME"), "Slop Factory");
        command.env(
            format!("GIT_{who}_EMAIL"),
            "t3code@users.noreply.github.com",
        );
    }
    let output = command.args(arguments).output().await.ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

struct Index(PathBuf);

impl Drop for Index {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let mut lock = self.0.clone().into_os_string();
        lock.push(".lock");
        let _ = std::fs::remove_file(lock);
    }
}

/// Stores all files that Git does not ignore. `None` where there is no Git, or it failed.
async fn snapshot(cwd: &Path, name: &str) -> Option<()> {
    run(cwd, None, &["rev-parse", "--is-inside-work-tree"])
        .await
        .filter(|answer| answer == "true")?;
    let index = Index(std::env::temp_dir().join(format!("slop-factory-{}.index", time::uuid())));
    // The project's own index says which files did not change, so Git need not read them again.
    if let Some(own) = run(
        cwd,
        None,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
    )
    .await
    {
        let _ = tokio::fs::copy(own, &index.0).await;
    }
    let own = Some(index.0.as_path());
    run(cwd, own, &["add", "-A", "--", "."]).await?;
    let tree = run(cwd, own, &["write-tree"]).await?;
    let message = format!("t3 checkpoint ref={name}");
    let mut arguments = vec!["commit-tree", &tree, "-m", &message];
    let head = run(cwd, None, &["rev-parse", "--verify", "-q", "HEAD^{commit}"]).await;
    if let Some(head) = &head {
        arguments.extend(["-p", head]);
    }
    let commit = run(cwd, None, &arguments).await?;
    run(cwd, None, &["update-ref", name, &commit])
        .await
        .map(drop)
}

/// The files that changed between two checkpoints and how much.
async fn changed(cwd: &Path, before: &str, after: &str) -> Vec<Value> {
    let list = run(
        cwd,
        None,
        &["diff", "--numstat", "-z", "--no-renames", before, after],
    )
    .await
    .unwrap_or_default();
    list.split('\0')
        .filter_map(|entry| {
            let mut parts = entry.splitn(3, '\t');
            let (added, removed, path) = (parts.next()?, parts.next()?, parts.next()?);
            // Git writes `-` for a file that is not text.
            let count = |text: &str| text.trim().parse::<i64>().unwrap_or(0);
            Some(json!({ "path": path, "kind": "modified", "additions": count(added), "deletions": count(removed) }))
        })
        .collect()
}

async fn folder(app: &App, scope_id: &str) -> Result<Option<String>, Failure> {
    let id = scope_id.to_owned();
    app.db
        .read(move |connection| {
            let Some(scope) = record(connection, "checkpoint_scopes", &id)? else {
                return Ok(None);
            };
            if let Some(cwd) = scope["cwd"].as_str() {
                return Ok(Some(cwd.to_owned()));
            }
            Ok(connection
                .query_row(
                    "SELECT coalesce(json_extract(t.payload_json, '$.worktreePath'), p.workspace_root)
                     FROM orchestration_v2_projection_threads t JOIN projection_projects p USING (project_id)
                     WHERE t.thread_id = ?1",
                    [text(&scope, "threadId")],
                    |row| row.get(0),
                )
                .ok())
        })
        .await
}

fn checkpoint(
    scope: &commands::ScopeOf,
    ordinal: i64,
    status: &str,
    files: Vec<Value>,
    now: &str,
) -> Value {
    let id = |ordinal: i64| format!("checkpoint:scope:{}:name:{ordinal}", part(&scope.id));
    json!({
        "id": id(ordinal), "threadId": scope.thread, "scopeId": scope.id,
        "runId": if ordinal == 0 { Value::Null } else { scope.run.as_str().into() }, "nodeId": scope.node,
        "parentCheckpointId": if ordinal == 0 { Value::Null } else { id(ordinal - 1).into() },
        "ordinalWithinScope": ordinal, "appRunOrdinal": if ordinal == 0 { Value::Null } else { ordinal.into() },
        "ref": reference(&scope.id, ordinal), "status": status, "files": files, "capturedAt": now,
    })
}

/// Before the first turn: what the files were before the agent touched them.
pub async fn baseline(app: &App, thread: &str, cwd: &str) {
    let scope = format!("checkpoint-scope:thread:{thread}:name:root");
    let name = reference(&scope, 0);
    let path = Path::new(cwd);
    let _ = app;
    if run(path, None, &["rev-parse", "--verify", "-q", &name])
        .await
        .is_none()
    {
        let _ = tokio::time::timeout(FIRST_LIMIT, snapshot(path, &name)).await;
    }
}

/// After a run: keeps the files and writes down which ones the run changed.
pub async fn capture(app: &App, thread: &str, run_id: &str) -> Result<(), Failure> {
    let scope_id = format!("checkpoint-scope:thread:{thread}:name:root");
    let id = run_id.to_owned();
    let Some(stored) = app
        .db
        .read(move |connection| record(connection, "runs", &id))
        .await?
    else {
        return Ok(());
    };
    let ordinal = stored["ordinal"].as_i64().unwrap_or_default();
    let cwd = folder(app, &scope_id).await?.unwrap_or_default();
    let path = PathBuf::from(&cwd);
    let (before, name) = (
        reference(&scope_id, ordinal - 1),
        reference(&scope_id, ordinal),
    );
    let kept = path.is_dir()
        && matches!(
            tokio::time::timeout(LIMIT, snapshot(&path, &name)).await,
            Ok(Some(()))
        );
    let files = if kept {
        changed(&path, &before, &name).await
    } else {
        Vec::new()
    };
    let first = kept
        && run(
            &path,
            None,
            &["rev-parse", "--verify", "-q", &reference(&scope_id, 0)],
        )
        .await
        .is_some();
    let (thread, run_id) = (thread.to_owned(), run_id.to_owned());
    app.db
        .write(move |transaction| {
            let (Some(run), Some(owner)) = (record(transaction, "runs", &run_id)?, record(transaction, "threads", &thread)?) else {
                return Ok(());
            };
            let Some(scope) = commands::scope(transaction, &run)? else {
                return Ok(());
            };
            if !owner["deletedAt"].is_null() {
                return Ok(());
            }
            let command = format!("command:effect:checkpoint.capture:{run_id}");
            if events::receipt(transaction, &command)?.is_some() {
                return Ok(());
            }
            let now = time::now();
            let of = commands::ScopeOf { id: scope_id, thread: thread.clone(), run: run_id.clone(), node: scope.root.clone() };
            let mut out: Vec<Event> = Vec::new();
            let zero = checkpoint(&of, 0, if first { "ready" } else { "missing" }, Vec::new(), &now);
            let known = record(transaction, "checkpoints", text(&zero, "id"))?;
            if known.as_ref().is_none_or(|known| known["status"] != "ready") {
                let mut event = scope.event("checkpoint.captured", Some(&scope.root), zero);
                event.run = None;
                out.push(event);
            }
            let this = checkpoint(&of, ordinal, if kept { "ready" } else { "missing" }, files.clone(), &now);
            let this_id = text(&this, "id").to_owned();
            out.push(scope.event("checkpoint.captured", Some(&scope.root), this));
            let mut item = json!({
                "id": format!("turn-item:provider:{}:native-item:{}", scope.driver, part(&format!("checkpoint:{this_id}"))),
                "threadId": thread, "runId": run_id, "nodeId": scope.root, "providerThreadId": scope.provider_thread,
                "providerTurnId": null, "nativeItemRef": null, "parentItemId": null, "ordinal": 0, "status": "completed",
                "title": null, "startedAt": now, "completedAt": now, "updatedAt": now, "type": "checkpoint",
                "checkpointId": this_id, "scopeId": of.id,
            });
            merge(&mut item, &json!({ "files": files }));
            out.push(scope.event("turn-item.updated", Some(&scope.root), item));
            let done: Write = scope.patch("run.updated", &run_id, json!({ "checkpointId": this_id }));
            out.extend(scope.resolve(transaction, vec![done])?);
            let sequence = events::store(transaction, Some(&command), out)?;
            events::accept(transaction, &command, "checkpoint.capture", ("thread", &thread), Ok(sequence))
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_the_original() {
        assert_eq!(
            reference(
                "checkpoint-scope:thread:bdea842a-91f3-4179-9a04-44c7b4e4f38c:name:root",
                0
            ),
            "refs/t3/orchestration-v2/checkpoints/NzU3ZTI4MzcxNzNmOGMxMGMxODIzNGJhMGFlNmZhZjg/ordinal/0"
        );
    }

    #[tokio::test]
    async fn keeps_files_without_touching_the_project() {
        let folder = std::env::temp_dir().join(time::uuid());
        std::fs::create_dir_all(&folder).unwrap();
        assert!(run(&folder, None, &["init", "-q"]).await.is_some());
        std::fs::write(folder.join(".gitignore"), "secret\n").unwrap();
        std::fs::write(folder.join("secret"), "x").unwrap();
        std::fs::write(folder.join("a"), "one\n").unwrap();
        // Also without any commit yet.
        assert!(snapshot(&folder, "refs/t3/test/0").await.is_some());
        std::fs::write(folder.join("a"), "one\ntwo\n").unwrap();
        std::fs::write(folder.join("ä b"), "new\n").unwrap();
        assert!(snapshot(&folder, "refs/t3/test/1").await.is_some());
        let files = changed(&folder, "refs/t3/test/0", "refs/t3/test/1").await;
        let paths: Vec<_> = files
            .iter()
            .map(|file| file["path"].as_str().unwrap())
            .collect();
        assert_eq!(paths, ["a", "ä b"]);
        assert_eq!(files[0]["additions"], 1);
        // Nothing is staged, and no branch was made.
        assert_eq!(
            run(&folder, None, &["diff", "--cached", "--name-only"])
                .await
                .unwrap(),
            ""
        );
        assert!(
            run(&folder, None, &["rev-parse", "--verify", "-q", "HEAD"])
                .await
                .is_none()
        );
        std::fs::remove_dir_all(folder).unwrap();
        assert!(
            snapshot(&std::env::temp_dir(), "refs/t3/test/2")
                .await
                .is_none()
        );
    }
}
