//! Small questions about threads: their names, who belongs to whom, and the lists that the
//! thread list itself leaves out. The originals are in `ProjectionStore.ts` and `ws.ts`.

use super::{input, invalid, offer, paths};
use crate::db::Failure;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use crate::{shell, thread};
use rusqlite::{Connection, ToSql, params_from_iter};
use serde::Deserialize;
use serde_json::{Map, Value, json};

const METHODS: [&str; 6] = [
    "orchestration.getArchivedShellSnapshot",
    "orchestration.getOlderSettledThreads",
    "orchestration.getThreadFamily",
    "orchestration.getThreadLinkMetadata",
    "orchestration.getThreadTitles",
    "orchestration.getWorktreeThreadIds",
];

pub fn register(registry: &mut Registry) {
    for method in METHODS {
        offer(registry, method, move |call| answer(method, call));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ids {
    thread_ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Family {
    thread_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Worktree {
    worktree_path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cursor {
    settled_at: String,
    thread_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Older {
    before: Cursor,
    project_ids: Option<Vec<String>>,
    limit: u32,
}

fn ids_json(ids: &[String]) -> String {
    json!(ids).to_string()
}

fn titles(connection: &Connection, ids: &[String], links: bool) -> Result<String, Failure> {
    let mut query = connection.prepare_cached(
        "SELECT thread_id, title, project_id FROM orchestration_v2_projection_threads
         WHERE deleted_at IS NULL AND thread_id IN (SELECT value FROM json_each(?1))",
    )?;
    let mut rows = query.query([ids_json(ids)])?;
    let mut found = Map::new();
    while let Some(row) = rows.next()? {
        let title: String = row.get(1)?;
        let value = if links {
            json!({ "title": title, "projectId": row.get::<_, String>(2)? })
        } else {
            title.into()
        };
        found.insert(row.get(0)?, value);
    }
    Ok(Value::from(found).to_string())
}

fn family(connection: &Connection, thread_id: &str) -> Result<String, Failure> {
    let threads = shell::threads(
        connection,
        "AND t.archived_at IS NULL
         AND CASE WHEN json_valid(t.payload_json)
           THEN json_extract(t.payload_json, '$.lineage.rootThreadId') END = (
             SELECT json_extract(member.payload_json, '$.lineage.rootThreadId')
             FROM orchestration_v2_projection_threads member WHERE member.thread_id = ?1)
         ORDER BY t.updated_at, t.thread_id",
        &[&thread_id],
    )?;
    let sequence = thread::snapshot_sequence(connection)?;
    let threads = threads.join(",");
    Ok(format!(
        r#"{{"snapshotSequence":{sequence},"threads":[{threads}]}}"#
    ))
}

fn archived(connection: &Connection) -> Result<String, Failure> {
    let threads = shell::threads(
        connection,
        "AND t.archived_at IS NOT NULL ORDER BY t.updated_at, t.thread_id",
        &[],
    )?;
    Ok(format!(
        r#"{{"schemaVersion":2,"snapshotSequence":{},"projects":[{}],"threads":[{}]}}"#,
        thread::snapshot_sequence(connection)?,
        shell::projects(connection)?.join(","),
        threads.join(",")
    ))
}

const OLDER_SETTLED: &str = "
    FROM orchestration_v2_projection_threads t
    WHERE t.deleted_at IS NULL AND t.archived_at IS NULL
      AND json_extract(t.payload_json, '$.lineage.relationshipToParent') IS NOT 'subagent'
      AND json_extract(t.payload_json, '$.lineage.sideChat') IS NOT 1
      AND json_extract(t.payload_json, '$.lineage.workflowStep') IS NOT 1
      AND json_extract(t.payload_json, '$.settledOverride') = 'settled'
      AND (json_extract(t.payload_json, '$.delegatedFrom.environmentId') IS NULL
        OR json_extract(t.payload_json, '$.delegatedFrom.threadId') IS NULL)
      AND (json_extract(t.payload_json, '$.settledAt') < ?1
        OR (?2 IS NOT NULL AND json_extract(t.payload_json, '$.settledAt') = ?1
          AND t.thread_id > ?2))
      AND (?3 IS NULL OR t.project_id IN (SELECT value FROM json_each(?3)))";

fn older_settled(connection: &Connection, asked: &Older) -> Result<String, Failure> {
    let projects = asked.project_ids.as_deref().map(ids_json);
    let parameters: [&dyn ToSql; 3] =
        [&asked.before.settled_at, &asked.before.thread_id, &projects];
    let sequence = thread::snapshot_sequence(connection)?;
    if asked.limit == 0 {
        let mut query = connection.prepare_cached(&format!(
            "SELECT t.project_id, count(*) {OLDER_SETTLED} GROUP BY t.project_id"
        ))?;
        let counts = query
            .query_map(parameters, |row| {
                let project: String = row.get(0)?;
                Ok(json!({ "projectId": project, "count": row.get::<_, i64>(1)? }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let page = json!({ "snapshotSequence": sequence, "threads": [], "counts": counts });
        return Ok(page.to_string());
    }
    let mut query = connection.prepare_cached(&format!(
        "SELECT t.thread_id {OLDER_SETTLED}
         ORDER BY json_extract(t.payload_json, '$.settledAt') DESC, t.thread_id LIMIT ?4"
    ))?;
    let page = params_from_iter(parameters.into_iter().chain([&asked.limit as &dyn ToSql]));
    let ids = query
        .query_map(page, |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut threads = Vec::with_capacity(ids.len());
    for id in &ids {
        threads.extend(shell::threads(connection, "AND t.thread_id = ?1", &[id])?);
    }
    let threads = threads.join(",");
    Ok(format!(
        r#"{{"snapshotSequence":{sequence},"threads":[{threads}],"counts":[]}}"#
    ))
}

/// How many threads a search finds by their names.
const NAMED: usize = 15;

/// Rows for a search among the threads that the list leaves out: those whose name, branch or project
/// has every word, and those with one of the messages that were found.
pub fn older_found(
    connection: &Connection,
    query: &str,
    before: &str,
    projects: &Value,
    with_messages: &[String],
) -> Result<(i64, Vec<String>), Failure> {
    let query = crate::message_search::folded(query);
    let words: Vec<&str> = query.split_whitespace().collect();
    let projects = projects.is_array().then(|| projects.to_string());
    let mut statement = connection.prepare_cached(&format!(
        "SELECT t.thread_id, t.title, json_extract(t.payload_json, '$.branch'),
           (SELECT p.title FROM projection_projects p WHERE p.project_id = t.project_id)
         {OLDER_SETTLED} ORDER BY json_extract(t.payload_json, '$.settledAt') DESC, t.thread_id"
    ))?;
    let mut rows = statement.query(rusqlite::params![before, None::<String>, projects])?;
    let mut named = Vec::new();
    let mut said = Vec::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let title = crate::message_search::folded(&row.get::<_, String>(1)?);
        let around: [Option<String>; 2] = [row.get(2)?, row.get(3)?];
        let around =
            crate::message_search::folded(&around.map(Option::unwrap_or_default).join(" "));
        let has = |word: &&str| title.contains(*word) || around.contains(*word);
        if !words.is_empty() && words.iter().all(has) {
            // The app sorts all it has by its own rules, so this only decides who gets in.
            let place = if title.starts_with(&query) {
                0
            } else if title.contains(&query) {
                1
            } else {
                2
            };
            named.push((place, id));
        } else if with_messages.contains(&id) {
            said.push(id);
        }
    }
    named.sort_by_key(|(place, _)| *place);
    let mut threads = Vec::new();
    let mut left_over = said;
    for (at, (_, id)) in named.into_iter().enumerate() {
        if at < NAMED {
            threads.extend(shell::threads(connection, "AND t.thread_id = ?1", &[&id])?);
        } else if with_messages.contains(&id) {
            left_over.push(id);
        }
    }
    for id in &left_over {
        threads.extend(shell::threads(connection, "AND t.thread_id = ?1", &[id])?);
    }
    Ok((thread::snapshot_sequence(connection)?, threads))
}

/// The threads that work in a folder or below it, archived ones included.
fn in_worktree(connection: &Connection, folder: &str) -> Result<String, Failure> {
    let mut query = connection.prepare_cached(
        "SELECT thread_id, json_extract(payload_json, '$.worktreePath')
         FROM orchestration_v2_projection_threads
         WHERE deleted_at IS NULL AND json_extract(payload_json, '$.worktreePath') IS NOT NULL",
    )?;
    let bound = query
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<(String, String)>, _>>()?;
    let real_folder = paths::real(folder);
    let mut known = std::collections::HashMap::new();
    let ids: Vec<_> = bound
        .into_iter()
        .filter(|(_, path)| {
            paths::same_or_inside(folder, path) || {
                let real = known
                    .entry(path.clone())
                    .or_insert_with(|| paths::real(path));
                paths::same_or_inside(&real_folder, real)
            }
        })
        .map(|(id, _)| id)
        .collect();
    Ok(json!({ "threadIds": ids }).to_string())
}

type Read = Box<dyn FnOnce(&Connection) -> Result<String, Failure> + Send>;

fn plan(method: &str, payload: &Value) -> Result<(Read, &'static str), Value> {
    Ok(match method {
        "orchestration.getThreadTitles" => {
            let Ids { thread_ids } = input(payload)?;
            (
                Box::new(move |connection| titles(connection, &thread_ids, false)),
                "Failed to load thread titles",
            )
        }
        "orchestration.getThreadLinkMetadata" => {
            let Ids { thread_ids } = input(payload)?;
            (
                Box::new(move |connection| titles(connection, &thread_ids, true)),
                "Failed to load thread link metadata",
            )
        }
        "orchestration.getThreadFamily" => {
            let Family { thread_id } = input(payload)?;
            (
                Box::new(move |connection| family(connection, &thread_id)),
                "Failed to load the thread family",
            )
        }
        "orchestration.getWorktreeThreadIds" => {
            let Worktree { worktree_path } = input(payload)?;
            if worktree_path.trim().is_empty() {
                return Err(invalid());
            }
            (
                Box::new(move |connection| in_worktree(connection, worktree_path.trim())),
                "Failed to load the worktree's threads",
            )
        }
        "orchestration.getOlderSettledThreads" => {
            let asked: Older = input(payload)?;
            if asked.limit > 50 {
                return Err(invalid());
            }
            (
                Box::new(move |connection| older_settled(connection, &asked)),
                "Failed to load older settled threads",
            )
        }
        _ => (
            Box::new(archived),
            "Failed to load archived thread snapshot",
        ),
    })
}

async fn answer(method: &str, call: Call) -> Outcome {
    let (read, message) = match plan(method, &call.payload) {
        Ok(plan) => plan,
        Err(refused) => return Ok(Err(refused)),
    };
    Ok(call.app.db.read(read).await.map_err(|error| {
        eprintln!("{message}: {error}");
        failed(json!({ "_tag": "OrchestrationV2GetShellSnapshotError", "message": message }))
    }))
}
