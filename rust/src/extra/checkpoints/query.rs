//! The changes of one turn, of several, or of a whole thread, from the snapshots around them.

use super::super::{input, offer};
use super::diff::{Comparison, MAX_BYTES, TRUNCATED, differs, patch, retained};
use super::git::commit_of;
use super::service::{nested, reference};
use crate::App;
use crate::db::Failure;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use rusqlite::{Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub fn register(registry: &mut Registry) {
    offer(registry, "orchestration.getTurnDiff", turn_diff);
    offer(registry, "orchestration.getFullThreadDiff", thread_diff);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Turns {
    thread_id: String,
    from_turn_count: u32,
    to_turn_count: u32,
    ignore_whitespace: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Whole {
    thread_id: String,
    to_turn_count: u32,
    ignore_whitespace: Option<bool>,
}

struct Scope {
    id: String,
    kind: String,
    cwd: String,
    label: Option<String>,
    repository: Option<String>,
}

struct Checkpoint {
    scope_id: String,
    run_id: Option<String>,
    ordinal: i64,
    turn: Option<i64>,
    status: String,
    reference: String,
}

struct Context {
    /// Turns that ended, however they ended. Each of those has a snapshot.
    settled: HashSet<String>,
    scopes: Vec<Scope>,
    checkpoints: Vec<Checkpoint>,
}

fn context(connection: &Connection, thread_id: &str) -> Result<Option<Context>, Failure> {
    let found = connection
        .prepare_cached("SELECT 1 FROM orchestration_v2_projection_threads WHERE thread_id = ?1")?
        .query_row([thread_id], |_| Ok(()))
        .optional()?;
    if found.is_none() {
        return Ok(None);
    }
    let settled = connection
        .prepare_cached(
            "SELECT run_id FROM orchestration_v2_projection_runs WHERE thread_id = ?1
               AND status IN ('completed', 'interrupted', 'cancelled', 'failed')",
        )?
        .query_map([thread_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let scopes = connection
        .prepare_cached(
            "SELECT scope_id, kind, json_extract(payload_json, '$.cwd'),
               json_extract(payload_json, '$.label'), json_extract(payload_json, '$.repositoryPath')
             FROM orchestration_v2_projection_checkpoint_scopes WHERE thread_id = ?1
             ORDER BY ordinal_within_parent, scope_id",
        )?
        .query_map([thread_id], |row| {
            Ok(Scope {
                id: row.get(0)?,
                kind: row.get(1)?,
                cwd: row.get(2)?,
                label: row.get(3)?,
                repository: row.get(4)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    let checkpoints = connection
        .prepare_cached(
            "SELECT scope_id, run_id, ordinal_within_scope, app_run_ordinal, status,
               json_extract(payload_json, '$.ref')
             FROM orchestration_v2_projection_checkpoints WHERE thread_id = ?1
             ORDER BY scope_id, ordinal_within_scope",
        )?
        .query_map([thread_id], |row| {
            Ok(Checkpoint {
                scope_id: row.get(0)?,
                run_id: row.get(1)?,
                ordinal: row.get(2)?,
                turn: row.get(3)?,
                status: row.get(4)?,
                reference: row.get(5)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(Some(Context {
        settled,
        scopes,
        checkpoints,
    }))
}

impl Context {
    /// The snapshots at the end of a turn, `missing` ones of a folder without Git included.
    fn turns(&self) -> impl Iterator<Item = &Checkpoint> {
        self.checkpoints.iter().filter(|checkpoint| {
            matches!(checkpoint.status.as_str(), "ready" | "missing")
                && checkpoint.turn.is_some()
                && self.ended(checkpoint)
        })
    }

    fn ended(&self, checkpoint: &Checkpoint) -> bool {
        let run = checkpoint.run_id.as_ref();
        run.is_some_and(|run| self.settled.contains(run))
    }

    fn of_scope<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Checkpoint> {
        self.checkpoints
            .iter()
            .filter(move |checkpoint| checkpoint.scope_id == id)
    }
}

async fn has_ref(cwd: &Path, reference: &str) -> bool {
    matches!(commit_of(cwd, reference).await, Ok(Some(_)))
}

/// The ref to compare with: the snapshot before the turns asked for, or the closest one there is.
async fn start_ref(
    context: &Context,
    asked: &Turns,
    end: &Checkpoint,
    end_scope: &Scope,
) -> Result<Option<String>, Failure> {
    let cwd = Path::new(&end_scope.cwd);
    let (from, to) = (
        i64::from(asked.from_turn_count),
        i64::from(asked.to_turn_count),
    );
    if from > 0 && to == from + 1 {
        // A capture compares with the snapshot right before it, whichever turn made that one.
        let before = context
            .of_scope(&end.scope_id)
            .find(|entry| entry.status != "stale" && entry.ordinal == end.ordinal - 1);
        if let Some(before) = before
            && (before.status == "ready" || has_ref(cwd, &before.reference).await)
        {
            return Ok(Some(before.reference.clone()));
        }
    }
    if from > 0 {
        let ready = context
            .turns()
            .find(|entry| entry.status == "ready" && entry.turn == Some(from));
        if let Some(ready) = ready {
            return Ok(Some(ready.reference.clone()));
        }
    } else {
        let Some(root) = context.scopes.iter().find(|scope| scope.kind == "root_run") else {
            return Ok(None);
        };
        let first = reference(&root.id, 0);
        let doubtful = context.of_scope(&root.id).any(|entry| {
            entry.ordinal == 0 && matches!(entry.status.as_str(), "missing" | "error")
        });
        // A lookup that fails must not count as "missing": that would show only a part.
        if !doubtful || commit_of(cwd, &first).await?.is_some() {
            return Ok(Some(first));
        }
    }
    let mut candidates: Vec<&Checkpoint> = context
        .of_scope(&end_scope.id)
        .filter(|entry| {
            entry.status != "stale"
                && (entry.run_id.is_none() || context.ended(entry))
                && if from == 0 {
                    entry.ordinal > 0
                } else {
                    entry.turn == Some(from) && entry.run_id.is_some()
                }
                && entry.ordinal < end.ordinal
        })
        .collect();
    candidates.sort_by_key(|entry| entry.ordinal);
    for candidate in candidates {
        if candidate.status == "ready" || has_ref(cwd, &candidate.reference).await {
            return Ok(Some(candidate.reference.clone()));
        }
    }
    Ok(None)
}

fn relative(from: &Path, to: &Path) -> String {
    let (from, to): (Vec<_>, Vec<_>) = (from.components().collect(), to.components().collect());
    let same = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let up = std::iter::repeat_n("..".to_owned(), from.len() - same);
    let down = to[same..]
        .iter()
        .map(|part| part.as_os_str().to_string_lossy().into_owned());
    up.chain(down).collect::<Vec<_>>().join("/")
}

/// The patches of the repositories that a thread reaches besides its own folder. They share the
/// room that the thread's own patch left.
async fn repositories(
    context: &Context,
    asked: &Turns,
    whitespace: bool,
    excluded: &HashMap<String, Vec<String>>,
    own: &Path,
    diff: &mut String,
) -> Vec<Value> {
    let mut left = MAX_BYTES.saturating_sub(diff.len());
    let mut found: Vec<Value> = Vec::new();
    if left <= TRUNCATED.len() && diff.ends_with(TRUNCATED) {
        return found;
    }
    let turns = i64::from(asked.from_turn_count)..=i64::from(asked.to_turn_count);
    let nothing = Vec::new();
    for scope in &context.scopes {
        let Some(repository) = &scope.repository else {
            continue;
        };
        // Only turns that changed it are recorded, each with the state before it.
        let ready: Vec<&Checkpoint> = context
            .of_scope(&scope.id)
            .filter(|entry| entry.status == "ready" && turns.contains(&entry.ordinal))
            .collect();
        let (Some(from), Some(to)) = (
            ready.first(),
            ready.iter().rfind(|entry| entry.run_id.is_some()),
        ) else {
            continue;
        };
        if from.ordinal == to.ordinal {
            continue;
        }
        let exclude = excluded.get(&scope.id).unwrap_or(&nothing);
        let cwd = Path::new(&scope.cwd);
        let compared = async {
            let (from, to) = (&from.reference, &to.reference);
            let comparison = Comparison::between(cwd, from, to, whitespace, exclude).await?;
            Ok::<_, Failure>((differs(&comparison).await?, comparison))
        };
        let comparison = match compared.await {
            Ok((true, comparison)) => comparison,
            Ok((false, _)) => continue,
            Err(error) => {
                eprintln!("The changes of a repository could not be read: {error}");
                continue;
            }
        };
        if left <= TRUNCATED.len() {
            // Only the mark would fit, so the last patch gets it when something is left out.
            let last = found.last().and_then(|last| last["diff"].as_str());
            if last.unwrap_or(diff).ends_with(TRUNCATED) {
                break;
            }
            if retained(&comparison)
                .await
                .is_some_and(|kept| kept.is_empty())
            {
                continue;
            }
            match found.last_mut() {
                None => *diff += TRUNCATED,
                Some(last) => {
                    let text = last["diff"].as_str().unwrap_or_default().to_owned();
                    last["diff"] = (text + TRUNCATED).into();
                }
            }
            break;
        }
        let part = patch(&comparison, left).await.unwrap_or_else(|error| {
            eprintln!("The changes of a repository could not be read: {error}");
            String::new()
        });
        if part.is_empty() {
            continue;
        }
        left = left.saturating_sub(part.len());
        let folder = cwd.file_name().unwrap_or_default().to_string_lossy();
        found.push(json!({
            "name": scope.label.as_deref().unwrap_or(&folder),
            "repositoryPath": repository,
            "relativePath": relative(own, cwd),
            "diff": part,
        }));
    }
    found
}

fn answer(asked: &Turns, diff: &str, repositories: Option<Vec<Value>>) -> String {
    let mut answer = json!({
        "threadId": asked.thread_id,
        "fromTurnCount": asked.from_turn_count,
        "toTurnCount": asked.to_turn_count,
        "diff": diff,
    });
    if let Some(repositories) = repositories {
        answer["repositories"] = repositories.into();
    }
    answer.to_string()
}

/// `Err` says why there is nothing to show. The app gets one plain sentence instead.
async fn load(app: &App, asked: &Turns) -> Result<String, Failure> {
    if asked.from_turn_count == asked.to_turn_count {
        return Ok(answer(asked, "", None));
    }
    let thread_id = asked.thread_id.clone();
    let context = app
        .db
        .read(move |connection| context(connection, &thread_id))
        .await?
        .ok_or("no such thread")?;
    let to = i64::from(asked.to_turn_count);
    let end = context
        .turns()
        .find(|entry| entry.turn == Some(to))
        .ok_or("no snapshot of that turn")?;
    let scope = context
        .scopes
        .iter()
        .find(|scope| scope.id == end.scope_id)
        .ok_or("no folder for that turn")?;
    let own = Path::new(&scope.cwd);
    let whitespace = asked.ignore_whitespace.unwrap_or(true);
    let several = context
        .scopes
        .iter()
        .any(|scope| scope.repository.is_some());
    let excluded = if several {
        let reached = context.scopes.iter().filter(|scope| {
            scope.repository.is_some()
                && context
                    .of_scope(&scope.id)
                    .any(|entry| entry.run_id.is_some() && entry.ordinal <= to)
        });
        let folders: Vec<(String, String)> = std::iter::once(scope)
            .chain(reached)
            .map(|scope| (scope.id.clone(), scope.cwd.clone()))
            .collect();
        nested(&folders).await
    } else {
        HashMap::new()
    };
    let mut diff = String::new();
    if end.status == "ready" {
        let from = start_ref(&context, asked, end, scope)
            .await?
            .ok_or("no snapshot from before those turns")?;
        let nothing = Vec::new();
        let exclude = excluded.get(&scope.id).unwrap_or(&nothing);
        let comparison =
            Comparison::between(own, &from, &end.reference, whitespace, exclude).await?;
        diff = patch(&comparison, MAX_BYTES).await?;
    }
    let more = if several {
        Some(repositories(&context, asked, whitespace, &excluded, own, &mut diff).await)
    } else {
        None
    };
    Ok(answer(asked, &diff, more))
}

async fn turn_diff(call: Call) -> Outcome {
    let asked: Turns = match input(&call.payload) {
        Ok(asked) => asked,
        Err(refused) => return Ok(Err(refused)),
    };
    if asked.from_turn_count > asked.to_turn_count {
        return Ok(Err(super::super::invalid()));
    }
    Ok(load(&call.app, &asked).await.map_err(|error| {
        eprintln!("The changes of a turn could not be read: {error}");
        failed(json!({
            "_tag": "OrchestrationGetTurnDiffError",
            "message": "Failed to load turn diff",
        }))
    }))
}

async fn thread_diff(call: Call) -> Outcome {
    let asked: Whole = match input(&call.payload) {
        Ok(asked) => asked,
        Err(refused) => return Ok(Err(refused)),
    };
    let asked = Turns {
        thread_id: asked.thread_id,
        from_turn_count: 0,
        to_turn_count: asked.to_turn_count,
        ignore_whitespace: asked.ignore_whitespace,
    };
    Ok(load(&call.app, &asked).await.map_err(|error| {
        eprintln!("The changes of a thread could not be read: {error}");
        failed(json!({
            "_tag": "OrchestrationGetFullThreadDiffError",
            "message": "Failed to load full thread diff",
        }))
    }))
}
