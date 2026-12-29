//! Git forge integration (GitHub, GitHub Enterprise, GitLab, Gitea/Forgejo, and plain Git):
//! remote inspection, PRs/MRs, CI runs and logs, issues, Kanban/project boards, and repo settings.

mod api;
mod board;
mod remote;
mod store;
#[cfg(test)]
mod tests;

use crate::branches::Changed;
use crate::extra::run_git;
use crate::paths;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use crate::workspaces;
use api::{ApiError, ForgeClient};
use remote::{ForgeKind, LocalGitState, RemoteInfo, inspect_local};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub fn register(registry: &mut Registry) {
    let read = "orchestration:read";
    let write = "source-control:write";

    registry.method(
        "forge.inspect",
        read,
        |call| async move { inspect(call).await },
    );
    registry.method("forge.saveHost", "settings:write", |call| async move {
        save_host(call).await
    });
    registry.lasting(
        "forge.fetch",
        write,
        |call| async move { git_sync(call).await },
    );
    registry.method("forge.overview", read, |call| async move {
        overview(call).await
    });
    registry.method(
        "forge.board",
        read,
        |call| async move { get_board(call).await },
    );
    registry.lasting("forge.boardAction", write, |call| async move {
        board_action(call).await
    });
    registry.method("forge.prDetail", read, |call| async move {
        pr_detail(call).await
    });
    registry.lasting("forge.prAction", write, |call| async move {
        pr_action(call).await
    });
    registry.method(
        "forge.ciJobs",
        read,
        |call| async move { ci_jobs(call).await },
    );
    registry.method(
        "forge.ciLog",
        read,
        |call| async move { ci_log(call).await },
    );
    registry.lasting("forge.ciAction", write, |call| async move {
        ci_action(call).await
    });
    registry.method("forge.issueDetail", read, |call| async move {
        issue_detail(call).await
    });
    registry.lasting("forge.issueAction", write, |call| async move {
        issue_action(call).await
    });
    registry.method("forge.settings", read, |call| async move {
        get_settings(call).await
    });
    registry.lasting("forge.updateSettings", write, |call| async move {
        update_settings(call).await
    });
}

fn err_value(message: impl Into<String>) -> Value {
    failed(json!({ "_tag": "ForgeError", "message": message.into() }))
}

fn api_err(err: ApiError) -> Value {
    failed(json!({
        "_tag": "ForgeError",
        "status": err.status,
        "authRequired": err.auth_required,
        "message": err.message,
    }))
}

async fn checked_cwd(call: &Call) -> Result<PathBuf, Value> {
    let raw = call.text("cwd");
    if raw.is_empty() || !workspaces::knows(&call.app, &raw).await {
        return Err(err_value("This folder is not in a known project."));
    }
    Ok(paths::from_client(&raw))
}

async fn resolve_client(
    call: &Call,
) -> Result<(PathBuf, LocalGitState, RemoteInfo, ForgeClient), Value> {
    let cwd = checked_cwd(call).await?;
    let local = inspect_local(&cwd).await;
    let Some(remote) = local.remote.clone() else {
        return Err(err_value("This repository has no remote URL."));
    };
    let data_dir = call.app.identity.data_dir.clone();
    let host = remote.host.clone();
    let config = tokio::task::spawn_blocking(move || store::load_host(&data_dir, &host))
        .await
        .map_err(|_| err_value("Could not read host configuration."))?;
    let client = ForgeClient::new(remote.clone(), &config);
    Ok((cwd, local, remote, client))
}

fn inspect_response(local: &LocalGitState, data_dir: &Path) -> Value {
    let Some(remote) = &local.remote else {
        return json!({
            "hasRemote": false,
            "branch": local.branch,
            "defaultBranch": local.default_branch,
            "ahead": local.ahead,
            "behind": local.behind,
        });
    };
    let config = store::load_host(data_dir, &remote.host);
    let effective_kind = config.kind.unwrap_or(remote.detected_kind);
    let has_token = !store::resolve_token(&remote.host, effective_kind, &config).is_empty();
    let api_base = api::resolve_api_base(remote, effective_kind, &config.api_base);
    json!({
        "hasRemote": true,
        "remote": {
            "name": remote.name,
            "url": remote.url,
            "webUrl": remote.web_url,
            "host": remote.host,
            "owner": remote.owner,
            "repo": remote.repo,
            "path": remote.path,
            "kind": effective_kind.as_str(),
            "detectedKind": remote.detected_kind.as_str(),
        },
        "branch": local.branch,
        "defaultBranch": local.default_branch,
        "ahead": local.ahead,
        "behind": local.behind,
        "hasToken": has_token,
        "insecureTls": config.insecure_tls,
        "apiBase": config.api_base,
        "effectiveApiBase": api_base,
    })
}

async fn inspect(call: Call) -> Outcome {
    let cwd = match checked_cwd(&call).await {
        Ok(cwd) => cwd,
        Err(err) => return Ok(Err(err)),
    };
    let local = inspect_local(&cwd).await;
    let data_dir = call.app.identity.data_dir.clone();
    let answer = tokio::task::spawn_blocking(move || inspect_response(&local, &data_dir))
        .await
        .map_err(|err| err.to_string())?;
    Ok(Ok(answer.to_string()))
}

async fn save_host(call: Call) -> Outcome {
    let host = call.text("host");
    if host.trim().is_empty() {
        return Ok(Err(err_value("Host name is required.")));
    }
    let kind = call.payload["kind"]
        .as_str()
        .and_then(ForgeKind::from_str_opt);
    let token = call.payload["token"].as_str().map(str::to_owned);
    let clear_token = call.payload["clearToken"] == true;
    let api_base = call.payload["apiBase"].as_str().map(str::to_owned);
    let insecure_tls = call.payload["insecureTls"].as_bool();
    let data_dir = call.app.identity.data_dir.clone();
    let saved = tokio::task::spawn_blocking(move || {
        store::save_host(
            &data_dir,
            &host,
            kind,
            token,
            clear_token,
            api_base,
            insecure_tls,
        )
    })
    .await
    .map_err(|err| err.to_string())?;
    match saved {
        Ok(config) => Ok(Ok(json!({
            "saved": true,
            "hasToken": !config.token.is_empty(),
            "kind": config.kind.map(ForgeKind::as_str),
            "apiBase": config.api_base,
            "insecureTls": config.insecure_tls,
        })
        .to_string())),
        Err(err) => Ok(Err(err_value(format!(
            "Could not save host settings: {err}"
        )))),
    }
}

async fn git_sync(call: Call) -> Outcome {
    let cwd = match checked_cwd(&call).await {
        Ok(cwd) => cwd,
        Err(err) => return Ok(Err(err)),
    };
    let op = call.text("op");
    let args: &[&str] = match op.as_str() {
        "fetch" => &["fetch", "--prune"],
        "pull" => &["pull", "--ff-only"],
        "push" => &["push"],
        _ => return Ok(Err(err_value("Unknown sync operation."))),
    };
    match run_git(&cwd, args).await {
        Ok(output) => {
            call.app.shared::<Changed>().tell();
            let local = inspect_local(&cwd).await;
            let data_dir = call.app.identity.data_dir.clone();
            let info = tokio::task::spawn_blocking(move || inspect_response(&local, &data_dir))
                .await
                .map_err(|err| err.to_string())?;
            Ok(Ok(json!({ "output": output, "inspect": info }).to_string()))
        }
        Err(err) => Ok(Err(err_value(err))),
    }
}

async fn overview(call: Call) -> Outcome {
    let (_, local, _, client) = match resolve_client(&call).await {
        Ok(resolved) => resolved,
        Err(err) => return Ok(Err(err)),
    };
    let data_dir = call.app.identity.data_dir.clone();
    let result = tokio::task::spawn_blocking(move || {
        let info = inspect_response(&local, &data_dir);
        match client.fetch_overview() {
            Ok(mut body) => {
                body["inspect"] = info;
                Ok(body)
            }
            Err(err) => Err((err, info)),
        }
    })
    .await
    .map_err(|err| err.to_string())?;
    match result {
        Ok(body) => Ok(Ok(body.to_string())),
        Err((err, info)) => {
            if err.auth_required {
                Ok(Ok(json!({
                    "authRequired": true,
                    "error": err.message,
                    "inspect": info,
                    "pulls": [],
                    "runs": [],
                    "issues": [],
                })
                .to_string()))
            } else {
                Ok(Err(api_err(err)))
            }
        }
    }
}

async fn get_board(call: Call) -> Outcome {
    let (_, _, remote, client) = match resolve_client(&call).await {
        Ok(resolved) => resolved,
        Err(err) => return Ok(Err(err)),
    };
    let requested = call.payload["boardId"].as_str().map(str::to_owned);
    let data_dir = call.app.identity.data_dir.clone();
    let repo_key = format!("{}/{}", remote.host, remote.path);
    let answer = tokio::task::spawn_blocking(move || {
        board::load_board(&client, &data_dir, &repo_key, requested.as_deref())
    })
    .await
    .map_err(|err| err.to_string())?;
    Ok(Ok(answer.to_string()))
}

async fn board_action(call: Call) -> Outcome {
    let (_, _, remote, client) = match resolve_client(&call).await {
        Ok(resolved) => resolved,
        Err(err) => return Ok(Err(err)),
    };
    let payload = call.payload.clone();
    let data_dir = call.app.identity.data_dir.clone();
    let repo_key = format!("{}/{}", remote.host, remote.path);
    let result = tokio::task::spawn_blocking(move || {
        board::apply_board_action(&client, &data_dir, &repo_key, &payload)
    })
    .await
    .map_err(|err| err.to_string())?;
    match result {
        Ok(active) => Ok(Ok(json!({ "active": active }).to_string())),
        Err(err) => Ok(Err(api_err(err))),
    }
}

async fn pr_detail(call: Call) -> Outcome {
    let (_, _, _, client) = match resolve_client(&call).await {
        Ok(resolved) => resolved,
        Err(err) => return Ok(Err(err)),
    };
    let Some(number) = call.payload["number"].as_u64() else {
        return Ok(Err(err_value("Missing PR number.")));
    };
    let result = tokio::task::spawn_blocking(move || client.fetch_pr_detail(number))
        .await
        .map_err(|err| err.to_string())?;
    match result {
        Ok(detail) => Ok(Ok(detail.to_string())),
        Err(err) => Ok(Err(api_err(err))),
    }
}

async fn pr_action(call: Call) -> Outcome {
    let (cwd, _, remote, client) = match resolve_client(&call).await {
        Ok(resolved) => resolved,
        Err(err) => return Ok(Err(err)),
    };
    let op = call.text("op");
    if op == "checkout" {
        let branch = call.text("branch");
        let number = call.payload["number"].as_u64().unwrap_or(0);
        if branch.is_empty() && number == 0 {
            return Ok(Err(err_value("Missing branch or PR number.")));
        }
        let fetched = if !branch.is_empty() {
            run_git(&cwd, &["fetch", &remote.name, &branch]).await
        } else {
            Err(String::new())
        };
        let switched = if fetched.is_ok() && !branch.is_empty() {
            let local_exists = run_git(&cwd, &["rev-parse", "--verify", &branch])
                .await
                .is_ok();
            if local_exists {
                run_git(&cwd, &["checkout", &branch]).await
            } else {
                let tracking = format!("{}/{branch}", remote.name);
                run_git(&cwd, &["checkout", "-b", &branch, &tracking]).await
            }
        } else if number > 0 {
            let refspec = match client.kind {
                ForgeKind::Gitlab => format!("merge-requests/{number}/head:mr-{number}"),
                _ => format!("pull/{number}/head:pr-{number}"),
            };
            let local_branch = if client.kind == ForgeKind::Gitlab {
                format!("mr-{number}")
            } else {
                format!("pr-{number}")
            };
            match run_git(&cwd, &["fetch", &remote.name, &refspec]).await {
                Ok(_) => run_git(&cwd, &["checkout", &local_branch]).await,
                Err(err) => Err(err),
            }
        } else {
            Err("Could not fetch PR branch.".to_owned())
        };
        return match switched {
            Ok(_) => {
                call.app.shared::<Changed>().tell();
                Ok(Ok(json!({ "ok": true }).to_string()))
            }
            Err(err) => Ok(Err(err_value(err))),
        };
    }

    let payload = call.payload.clone();
    let result = tokio::task::spawn_blocking(move || match op.as_str() {
        "create" => {
            let title = payload["title"].as_str().unwrap_or_default().trim();
            let body = payload["body"].as_str().unwrap_or_default();
            let head = payload["head"].as_str().unwrap_or_default().trim();
            let base = payload["base"].as_str().unwrap_or("main").trim();
            let draft = payload["draft"] == true;
            if title.is_empty() || head.is_empty() {
                return Err(ApiError::status(
                    400,
                    "Title and source branch are required.",
                ));
            }
            client.pr_create(title, body, head, base, draft)
        }
        "comment" => {
            let number = payload["number"]
                .as_u64()
                .ok_or_else(|| ApiError::status(400, "Missing PR number."))?;
            let body = payload["body"].as_str().unwrap_or_default().trim();
            if body.is_empty() {
                return Err(ApiError::status(400, "Comment cannot be empty."));
            }
            client.pr_comment(number, body)
        }
        "approve" => {
            let number = payload["number"]
                .as_u64()
                .ok_or_else(|| ApiError::status(400, "Missing PR number."))?;
            client.pr_approve(number)
        }
        "merge" => {
            let number = payload["number"]
                .as_u64()
                .ok_or_else(|| ApiError::status(400, "Missing PR number."))?;
            let method = payload["method"].as_str().unwrap_or("squash");
            client.pr_merge(number, method)
        }
        "close" => {
            let number = payload["number"]
                .as_u64()
                .ok_or_else(|| ApiError::status(400, "Missing PR number."))?;
            client.pr_close(number)
        }
        _ => Err(ApiError::status(400, "Unknown PR action.")),
    })
    .await
    .map_err(|err| err.to_string())?;
    match result {
        Ok(value) => Ok(Ok(value.to_string())),
        Err(err) => Ok(Err(api_err(err))),
    }
}

async fn ci_jobs(call: Call) -> Outcome {
    let (_, _, _, client) = match resolve_client(&call).await {
        Ok(resolved) => resolved,
        Err(err) => return Ok(Err(err)),
    };
    let run_id = call.text("runId");
    if run_id.is_empty() {
        return Ok(Err(err_value("Missing run ID.")));
    }
    let result = tokio::task::spawn_blocking(move || client.fetch_ci_jobs(&run_id))
        .await
        .map_err(|err| err.to_string())?;
    match result {
        Ok(value) => Ok(Ok(value.to_string())),
        Err(err) => Ok(Err(api_err(err))),
    }
}

async fn ci_log(call: Call) -> Outcome {
    let (_, _, _, client) = match resolve_client(&call).await {
        Ok(resolved) => resolved,
        Err(err) => return Ok(Err(err)),
    };
    let job_id = call.text("jobId");
    if job_id.is_empty() {
        return Ok(Err(err_value("Missing job ID.")));
    }
    let result = tokio::task::spawn_blocking(move || client.fetch_ci_log(&job_id))
        .await
        .map_err(|err| err.to_string())?;
    match result {
        Ok(log) => Ok(Ok(
            json!({ "jobId": call.text("jobId"), "log": log }).to_string()
        )),
        Err(err) => Ok(Err(api_err(err))),
    }
}

async fn ci_action(call: Call) -> Outcome {
    let (_, _, _, client) = match resolve_client(&call).await {
        Ok(resolved) => resolved,
        Err(err) => return Ok(Err(err)),
    };
    let op = call.text("op");
    let run_id = call.text("runId");
    if run_id.is_empty() {
        return Ok(Err(err_value("Missing run ID.")));
    }
    let result = tokio::task::spawn_blocking(move || client.ci_action(&op, &run_id))
        .await
        .map_err(|err| err.to_string())?;
    match result {
        Ok(value) => Ok(Ok(value.to_string())),
        Err(err) => Ok(Err(api_err(err))),
    }
}

async fn issue_detail(call: Call) -> Outcome {
    let (_, _, _, client) = match resolve_client(&call).await {
        Ok(resolved) => resolved,
        Err(err) => return Ok(Err(err)),
    };
    let Some(number) = call.payload["number"].as_u64() else {
        return Ok(Err(err_value("Missing issue number.")));
    };
    let result = tokio::task::spawn_blocking(move || client.fetch_issue_detail(number))
        .await
        .map_err(|err| err.to_string())?;
    match result {
        Ok(value) => Ok(Ok(value.to_string())),
        Err(err) => Ok(Err(api_err(err))),
    }
}

async fn issue_action(call: Call) -> Outcome {
    let (_, _, _, client) = match resolve_client(&call).await {
        Ok(resolved) => resolved,
        Err(err) => return Ok(Err(err)),
    };
    let op = call.text("op");
    let payload = call.payload.clone();
    let result = tokio::task::spawn_blocking(move || match op.as_str() {
        "create" => {
            let title = payload["title"].as_str().unwrap_or_default().trim();
            if title.is_empty() {
                return Err(ApiError::status(400, "Issue title is required."));
            }
            let body = payload["body"].as_str().unwrap_or_default();
            let labels: Vec<String> = payload["labels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            client.issue_create(title, body, &labels)
        }
        "comment" => {
            let number = payload["number"]
                .as_u64()
                .ok_or_else(|| ApiError::status(400, "Missing issue number."))?;
            let body = payload["body"].as_str().unwrap_or_default().trim();
            if body.is_empty() {
                return Err(ApiError::status(400, "Comment cannot be empty."));
            }
            client.issue_comment(number, body)
        }
        "close" | "reopen" => {
            let number = payload["number"]
                .as_u64()
                .ok_or_else(|| ApiError::status(400, "Missing issue number."))?;
            client.issue_set_state(number, op == "close")
        }
        _ => Err(ApiError::status(400, "Unknown issue action.")),
    })
    .await
    .map_err(|err| err.to_string())?;
    match result {
        Ok(value) => Ok(Ok(value.to_string())),
        Err(err) => Ok(Err(api_err(err))),
    }
}

async fn get_settings(call: Call) -> Outcome {
    let (_, _, _, client) = match resolve_client(&call).await {
        Ok(resolved) => resolved,
        Err(err) => return Ok(Err(err)),
    };
    let result = tokio::task::spawn_blocking(move || client.fetch_settings())
        .await
        .map_err(|err| err.to_string())?;
    match result {
        Ok(value) => Ok(Ok(value.to_string())),
        Err(err) => Ok(Err(api_err(err))),
    }
}

async fn update_settings(call: Call) -> Outcome {
    let (_, _, _, client) = match resolve_client(&call).await {
        Ok(resolved) => resolved,
        Err(err) => return Ok(Err(err)),
    };
    let payload = call.payload.clone();
    let result = tokio::task::spawn_blocking(move || client.update_settings(&payload))
        .await
        .map_err(|err| err.to_string())?;
    match result {
        Ok(value) => Ok(Ok(value.to_string())),
        Err(err) => Ok(Err(api_err(err))),
    }
}
