//! The project tools.

use super::access::calling_thread;
use super::tools::{Answer, ToolCall, refuse};
use crate::db::Failure;
use crate::{App, shell};
use serde_json::{Map, Value, json};

const PAGE: usize = 20;
const MAX_PAGE: usize = 100;

/// The fields in the order in which agents are used to reading them.
const FIELDS: [&str; 15] = [
    "id",
    "title",
    "workspaceRoot",
    "repositoryIdentity",
    "faviconPath",
    "projectIcon",
    "defaultModelSelection",
    "defaultThreadEnvMode",
    "autoPull",
    "scripts",
    "trackedFolders",
    "pinnedAt",
    "archivedAt",
    "createdAt",
    "updatedAt",
];

async fn all(app: &App) -> Result<Vec<Value>, Failure> {
    let rows = app.db.read(shell::projects).await?;
    rows.iter()
        .map(|row| {
            let mut row: Value = serde_json::from_str(row)?;
            let mut project = Map::new();
            for name in FIELDS {
                project.insert(name.to_owned(), row[name].take());
            }
            project.insert("deletedAt".to_owned(), Value::Null);
            Ok(project.into())
        })
        .collect()
}

/// Linked computers are not part of this server, so no other environment is known.
pub fn elsewhere(call: &ToolCall) -> bool {
    let asked = call.arguments["environmentId"].as_str();
    asked.is_some_and(|asked| asked != &*call.app.identity.environment_id)
}

pub async fn list(call: ToolCall) -> Answer {
    if elsewhere(&call) {
        return Ok(Err(not_linked(&call)));
    }
    if let Err(refusal) = calling_thread(&call).await? {
        return Ok(Err(refusal));
    }
    let number = |name: &str| call.arguments[name].as_u64().map(|number| number as usize);
    let start = number("cursor").unwrap_or(0);
    let limit = number("limit").unwrap_or(PAGE).min(MAX_PAGE);
    let projects = all(&call.app).await?;
    let more = start + limit < projects.len();
    let page: Vec<Value> = projects.into_iter().skip(start).take(limit).collect();
    let next = more.then_some(start + limit);
    Ok(Ok(json!({ "projects": page, "nextCursor": next })))
}

pub fn not_linked(call: &ToolCall) -> super::tools::Refusal {
    let asked = call.arguments["environmentId"].as_str().unwrap_or_default();
    refuse(
        "invalid_request",
        format!(
            "This environment is not linked to {asked}. t3_environment_links lists the linked ones."
        ),
    )
}

pub async fn read(call: ToolCall) -> Answer {
    if elsewhere(&call) {
        return Ok(Err(not_linked(&call)));
    }
    if let Err(refusal) = calling_thread(&call).await? {
        return Ok(Err(refusal));
    }
    let projects = all(&call.app).await?;
    let found = projects
        .into_iter()
        .find(|project| project["id"] == call.arguments["projectId"]);
    Ok(found.ok_or_else(|| refuse("invalid_request", "The project was not found.")))
}
