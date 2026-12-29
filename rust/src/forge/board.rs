//! Kanban & Project Boards across GitHub Projects v2, GitLab Issue Boards,
//! Gitea / Forgejo Projects, label-driven Issue Kanban, and a local per-repo Kanban board.

use crate::forge::api::{
    ApiError, ForgeClient, normalize_gitea_issue, normalize_github_issue, normalize_gitlab_issue,
};
use crate::forge::remote::ForgeKind;
use crate::forge::store::{LocalBoard, LocalCard, LocalColumn, load_local_board, save_local_board};
use crate::time;
use serde_json::{Value, json};
use std::path::Path;

/// Standard label-driven Kanban column definitions (used as universal issue Kanban on any forge).
pub const LABEL_COLUMNS: [(&str, &str, &str, &str); 5] = [
    ("backlog", "Backlog", "#8c91aa", ""),
    ("todo", "To Do", "#51a2ff", "status:todo"),
    (
        "in-progress",
        "In Progress",
        "#ffb900",
        "status:in-progress",
    ),
    ("review", "Review", "#a684ff", "status:review"),
    ("done", "Done", "#00bc7d", "status:done"),
];

pub fn load_board(
    client: &ForgeClient,
    data_dir: &Path,
    repo_key: &str,
    requested_id: Option<&str>,
) -> Value {
    let mut boards: Vec<Value> = Vec::new();
    let mut active_board: Option<Value> = None;
    let mut note: Option<String> = None;

    // 1. Discover remote boards on the forge (if not plain Git).
    if client.kind != ForgeKind::Plain {
        match client.kind {
            ForgeKind::Github => {
                if let Ok(gh_projects) = list_github_projects(client) {
                    for proj in gh_projects {
                        boards.push(proj);
                    }
                }
                boards.push(json!({
                    "id": "issues-kanban",
                    "name": "Issues Kanban",
                    "source": "labels",
                }));
            }
            ForgeKind::Gitlab => {
                if let Ok(gl_boards) = list_gitlab_boards(client) {
                    for b in gl_boards {
                        boards.push(b);
                    }
                }
                boards.push(json!({
                    "id": "issues-kanban",
                    "name": "Issues Kanban",
                    "source": "labels",
                }));
            }
            ForgeKind::Gitea => {
                if let Ok(gt_projects) = list_gitea_projects(client) {
                    for p in gt_projects {
                        boards.push(p);
                    }
                }
                boards.push(json!({
                    "id": "issues-kanban",
                    "name": "Issues Kanban",
                    "source": "labels",
                }));
            }
            ForgeKind::Plain => {}
        }
    }

    // Local Kanban board is always available on every repo.
    boards.push(json!({
        "id": "local",
        "name": "Local Board",
        "source": "local",
    }));

    let chosen_id = requested_id
        .filter(|id| !id.is_empty() && boards.iter().any(|b| b["id"] == *id))
        .map(str::to_owned)
        .or_else(|| {
            boards
                .first()
                .and_then(|b| b["id"].as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "local".to_owned());

    let chosen_meta = boards
        .iter()
        .find(|b| b["id"] == chosen_id)
        .cloned()
        .unwrap_or_else(|| json!({ "id": "local", "name": "Local Board", "source": "local" }));
    let source = chosen_meta["source"].as_str().unwrap_or("local");

    match source {
        "github_project" => match load_github_project(client, &chosen_id) {
            Ok(board) => active_board = Some(board),
            Err(err) => {
                note = Some(format!(
                    "Could not load GitHub Project ({}). Showing Issues Kanban instead.",
                    err.message
                ));
            }
        },
        "gitlab_board" => match load_gitlab_board(client, &chosen_id) {
            Ok(board) => active_board = Some(board),
            Err(err) => {
                note = Some(format!(
                    "Could not load GitLab Board ({}). Showing Issues Kanban instead.",
                    err.message
                ));
            }
        },
        "gitea_project" => match load_gitea_project(client, &chosen_id) {
            Ok(board) => active_board = Some(board),
            Err(err) => {
                note = Some(format!(
                    "Could not load Gitea Project ({}). Showing Issues Kanban instead.",
                    err.message
                ));
            }
        },
        "labels" => match load_label_kanban(client) {
            Ok(board) => active_board = Some(board),
            Err(err) => {
                note = Some(format!(
                    "Could not load remote issues ({}). Showing Local Board instead.",
                    err.message
                ));
            }
        },
        _ => {}
    }

    let board = active_board.unwrap_or_else(|| {
        if source == "local" {
            local_board_to_json(&load_local_board(data_dir, repo_key))
        } else {
            load_label_kanban(client)
                .unwrap_or_else(|_| local_board_to_json(&load_local_board(data_dir, repo_key)))
        }
    });

    json!({
        "boards": boards,
        "active": board,
        "note": note,
    })
}

pub fn apply_board_action(
    client: &ForgeClient,
    data_dir: &Path,
    repo_key: &str,
    payload: &Value,
) -> Result<Value, ApiError> {
    let source = payload["source"].as_str().unwrap_or("local");
    let op = payload["op"].as_str().unwrap_or_default();

    match (source, op) {
        ("local", _) => apply_local_action(data_dir, repo_key, payload),
        ("labels", "moveCard") => move_label_kanban_card(client, payload),
        ("labels", "createCard") => create_label_kanban_card(client, payload),
        ("gitlab_board", "moveCard") => move_gitlab_board_card(client, payload),
        ("gitlab_board", "createCard") => create_gitlab_board_card(client, payload),
        ("github_project", "moveCard") => move_github_project_card(client, payload),
        ("github_project", "createCard") => create_github_project_card(client, payload),
        ("gitea_project", "moveCard") => move_gitea_project_card(client, payload),
        ("gitea_project", "createCard") => create_gitea_project_card(client, payload),
        _ => Err(ApiError::status(
            400,
            "Unsupported board action for this board type.",
        )),
    }
}

// ---------------------------------------------------------------------------
// Local Kanban Board
// ---------------------------------------------------------------------------

fn local_board_to_json(board: &LocalBoard) -> Value {
    json!({
        "id": board.id,
        "name": board.name,
        "source": "local",
        "columns": board.columns.iter().map(|col| {
            json!({
                "id": col.id,
                "name": col.name,
                "color": col.color,
                "cards": col.cards.iter().map(|card| {
                    json!({
                        "id": card.id,
                        "title": card.title,
                        "body": card.body,
                        "kind": "note",
                        "state": if col.id == "done" { "closed" } else { "open" },
                        "labels": card.labels,
                        "author": "",
                        "webUrl": "",
                    })
                }).collect::<Vec<_>>(),
            })
        }).collect::<Vec<_>>(),
    })
}

fn apply_local_action(data_dir: &Path, repo_key: &str, payload: &Value) -> Result<Value, ApiError> {
    let mut board = load_local_board(data_dir, repo_key);
    let op = payload["op"].as_str().unwrap_or_default();
    match op {
        "createCard" => {
            let col_id = payload["columnId"].as_str().unwrap_or("todo");
            let title = payload["title"].as_str().unwrap_or_default().trim();
            if title.is_empty() {
                return Err(ApiError::status(400, "Card title cannot be empty."));
            }
            let body = payload["body"].as_str().unwrap_or_default().to_owned();
            let card = LocalCard {
                id: format!("card-{}", time::now_ms()),
                title: title.to_owned(),
                body,
                labels: Vec::new(),
                created_at: time::now(),
            };
            if let Some(col) = board.columns.iter_mut().find(|c| c.id == col_id) {
                col.cards.push(card);
            } else if let Some(first) = board.columns.first_mut() {
                first.cards.push(card);
            }
        }
        "moveCard" => {
            let card_id = payload["cardId"].as_str().unwrap_or_default();
            let to_col = payload["toColumn"].as_str().unwrap_or_default();
            let mut found = None;
            for col in &mut board.columns {
                if let Some(idx) = col.cards.iter().position(|c| c.id == card_id) {
                    found = Some(col.cards.remove(idx));
                    break;
                }
            }
            let Some(card) = found else {
                return Err(ApiError::status(404, "Card not found."));
            };
            let Some(dest) = board.columns.iter_mut().find(|c| c.id == to_col) else {
                return Err(ApiError::status(404, "Target column not found."));
            };
            dest.cards.push(card);
        }
        "deleteCard" => {
            let card_id = payload["cardId"].as_str().unwrap_or_default();
            for col in &mut board.columns {
                col.cards.retain(|c| c.id != card_id);
            }
        }
        "addColumn" => {
            let name = payload["name"].as_str().unwrap_or_default().trim();
            if name.is_empty() {
                return Err(ApiError::status(400, "Column name cannot be empty."));
            }
            let id = slugify(name);
            if !board.columns.iter().any(|c| c.id == id) {
                board.columns.push(LocalColumn {
                    id,
                    name: name.to_owned(),
                    color: "#51a2ff".to_owned(),
                    cards: Vec::new(),
                });
            }
        }
        _ => return Err(ApiError::status(400, "Unknown local board action.")),
    }
    save_local_board(data_dir, repo_key, &board)
        .map_err(|err| ApiError::network(format!("Could not save board: {err}")))?;
    Ok(local_board_to_json(&board))
}

fn slugify(name: &str) -> String {
    let slug: String = name
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let trimmed = slug.trim_matches('-').to_owned();
    if trimmed.is_empty() {
        format!("col-{}", time::now_ms())
    } else {
        trimmed
    }
}

// ---------------------------------------------------------------------------
// Label-driven Issues Kanban (works on GitHub, GitLab, Gitea/Forgejo)
// ---------------------------------------------------------------------------

pub fn column_for_issue(state: &str, labels: &[String]) -> &'static str {
    if state.eq_ignore_ascii_case("closed") {
        return "done";
    }
    let has = |needle: &str| {
        labels
            .iter()
            .any(|l| l.eq_ignore_ascii_case(needle) || l.to_ascii_lowercase().contains(needle))
    };
    if has("status:done") || has("done") {
        "done"
    } else if has("status:review") || has("in review") || has("review") {
        "review"
    } else if has("status:in-progress")
        || has("in progress")
        || has("in-progress")
        || has("doing")
        || has("wip")
    {
        "in-progress"
    } else if has("status:todo") || has("to do") || has("todo") || has("ready") {
        "todo"
    } else {
        "backlog"
    }
}

pub fn load_label_kanban(client: &ForgeClient) -> Result<Value, ApiError> {
    let issues = fetch_all_issues_for_board(client)?;
    let mut columns: Vec<(String, String, String, Vec<Value>)> = LABEL_COLUMNS
        .iter()
        .map(|(id, name, color, _)| {
            (
                (*id).to_owned(),
                (*name).to_owned(),
                (*color).to_owned(),
                Vec::new(),
            )
        })
        .collect();

    for issue in issues {
        let state = issue["state"].as_str().unwrap_or("open");
        let labels: Vec<String> = issue["labels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        let col_id = column_for_issue(state, &labels);
        let number = issue["number"].as_u64().unwrap_or(0);
        let card = json!({
            "id": format!("issue-{number}"),
            "number": number,
            "title": issue["title"].as_str().unwrap_or_default(),
            "body": issue["body"].as_str().unwrap_or_default(),
            "kind": "issue",
            "state": state,
            "labels": labels,
            "author": issue["author"].as_str().unwrap_or_default(),
            "webUrl": issue["webUrl"].as_str().unwrap_or_default(),
        });
        if let Some(col) = columns.iter_mut().find(|(id, ..)| id == col_id) {
            col.3.push(card);
        }
    }

    Ok(json!({
        "id": "issues-kanban",
        "name": "Issues Kanban",
        "source": "labels",
        "columns": columns.into_iter().map(|(id, name, color, cards)| {
            json!({ "id": id, "name": name, "color": color, "cards": cards })
        }).collect::<Vec<_>>(),
    }))
}

fn fetch_all_issues_for_board(client: &ForgeClient) -> Result<Vec<Value>, ApiError> {
    match client.kind {
        ForgeKind::Github => {
            let slug = client.repo_slug();
            let raw = client.get_json(&format!(
                "repos/{slug}/issues?state=all&per_page=60&sort=updated&direction=desc"
            ))?;
            Ok(raw
                .as_array()
                .into_iter()
                .flatten()
                .filter(|item| item.get("pull_request").is_none())
                .map(normalize_github_issue)
                .collect())
        }
        ForgeKind::Gitlab => {
            let project = client.gitlab_project();
            let raw = client.get_json(&format!(
                "projects/{project}/issues?state=all&per_page=60&order_by=updated_at"
            ))?;
            Ok(raw
                .as_array()
                .into_iter()
                .flatten()
                .map(normalize_gitlab_issue)
                .collect())
        }
        ForgeKind::Gitea => {
            let slug = client.repo_slug();
            let raw = client.get_json(&format!(
                "repos/{slug}/issues?state=all&type=issues&limit=60"
            ))?;
            Ok(raw
                .as_array()
                .into_iter()
                .flatten()
                .map(normalize_gitea_issue)
                .collect())
        }
        ForgeKind::Plain => Ok(Vec::new()),
    }
}

fn move_label_kanban_card(client: &ForgeClient, payload: &Value) -> Result<Value, ApiError> {
    let number = payload["number"]
        .as_u64()
        .ok_or_else(|| ApiError::status(400, "Missing issue number."))?;
    let to_col = payload["toColumn"].as_str().unwrap_or("backlog");
    let current = client.fetch_issue_detail(number)?;
    let mut labels: Vec<String> = current["labels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .filter(|l| {
            let lower = l.to_ascii_lowercase();
            !lower.starts_with("status:")
                && !matches!(
                    lower.as_str(),
                    "todo"
                        | "to do"
                        | "in progress"
                        | "in-progress"
                        | "doing"
                        | "review"
                        | "in review"
                        | "done"
                )
        })
        .collect();

    if let Some((_, _, _, label)) = LABEL_COLUMNS.iter().find(|(id, ..)| *id == to_col)
        && !label.is_empty()
    {
        labels.push((*label).to_owned());
    }
    let next_state = if to_col == "done" { "closed" } else { "open" };
    client.issue_update_labels(number, &labels, Some(next_state))?;
    load_label_kanban(client)
}

fn create_label_kanban_card(client: &ForgeClient, payload: &Value) -> Result<Value, ApiError> {
    let title = payload["title"].as_str().unwrap_or_default().trim();
    if title.is_empty() {
        return Err(ApiError::status(400, "Title cannot be empty."));
    }
    let body = payload["body"].as_str().unwrap_or_default();
    let col_id = payload["columnId"].as_str().unwrap_or("todo");
    let mut labels = Vec::new();
    if let Some((_, _, _, label)) = LABEL_COLUMNS.iter().find(|(id, ..)| *id == col_id)
        && !label.is_empty()
    {
        labels.push((*label).to_owned());
    }
    let created = client.issue_create(title, body, &labels)?;
    if col_id == "done"
        && let Some(number) = created["number"].as_u64()
    {
        let _ = client.issue_set_state(number, true);
    }
    load_label_kanban(client)
}

// ---------------------------------------------------------------------------
// GitHub Projects v2 (GraphQL)
// ---------------------------------------------------------------------------

fn list_github_projects(client: &ForgeClient) -> Result<Vec<Value>, ApiError> {
    if client.token.is_empty() {
        return Ok(Vec::new());
    }
    let query = r#"
        query($owner: String!, $repo: String!) {
            repository(owner: $owner, name: $repo) {
                projectsV2(first: 10) {
                    nodes { id title closed }
                }
            }
        }
    "#;
    let res = client.github_graphql(
        query,
        json!({ "owner": client.remote.owner, "repo": client.remote.repo }),
    )?;
    let nodes = res["data"]["repository"]["projectsV2"]["nodes"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    Ok(nodes
        .into_iter()
        .filter(|n| n["closed"] != true)
        .filter_map(|n| {
            let id = n["id"].as_str()?.to_owned();
            let name = n["title"].as_str().unwrap_or("Project").to_owned();
            Some(json!({ "id": id, "name": name, "source": "github_project" }))
        })
        .collect())
}

fn load_github_project(client: &ForgeClient, project_id: &str) -> Result<Value, ApiError> {
    let query = r#"
        query($id: ID!) {
            node(id: $id) {
                ... on ProjectV2 {
                    id
                    title
                    fields(first: 20) {
                        nodes {
                            ... on ProjectV2SingleSelectField {
                                id
                                name
                                options { id name color }
                            }
                        }
                    }
                    items(first: 80) {
                        nodes {
                            id
                            fieldValueByName(name: "Status") {
                                ... on ProjectV2ItemFieldSingleSelectValue { optionId name }
                            }
                            content {
                                __typename
                                ... on DraftIssue { title body }
                                ... on Issue {
                                    number title body state url
                                    author { login }
                                    labels(first: 10) { nodes { name } }
                                }
                                ... on PullRequest {
                                    number title body state url
                                    author { login }
                                    labels(first: 10) { nodes { name } }
                                }
                            }
                        }
                    }
                }
            }
        }
    "#;
    let res = client.github_graphql(query, json!({ "id": project_id }))?;
    let node = &res["data"]["node"];
    let title = node["title"].as_str().unwrap_or("Project");
    let status_field = node["fields"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|f| {
            f["name"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case("Status"))
        })
        .or_else(|| {
            node["fields"]["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|f| f["options"].is_array())
        });

    let field_id = status_field
        .and_then(|f| f["id"].as_str())
        .unwrap_or_default();
    let mut columns: Vec<(String, String, String, Vec<Value>)> = vec![(
        "__none__".to_owned(),
        "No Status".to_owned(),
        "#8c91aa".to_owned(),
        Vec::new(),
    )];
    if let Some(options) = status_field.and_then(|f| f["options"].as_array()) {
        for opt in options {
            let id = opt["id"].as_str().unwrap_or_default().to_owned();
            let name = opt["name"].as_str().unwrap_or("Column").to_owned();
            let color = github_option_color(opt["color"].as_str().unwrap_or_default()).to_owned();
            columns.push((id, name, color, Vec::new()));
        }
    }

    for item in node["items"]["nodes"].as_array().into_iter().flatten() {
        let item_id = item["id"].as_str().unwrap_or_default();
        let opt_id = item["fieldValueByName"]["optionId"]
            .as_str()
            .unwrap_or("__none__");
        let content = &item["content"];
        let kind = match content["__typename"].as_str().unwrap_or_default() {
            "PullRequest" => "pr",
            "Issue" => "issue",
            _ => "note",
        };
        let labels: Vec<String> = content["labels"]["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|l| l["name"].as_str().map(str::to_owned))
            .collect();
        let card = json!({
            "id": item_id,
            "itemId": item_id,
            "number": content["number"].as_u64(),
            "title": content["title"].as_str().unwrap_or("(Untitled)"),
            "body": content["body"].as_str().unwrap_or_default(),
            "kind": kind,
            "state": content["state"].as_str().unwrap_or("open").to_ascii_lowercase(),
            "labels": labels,
            "author": content["author"]["login"].as_str().unwrap_or_default(),
            "webUrl": content["url"].as_str().unwrap_or_default(),
        });
        if let Some(col) = columns.iter_mut().find(|(id, ..)| id == opt_id) {
            col.3.push(card);
        } else {
            columns[0].3.push(card);
        }
    }

    // Hide the synthetic "No Status" column if it has no cards and other columns exist.
    if columns.len() > 1 && columns[0].3.is_empty() {
        columns.remove(0);
    }

    Ok(json!({
        "id": project_id,
        "name": title,
        "source": "github_project",
        "fieldId": field_id,
        "columns": columns.into_iter().map(|(id, name, color, cards)| {
            json!({ "id": id, "name": name, "color": color, "cards": cards })
        }).collect::<Vec<_>>(),
    }))
}

fn github_option_color(color: &str) -> &'static str {
    match color {
        "GREEN" => "#00bc7d",
        "BLUE" => "#51a2ff",
        "YELLOW" | "ORANGE" => "#ffb900",
        "PURPLE" | "PINK" => "#a684ff",
        "RED" => "#db4b4b",
        _ => "#8c91aa",
    }
}

fn move_github_project_card(client: &ForgeClient, payload: &Value) -> Result<Value, ApiError> {
    let project_id = payload["boardId"].as_str().unwrap_or_default();
    let item_id = payload["itemId"]
        .as_str()
        .or_else(|| payload["cardId"].as_str())
        .unwrap_or_default();
    let field_id = payload["fieldId"].as_str().unwrap_or_default();
    let to_col = payload["toColumn"].as_str().unwrap_or_default();

    if to_col == "__none__" {
        let mutation = r#"
            mutation($projectId: ID!, $itemId: ID!, $fieldId: ID!) {
                clearProjectV2ItemFieldValue(input: { projectId: $projectId, itemId: $itemId, fieldId: $fieldId }) {
                    projectV2Item { id }
                }
            }
        "#;
        client.github_graphql(
            mutation,
            json!({ "projectId": project_id, "itemId": item_id, "fieldId": field_id }),
        )?;
    } else {
        let mutation = r#"
            mutation($projectId: ID!, $itemId: ID!, $fieldId: ID!, $optionId: String!) {
                updateProjectV2ItemFieldValue(input: {
                    projectId: $projectId,
                    itemId: $itemId,
                    fieldId: $fieldId,
                    value: { singleSelectOptionId: $optionId }
                }) {
                    projectV2Item { id }
                }
            }
        "#;
        client.github_graphql(
            mutation,
            json!({
                "projectId": project_id,
                "itemId": item_id,
                "fieldId": field_id,
                "optionId": to_col,
            }),
        )?;
    }
    load_github_project(client, project_id)
}

fn create_github_project_card(client: &ForgeClient, payload: &Value) -> Result<Value, ApiError> {
    let project_id = payload["boardId"].as_str().unwrap_or_default();
    let title = payload["title"].as_str().unwrap_or_default().trim();
    if title.is_empty() {
        return Err(ApiError::status(400, "Title cannot be empty."));
    }
    let body = payload["body"].as_str().unwrap_or_default();
    let mutation = r#"
        mutation($projectId: ID!, $title: String!, $body: String!) {
            addProjectV2DraftIssue(input: { projectId: $projectId, title: $title, body: $body }) {
                projectItem { id }
            }
        }
    "#;
    let added = client.github_graphql(
        mutation,
        json!({ "projectId": project_id, "title": title, "body": body }),
    )?;
    let field_id = payload["fieldId"].as_str().unwrap_or_default();
    let col_id = payload["columnId"].as_str().unwrap_or_default();
    if let Some(item_id) = added["data"]["addProjectV2DraftIssue"]["projectItem"]["id"].as_str()
        && !field_id.is_empty()
        && !col_id.is_empty()
        && col_id != "__none__"
    {
        let _ = move_github_project_card(
            client,
            &json!({
                "boardId": project_id,
                "itemId": item_id,
                "fieldId": field_id,
                "toColumn": col_id,
            }),
        );
    }
    load_github_project(client, project_id)
}

// ---------------------------------------------------------------------------
// GitLab Issue Boards
// ---------------------------------------------------------------------------

fn list_gitlab_boards(client: &ForgeClient) -> Result<Vec<Value>, ApiError> {
    let project = client.gitlab_project();
    let raw = client.get_json(&format!("projects/{project}/boards"))?;
    Ok(raw
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| {
            let id = b["id"].as_u64()?.to_string();
            let name = b["name"].as_str().unwrap_or("Board").to_owned();
            Some(json!({ "id": id, "name": name, "source": "gitlab_board" }))
        })
        .collect())
}

fn load_gitlab_board(client: &ForgeClient, board_id: &str) -> Result<Value, ApiError> {
    let project = client.gitlab_project();
    let board = client.get_json(&format!("projects/{project}/boards/{board_id}"))?;
    let lists = board["lists"].as_array().cloned().unwrap_or_default();
    let issues = fetch_all_issues_for_board(client)?;

    struct GitlabCol {
        id: String,
        name: String,
        color: String,
        label: Option<String>,
        cards: Vec<Value>,
    }

    let mut columns = vec![GitlabCol {
        id: "__open__".to_owned(),
        name: "Open".to_owned(),
        color: "#8c91aa".to_owned(),
        label: None,
        cards: Vec::new(),
    }];
    let mut list_labels: Vec<String> = Vec::new();
    for list in &lists {
        if let Some(label) = list["label"]["name"].as_str() {
            let color = list["label"]["color"]
                .as_str()
                .unwrap_or("#51a2ff")
                .to_owned();
            list_labels.push(label.to_owned());
            columns.push(GitlabCol {
                id: format!("label:{label}"),
                name: label.to_owned(),
                color,
                label: Some(label.to_owned()),
                cards: Vec::new(),
            });
        }
    }
    columns.push(GitlabCol {
        id: "__closed__".to_owned(),
        name: "Closed".to_owned(),
        color: "#00bc7d".to_owned(),
        label: None,
        cards: Vec::new(),
    });

    for issue in issues {
        let state = issue["state"].as_str().unwrap_or("open");
        let labels: Vec<String> = issue["labels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        let number = issue["number"].as_u64().unwrap_or(0);
        let card = json!({
            "id": format!("issue-{number}"),
            "number": number,
            "title": issue["title"].as_str().unwrap_or_default(),
            "body": issue["body"].as_str().unwrap_or_default(),
            "kind": "issue",
            "state": state,
            "labels": labels,
            "author": issue["author"].as_str().unwrap_or_default(),
            "webUrl": issue["webUrl"].as_str().unwrap_or_default(),
        });
        if state == "closed" {
            if let Some(closed) = columns.last_mut() {
                closed.cards.push(card);
            }
            continue;
        }
        let mut placed = false;
        for col in &mut columns {
            if let Some(req_label) = &col.label
                && labels.iter().any(|l| l.eq_ignore_ascii_case(req_label))
            {
                col.cards.push(card.clone());
                placed = true;
                break;
            }
        }
        if !placed {
            columns[0].cards.push(card);
        }
    }

    Ok(json!({
        "id": board_id,
        "name": board["name"].as_str().unwrap_or("Board"),
        "source": "gitlab_board",
        "listLabels": list_labels,
        "columns": columns.into_iter().map(|col| {
            json!({ "id": col.id, "name": col.name, "color": col.color, "cards": col.cards })
        }).collect::<Vec<_>>(),
    }))
}

fn move_gitlab_board_card(client: &ForgeClient, payload: &Value) -> Result<Value, ApiError> {
    let board_id = payload["boardId"].as_str().unwrap_or_default();
    let number = payload["number"]
        .as_u64()
        .ok_or_else(|| ApiError::status(400, "Missing issue number."))?;
    let to_col = payload["toColumn"].as_str().unwrap_or("__open__");
    let list_labels: Vec<String> = payload["listLabels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();

    let current = client.fetch_issue_detail(number)?;
    let mut labels: Vec<String> = current["labels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .filter(|l| !list_labels.iter().any(|ll| ll.eq_ignore_ascii_case(l)))
        .collect();
    if let Some(label) = to_col.strip_prefix("label:") {
        labels.push(label.to_owned());
    }
    let state = if to_col == "__closed__" {
        "closed"
    } else {
        "open"
    };
    client.issue_update_labels(number, &labels, Some(state))?;
    load_gitlab_board(client, board_id)
}

fn create_gitlab_board_card(client: &ForgeClient, payload: &Value) -> Result<Value, ApiError> {
    let board_id = payload["boardId"].as_str().unwrap_or_default();
    let title = payload["title"].as_str().unwrap_or_default().trim();
    if title.is_empty() {
        return Err(ApiError::status(400, "Title cannot be empty."));
    }
    let body = payload["body"].as_str().unwrap_or_default();
    let col_id = payload["columnId"].as_str().unwrap_or("__open__");
    let mut labels = Vec::new();
    if let Some(label) = col_id.strip_prefix("label:") {
        labels.push(label.to_owned());
    }
    let created = client.issue_create(title, body, &labels)?;
    if col_id == "__closed__"
        && let Some(number) = created["number"].as_u64()
    {
        let _ = client.issue_set_state(number, true);
    }
    load_gitlab_board(client, board_id)
}

// ---------------------------------------------------------------------------
// Gitea / Forgejo Projects
// ---------------------------------------------------------------------------

fn list_gitea_projects(client: &ForgeClient) -> Result<Vec<Value>, ApiError> {
    let slug = client.repo_slug();
    let raw = client.get_json(&format!("repos/{slug}/projects?state=open"))?;
    Ok(raw
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let id = p["id"].as_u64()?.to_string();
            let name = p["title"].as_str().unwrap_or("Project").to_owned();
            Some(json!({ "id": id, "name": name, "source": "gitea_project" }))
        })
        .collect())
}

fn load_gitea_project(client: &ForgeClient, project_id: &str) -> Result<Value, ApiError> {
    let slug = client.repo_slug();
    let proj = client.get_json(&format!("repos/{slug}/projects/{project_id}"))?;
    let cols_raw = client.get_json(&format!("projects/{project_id}/columns"))?;
    let mut columns = Vec::new();
    for col in cols_raw.as_array().into_iter().flatten() {
        let col_id = col["id"].as_u64().unwrap_or(0);
        let col_name = col["title"].as_str().unwrap_or("Column");
        let color = col["color"]
            .as_str()
            .filter(|c| !c.is_empty())
            .unwrap_or("#51a2ff");
        let issues = client
            .get_json(&format!("projects/columns/{col_id}/issues"))
            .ok()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default();
        let cards: Vec<Value> = issues
            .iter()
            .map(|raw| {
                let norm = normalize_gitea_issue(raw);
                let number = norm["number"].as_u64().unwrap_or(0);
                json!({
                    "id": format!("issue-{number}"),
                    "number": number,
                    "title": norm["title"],
                    "body": norm["body"],
                    "kind": "issue",
                    "state": norm["state"],
                    "labels": norm["labels"],
                    "author": norm["author"],
                    "webUrl": norm["webUrl"],
                })
            })
            .collect();
        columns.push(json!({
            "id": col_id.to_string(),
            "name": col_name,
            "color": color,
            "cards": cards,
        }));
    }
    Ok(json!({
        "id": project_id,
        "name": proj["title"].as_str().unwrap_or("Project"),
        "source": "gitea_project",
        "columns": columns,
    }))
}

fn move_gitea_project_card(client: &ForgeClient, payload: &Value) -> Result<Value, ApiError> {
    let project_id = payload["boardId"].as_str().unwrap_or_default();
    let number = payload["number"]
        .as_u64()
        .ok_or_else(|| ApiError::status(400, "Missing issue number."))?;
    let to_col: u64 = payload["toColumn"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| ApiError::status(400, "Invalid target column."))?;
    let slug = client.repo_slug();
    // Move issue to target column on Gitea/Forgejo.
    client
        .send_json(
            "POST",
            &format!("projects/columns/{to_col}/move"),
            Some(&json!({ "issues": [{ "issue_id": number, "index": 0 }] })),
        )
        .or_else(|_| {
            // Fallback: update issue's project_column_id if supported.
            client.send_json(
                "PATCH",
                &format!("repos/{slug}/issues/{number}"),
                Some(&json!({ "project_column_id": to_col })),
            )
        })?;
    load_gitea_project(client, project_id)
}

fn create_gitea_project_card(client: &ForgeClient, payload: &Value) -> Result<Value, ApiError> {
    let project_id = payload["boardId"].as_str().unwrap_or_default();
    let title = payload["title"].as_str().unwrap_or_default().trim();
    if title.is_empty() {
        return Err(ApiError::status(400, "Title cannot be empty."));
    }
    let body = payload["body"].as_str().unwrap_or_default();
    let created = client.issue_create(title, body, &[])?;
    if let Some(number) = created["number"].as_u64()
        && let Some(col_id) = payload["columnId"].as_str()
    {
        let _ = move_gitea_project_card(
            client,
            &json!({ "boardId": project_id, "number": number, "toColumn": col_id }),
        );
    }
    load_gitea_project(client, project_id)
}
