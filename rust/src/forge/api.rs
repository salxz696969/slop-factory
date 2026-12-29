//! Unified HTTPS client for GitHub (including Enterprise), GitLab (cloud and self-hosted),
//! and Gitea / Forgejo REST and GraphQL APIs.

use crate::forge::remote::{ForgeKind, RemoteInfo};
use crate::forge::store::{HostConfig, resolve_token};
use serde_json::{Value, json};
use std::time::Duration;
use ureq::tls::TlsConfig;

const MAX_JSON_BODY: u64 = 16 * 1024 * 1024;
const MAX_LOG_BODY: u64 = 2 * 1024 * 1024;
const MAX_LOG_DISPLAY: usize = 200 * 1024;

#[derive(Clone)]
pub struct ForgeClient {
    pub kind: ForgeKind,
    pub remote: RemoteInfo,
    pub api_base: String,
    pub token: String,
    pub insecure_tls: bool,
}

#[derive(Debug)]
pub struct ApiError {
    pub status: u16,
    pub auth_required: bool,
    pub message: String,
}

impl ApiError {
    pub fn network(message: impl Into<String>) -> Self {
        Self {
            status: 0,
            auth_required: false,
            message: message.into(),
        }
    }

    pub fn status(code: u16, message: impl Into<String>) -> Self {
        Self {
            status: code,
            auth_required: code == 401 || code == 403,
            message: message.into(),
        }
    }
}

pub fn encode_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        let keep = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if keep {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

impl ForgeClient {
    pub fn new(remote: RemoteInfo, config: &HostConfig) -> Self {
        let kind = config.kind.unwrap_or(remote.detected_kind);
        let token = resolve_token(&remote.host, kind, config);
        let api_base = resolve_api_base(&remote, kind, &config.api_base);
        Self {
            kind,
            remote,
            api_base,
            token,
            insecure_tls: config.insecure_tls,
        }
    }

    pub fn agent(&self, timeout_secs: u64) -> ureq::Agent {
        let mut builder = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(timeout_secs)))
            .max_redirects(3)
            .http_status_as_error(false);
        if self.insecure_tls {
            builder = builder.tls_config(TlsConfig::builder().disable_verification(true).build());
        }
        #[cfg(test)]
        {
            builder = builder.proxy(None);
        }
        builder.build().into()
    }

    fn apply_headers<B>(&self, req: ureq::RequestBuilder<B>) -> ureq::RequestBuilder<B> {
        let req = req.header("user-agent", "slop-factory");
        match self.kind {
            ForgeKind::Github => {
                let req = req
                    .header("accept", "application/vnd.github+json")
                    .header("x-github-api-version", "2022-11-28");
                if self.token.is_empty() {
                    req
                } else {
                    req.header("authorization", format!("Bearer {}", self.token))
                }
            }
            ForgeKind::Gitlab => {
                if self.token.is_empty() {
                    req
                } else {
                    req.header("private-token", &self.token)
                }
            }
            ForgeKind::Gitea => {
                if self.token.is_empty() {
                    req
                } else {
                    req.header("authorization", format!("token {}", self.token))
                }
            }
            ForgeKind::Plain => req,
        }
    }

    pub fn get_json(&self, path_and_query: &str) -> Result<Value, ApiError> {
        let url = self.full_url(path_and_query);
        let response = self
            .apply_headers(self.agent(20).get(&url))
            .call()
            .map_err(|err| ApiError::network(format!("Request failed: {err}")))?;
        parse_json_response(response)
    }

    pub fn get_text(&self, path_and_query: &str) -> Result<String, ApiError> {
        let url = self.full_url(path_and_query);
        let mut response = self
            .apply_headers(self.agent(30).get(&url))
            .call()
            .map_err(|err| ApiError::network(format!("Request failed: {err}")))?;
        let code = response.status().as_u16();
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_LOG_BODY)
            .read_to_vec()
            .map_err(|err| ApiError::network(format!("Reading response failed: {err}")))?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if !(200..300).contains(&code) {
            return Err(ApiError::status(code, extract_error_text(code, &text)));
        }
        if text.len() > MAX_LOG_DISPLAY {
            let cut = text.floor_char_boundary(text.len() - MAX_LOG_DISPLAY);
            Ok(format!("…(truncated earlier output)…\n{}", &text[cut..]))
        } else {
            Ok(text)
        }
    }

    pub fn send_json(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&Value>,
    ) -> Result<Value, ApiError> {
        let url = self.full_url(path_and_query);
        let agent = self.agent(25);
        let response = match method {
            "POST" => {
                let req = self.apply_headers(agent.post(&url));
                match body {
                    Some(payload) => req.send_json(payload),
                    None => req.send_empty(),
                }
            }
            "PATCH" => {
                let req = self.apply_headers(agent.patch(&url));
                match body {
                    Some(payload) => req.send_json(payload),
                    None => req.send_empty(),
                }
            }
            "PUT" => {
                let req = self.apply_headers(agent.put(&url));
                match body {
                    Some(payload) => req.send_json(payload),
                    None => req.send_empty(),
                }
            }
            "DELETE" => self.apply_headers(agent.delete(&url)).call(),
            _ => return Err(ApiError::network("Unsupported HTTP method")),
        }
        .map_err(|err| ApiError::network(format!("Request failed: {err}")))?;
        parse_json_response(response)
    }

    pub fn github_graphql(&self, query: &str, variables: Value) -> Result<Value, ApiError> {
        let url = if self.remote.host == "github.com" && self.api_base == "https://api.github.com" {
            "https://api.github.com/graphql".to_owned()
        } else {
            let trimmed = self.api_base.trim_end_matches("/v3").trim_end_matches('/');
            format!("{trimmed}/graphql")
        };
        let payload = json!({ "query": query, "variables": variables });
        let response = self
            .apply_headers(self.agent(20).post(&url))
            .send_json(&payload)
            .map_err(|err| ApiError::network(format!("GraphQL request failed: {err}")))?;
        let value = parse_json_response(response)?;
        if let Some(errors) = value["errors"].as_array()
            && !errors.is_empty()
            && value["data"].is_null()
        {
            let msg = errors[0]["message"]
                .as_str()
                .unwrap_or("GraphQL query failed");
            return Err(ApiError::status(400, msg));
        }
        Ok(value)
    }

    fn full_url(&self, path_and_query: &str) -> String {
        if path_and_query.starts_with("http://") || path_and_query.starts_with("https://") {
            path_and_query.to_owned()
        } else {
            format!(
                "{}/{}",
                self.api_base.trim_end_matches('/'),
                path_and_query.trim_start_matches('/')
            )
        }
    }

    pub fn gitlab_project(&self) -> String {
        encode_component(&self.remote.path)
    }

    pub fn repo_slug(&self) -> String {
        format!(
            "{}/{}",
            encode_component(&self.remote.owner),
            encode_component(&self.remote.repo)
        )
    }

    // -----------------------------------------------------------------------
    // Overview: repo metadata, open PRs/MRs, CI runs, open issues
    // -----------------------------------------------------------------------

    pub fn fetch_overview(&self) -> Result<Value, ApiError> {
        match self.kind {
            ForgeKind::Github => self.github_overview(),
            ForgeKind::Gitlab => self.gitlab_overview(),
            ForgeKind::Gitea => self.gitea_overview(),
            ForgeKind::Plain => Ok(json!({
                "repo": {
                    "name": self.remote.repo,
                    "fullName": self.remote.path,
                    "description": "",
                    "defaultBranch": "main",
                    "private": false,
                    "archived": false,
                    "webUrl": self.remote.web_url,
                },
                "pulls": [],
                "runs": [],
                "issues": [],
                "plain": true,
            })),
        }
    }

    fn github_overview(&self) -> Result<Value, ApiError> {
        let slug = self.repo_slug();
        let repo_raw = self.get_json(&format!("repos/{slug}"))?;
        let repo = normalize_github_repo(&repo_raw);

        let pulls_res = self.get_json(&format!(
            "repos/{slug}/pulls?state=open&per_page=30&sort=updated&direction=desc"
        ));
        let pulls = pulls_res
            .as_ref()
            .ok()
            .and_then(Value::as_array)
            .map(|items| items.iter().map(normalize_github_pr).collect::<Vec<_>>())
            .unwrap_or_default();

        let runs_res = self.get_json(&format!("repos/{slug}/actions/runs?per_page=15"));
        let runs = runs_res
            .as_ref()
            .ok()
            .and_then(|v| v["workflow_runs"].as_array())
            .map(|items| items.iter().map(normalize_github_run).collect::<Vec<_>>())
            .unwrap_or_default();
        let ci_error = runs_res.err().map(|e| e.message);

        let issues_res = self.get_json(&format!(
            "repos/{slug}/issues?state=open&per_page=40&sort=updated&direction=desc"
        ));
        let issues = issues_res
            .as_ref()
            .ok()
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter(|item| item.get("pull_request").is_none())
                    .map(normalize_github_issue)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        Ok(json!({
            "repo": repo,
            "pulls": pulls,
            "runs": runs,
            "issues": issues,
            "ciError": ci_error,
        }))
    }

    fn gitlab_overview(&self) -> Result<Value, ApiError> {
        let project = self.gitlab_project();
        let repo_raw = self.get_json(&format!("projects/{project}"))?;
        let repo = normalize_gitlab_repo(&repo_raw);

        let mrs_res = self.get_json(&format!(
            "projects/{project}/merge_requests?state=opened&per_page=30&order_by=updated_at"
        ));
        let pulls = mrs_res
            .as_ref()
            .ok()
            .and_then(Value::as_array)
            .map(|items| items.iter().map(normalize_gitlab_mr).collect::<Vec<_>>())
            .unwrap_or_default();

        let runs_res = self.get_json(&format!("projects/{project}/pipelines?per_page=15"));
        let runs = runs_res
            .as_ref()
            .ok()
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .map(normalize_gitlab_pipeline)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let ci_error = runs_res.err().map(|e| e.message);

        let issues_res = self.get_json(&format!(
            "projects/{project}/issues?state=opened&per_page=40&order_by=updated_at"
        ));
        let issues = issues_res
            .as_ref()
            .ok()
            .and_then(Value::as_array)
            .map(|items| items.iter().map(normalize_gitlab_issue).collect::<Vec<_>>())
            .unwrap_or_default();

        Ok(json!({
            "repo": repo,
            "pulls": pulls,
            "runs": runs,
            "issues": issues,
            "ciError": ci_error,
        }))
    }

    fn gitea_overview(&self) -> Result<Value, ApiError> {
        let slug = self.repo_slug();
        let repo_raw = self.get_json(&format!("repos/{slug}"))?;
        let repo = normalize_gitea_repo(&repo_raw);

        let pulls_res = self.get_json(&format!("repos/{slug}/pulls?state=open&limit=30"));
        let pulls = pulls_res
            .as_ref()
            .ok()
            .and_then(Value::as_array)
            .map(|items| items.iter().map(normalize_gitea_pr).collect::<Vec<_>>())
            .unwrap_or_default();

        // Gitea/Forgejo Actions API (available on newer Gitea/Forgejo; degrade gracefully if 404).
        let runs_res = self.get_json(&format!("repos/{slug}/actions/tasks?limit=15"));
        let runs = runs_res
            .as_ref()
            .ok()
            .and_then(|v| v["workflow_runs"].as_array().or_else(|| v.as_array()))
            .map(|items| items.iter().map(normalize_gitea_run).collect::<Vec<_>>())
            .unwrap_or_default();
        let ci_error = runs_res
            .err()
            .filter(|e| e.status != 404)
            .map(|e| e.message);

        let issues_res = self.get_json(&format!(
            "repos/{slug}/issues?state=open&type=issues&limit=40"
        ));
        let issues = issues_res
            .as_ref()
            .ok()
            .and_then(Value::as_array)
            .map(|items| items.iter().map(normalize_gitea_issue).collect::<Vec<_>>())
            .unwrap_or_default();

        Ok(json!({
            "repo": repo,
            "pulls": pulls,
            "runs": runs,
            "issues": issues,
            "ciError": ci_error,
        }))
    }

    // -----------------------------------------------------------------------
    // Pull Requests / Merge Requests
    // -----------------------------------------------------------------------

    pub fn fetch_pr_detail(&self, number: u64) -> Result<Value, ApiError> {
        match self.kind {
            ForgeKind::Github => {
                let slug = self.repo_slug();
                let pr = self.get_json(&format!("repos/{slug}/pulls/{number}"))?;
                let comments = self
                    .get_json(&format!(
                        "repos/{slug}/issues/{number}/comments?per_page=50"
                    ))
                    .ok()
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default();
                let mut item = normalize_github_pr(&pr);
                item["body"] = pr["body"].as_str().unwrap_or_default().into();
                item["mergeable"] = pr["mergeable"].clone();
                item["changedFiles"] = pr["changed_files"].clone();
                item["additions"] = pr["additions"].clone();
                item["deletions"] = pr["deletions"].clone();
                item["comments"] = Value::Array(
                    comments
                        .iter()
                        .map(|c| {
                            json!({
                                "id": c["id"].to_string(),
                                "author": c["user"]["login"].as_str().unwrap_or_default(),
                                "body": c["body"].as_str().unwrap_or_default(),
                                "createdAt": c["created_at"].as_str().unwrap_or_default(),
                            })
                        })
                        .collect(),
                );
                Ok(item)
            }
            ForgeKind::Gitlab => {
                let project = self.gitlab_project();
                let mr = self.get_json(&format!("projects/{project}/merge_requests/{number}"))?;
                let notes = self
                    .get_json(&format!(
                        "projects/{project}/merge_requests/{number}/notes?per_page=50&sort=asc"
                    ))
                    .ok()
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default();
                let mut item = normalize_gitlab_mr(&mr);
                item["body"] = mr["description"].as_str().unwrap_or_default().into();
                item["mergeable"] = json!(mr["merge_status"] == "can_be_merged");
                item["comments"] = Value::Array(
                    notes
                        .iter()
                        .filter(|n| n["system"] != true)
                        .map(|c| {
                            json!({
                                "id": c["id"].to_string(),
                                "author": c["author"]["username"].as_str().unwrap_or_default(),
                                "body": c["body"].as_str().unwrap_or_default(),
                                "createdAt": c["created_at"].as_str().unwrap_or_default(),
                            })
                        })
                        .collect(),
                );
                Ok(item)
            }
            ForgeKind::Gitea => {
                let slug = self.repo_slug();
                let pr = self.get_json(&format!("repos/{slug}/pulls/{number}"))?;
                let comments = self
                    .get_json(&format!("repos/{slug}/issues/{number}/comments"))
                    .ok()
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default();
                let mut item = normalize_gitea_pr(&pr);
                item["body"] = pr["body"].as_str().unwrap_or_default().into();
                item["mergeable"] = pr["mergeable"].clone();
                item["comments"] = Value::Array(
                    comments
                        .iter()
                        .map(|c| {
                            json!({
                                "id": c["id"].to_string(),
                                "author": c["user"]["login"].as_str().unwrap_or_default(),
                                "body": c["body"].as_str().unwrap_or_default(),
                                "createdAt": c["created_at"].as_str().unwrap_or_default(),
                            })
                        })
                        .collect(),
                );
                Ok(item)
            }
            ForgeKind::Plain => Err(ApiError::status(
                400,
                "Pull requests require GitHub, GitLab, or Gitea/Forgejo.",
            )),
        }
    }

    pub fn pr_create(
        &self,
        title: &str,
        body: &str,
        head: &str,
        base: &str,
        draft: bool,
    ) -> Result<Value, ApiError> {
        match self.kind {
            ForgeKind::Github => {
                let slug = self.repo_slug();
                let created = self.send_json(
                    "POST",
                    &format!("repos/{slug}/pulls"),
                    Some(&json!({
                        "title": title,
                        "body": body,
                        "head": head,
                        "base": base,
                        "draft": draft,
                    })),
                )?;
                Ok(normalize_github_pr(&created))
            }
            ForgeKind::Gitlab => {
                let project = self.gitlab_project();
                let title = if draft && !title.starts_with("Draft:") {
                    format!("Draft: {title}")
                } else {
                    title.to_owned()
                };
                let created = self.send_json(
                    "POST",
                    &format!("projects/{project}/merge_requests"),
                    Some(&json!({
                        "title": title,
                        "description": body,
                        "source_branch": head,
                        "target_branch": base,
                    })),
                )?;
                Ok(normalize_gitlab_mr(&created))
            }
            ForgeKind::Gitea => {
                let slug = self.repo_slug();
                let title = if draft && !title.starts_with("WIP:") && !title.starts_with("Draft:") {
                    format!("WIP: {title}")
                } else {
                    title.to_owned()
                };
                let created = self.send_json(
                    "POST",
                    &format!("repos/{slug}/pulls"),
                    Some(&json!({
                        "title": title,
                        "body": body,
                        "head": head,
                        "base": base,
                    })),
                )?;
                Ok(normalize_gitea_pr(&created))
            }
            ForgeKind::Plain => Err(ApiError::status(
                400,
                "Creating pull requests requires a forge host.",
            )),
        }
    }

    pub fn pr_comment(&self, number: u64, body: &str) -> Result<Value, ApiError> {
        match self.kind {
            ForgeKind::Github | ForgeKind::Gitea => {
                let slug = self.repo_slug();
                self.send_json(
                    "POST",
                    &format!("repos/{slug}/issues/{number}/comments"),
                    Some(&json!({ "body": body })),
                )
            }
            ForgeKind::Gitlab => {
                let project = self.gitlab_project();
                self.send_json(
                    "POST",
                    &format!("projects/{project}/merge_requests/{number}/notes"),
                    Some(&json!({ "body": body })),
                )
            }
            ForgeKind::Plain => Err(ApiError::status(400, "Unsupported on plain Git.")),
        }
    }

    pub fn pr_approve(&self, number: u64) -> Result<Value, ApiError> {
        match self.kind {
            ForgeKind::Github => {
                let slug = self.repo_slug();
                self.send_json(
                    "POST",
                    &format!("repos/{slug}/pulls/{number}/reviews"),
                    Some(&json!({ "event": "APPROVE" })),
                )
            }
            ForgeKind::Gitlab => {
                let project = self.gitlab_project();
                self.send_json(
                    "POST",
                    &format!("projects/{project}/merge_requests/{number}/approve"),
                    None,
                )
            }
            ForgeKind::Gitea => {
                let slug = self.repo_slug();
                self.send_json(
                    "POST",
                    &format!("repos/{slug}/pulls/{number}/reviews"),
                    Some(&json!({ "event": "APPROVED" })),
                )
            }
            ForgeKind::Plain => Err(ApiError::status(400, "Unsupported on plain Git.")),
        }
    }

    pub fn pr_merge(&self, number: u64, method: &str) -> Result<Value, ApiError> {
        match self.kind {
            ForgeKind::Github => {
                let slug = self.repo_slug();
                let merge_method = match method {
                    "squash" => "squash",
                    "rebase" => "rebase",
                    _ => "merge",
                };
                self.send_json(
                    "PUT",
                    &format!("repos/{slug}/pulls/{number}/merge"),
                    Some(&json!({ "merge_method": merge_method })),
                )
            }
            ForgeKind::Gitlab => {
                let project = self.gitlab_project();
                self.send_json(
                    "PUT",
                    &format!("projects/{project}/merge_requests/{number}/merge"),
                    Some(&json!({ "squash": method == "squash" })),
                )
            }
            ForgeKind::Gitea => {
                let slug = self.repo_slug();
                let style = match method {
                    "squash" => "squash",
                    "rebase" => "rebase",
                    _ => "merge",
                };
                self.send_json(
                    "POST",
                    &format!("repos/{slug}/pulls/{number}/merge"),
                    Some(&json!({ "Do": style })),
                )
            }
            ForgeKind::Plain => Err(ApiError::status(400, "Unsupported on plain Git.")),
        }
    }

    pub fn pr_close(&self, number: u64) -> Result<Value, ApiError> {
        match self.kind {
            ForgeKind::Github | ForgeKind::Gitea => {
                let slug = self.repo_slug();
                self.send_json(
                    "PATCH",
                    &format!("repos/{slug}/pulls/{number}"),
                    Some(&json!({ "state": "closed" })),
                )
            }
            ForgeKind::Gitlab => {
                let project = self.gitlab_project();
                self.send_json(
                    "PUT",
                    &format!("projects/{project}/merge_requests/{number}"),
                    Some(&json!({ "state_event": "close" })),
                )
            }
            ForgeKind::Plain => Err(ApiError::status(400, "Unsupported on plain Git.")),
        }
    }

    // -----------------------------------------------------------------------
    // CI / Actions / Pipelines
    // -----------------------------------------------------------------------

    pub fn fetch_ci_jobs(&self, run_id: &str) -> Result<Value, ApiError> {
        match self.kind {
            ForgeKind::Github => {
                let slug = self.repo_slug();
                let data = self.get_json(&format!(
                    "repos/{slug}/actions/runs/{run_id}/jobs?per_page=50"
                ))?;
                let jobs = data["jobs"]
                    .as_array()
                    .map(|items| {
                        items
                            .iter()
                            .map(|j| {
                                json!({
                                    "id": j["id"].to_string(),
                                    "name": j["name"].as_str().unwrap_or_default(),
                                    "stage": "",
                                    "status": j["status"].as_str().unwrap_or_default(),
                                    "conclusion": j["conclusion"].as_str().unwrap_or_default(),
                                    "webUrl": j["html_url"].as_str().unwrap_or_default(),
                                })
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                Ok(json!({ "jobs": jobs }))
            }
            ForgeKind::Gitlab => {
                let project = self.gitlab_project();
                let data = self.get_json(&format!(
                    "projects/{project}/pipelines/{run_id}/jobs?per_page=50"
                ))?;
                let jobs = data
                    .as_array()
                    .map(|items| {
                        items
                            .iter()
                            .map(|j| {
                                let st = j["status"].as_str().unwrap_or_default();
                                json!({
                                    "id": j["id"].to_string(),
                                    "name": j["name"].as_str().unwrap_or_default(),
                                    "stage": j["stage"].as_str().unwrap_or_default(),
                                    "status": st,
                                    "conclusion": gitlab_conclusion(st),
                                    "webUrl": j["web_url"].as_str().unwrap_or_default(),
                                })
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                Ok(json!({ "jobs": jobs }))
            }
            ForgeKind::Gitea | ForgeKind::Plain => Ok(json!({ "jobs": [] })),
        }
    }

    pub fn fetch_ci_log(&self, job_id: &str) -> Result<String, ApiError> {
        match self.kind {
            ForgeKind::Github => {
                let slug = self.repo_slug();
                self.get_text(&format!("repos/{slug}/actions/jobs/{job_id}/logs"))
            }
            ForgeKind::Gitlab => {
                let project = self.gitlab_project();
                self.get_text(&format!("projects/{project}/jobs/{job_id}/trace"))
            }
            ForgeKind::Gitea => Err(ApiError::status(
                404,
                "Raw job log API is not available on this Gitea server. Open the run in the in-app browser.",
            )),
            ForgeKind::Plain => Err(ApiError::status(400, "CI logs require a forge host.")),
        }
    }

    pub fn ci_action(&self, op: &str, run_id: &str) -> Result<Value, ApiError> {
        match (self.kind, op) {
            (ForgeKind::Github, "rerun") => {
                let slug = self.repo_slug();
                self.send_json(
                    "POST",
                    &format!("repos/{slug}/actions/runs/{run_id}/rerun-failed-jobs"),
                    None,
                )
            }
            (ForgeKind::Github, "cancel") => {
                let slug = self.repo_slug();
                self.send_json(
                    "POST",
                    &format!("repos/{slug}/actions/runs/{run_id}/cancel"),
                    None,
                )
            }
            (ForgeKind::Gitlab, "rerun") => {
                let project = self.gitlab_project();
                self.send_json(
                    "POST",
                    &format!("projects/{project}/pipelines/{run_id}/retry"),
                    None,
                )
            }
            (ForgeKind::Gitlab, "cancel") => {
                let project = self.gitlab_project();
                self.send_json(
                    "POST",
                    &format!("projects/{project}/pipelines/{run_id}/cancel"),
                    None,
                )
            }
            _ => Err(ApiError::status(
                400,
                "This CI action is not supported on this forge.",
            )),
        }
    }

    // -----------------------------------------------------------------------
    // Issues
    // -----------------------------------------------------------------------

    pub fn fetch_issue_detail(&self, number: u64) -> Result<Value, ApiError> {
        match self.kind {
            ForgeKind::Github => {
                let slug = self.repo_slug();
                let issue = self.get_json(&format!("repos/{slug}/issues/{number}"))?;
                let comments = self
                    .get_json(&format!(
                        "repos/{slug}/issues/{number}/comments?per_page=50"
                    ))
                    .ok()
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default();
                let mut item = normalize_github_issue(&issue);
                item["comments"] = Value::Array(
                    comments
                        .iter()
                        .map(|c| {
                            json!({
                                "id": c["id"].to_string(),
                                "author": c["user"]["login"].as_str().unwrap_or_default(),
                                "body": c["body"].as_str().unwrap_or_default(),
                                "createdAt": c["created_at"].as_str().unwrap_or_default(),
                            })
                        })
                        .collect(),
                );
                Ok(item)
            }
            ForgeKind::Gitlab => {
                let project = self.gitlab_project();
                let issue = self.get_json(&format!("projects/{project}/issues/{number}"))?;
                let notes = self
                    .get_json(&format!(
                        "projects/{project}/issues/{number}/notes?per_page=50&sort=asc"
                    ))
                    .ok()
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default();
                let mut item = normalize_gitlab_issue(&issue);
                item["comments"] = Value::Array(
                    notes
                        .iter()
                        .filter(|n| n["system"] != true)
                        .map(|c| {
                            json!({
                                "id": c["id"].to_string(),
                                "author": c["author"]["username"].as_str().unwrap_or_default(),
                                "body": c["body"].as_str().unwrap_or_default(),
                                "createdAt": c["created_at"].as_str().unwrap_or_default(),
                            })
                        })
                        .collect(),
                );
                Ok(item)
            }
            ForgeKind::Gitea => {
                let slug = self.repo_slug();
                let issue = self.get_json(&format!("repos/{slug}/issues/{number}"))?;
                let comments = self
                    .get_json(&format!("repos/{slug}/issues/{number}/comments"))
                    .ok()
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default();
                let mut item = normalize_gitea_issue(&issue);
                item["comments"] = Value::Array(
                    comments
                        .iter()
                        .map(|c| {
                            json!({
                                "id": c["id"].to_string(),
                                "author": c["user"]["login"].as_str().unwrap_or_default(),
                                "body": c["body"].as_str().unwrap_or_default(),
                                "createdAt": c["created_at"].as_str().unwrap_or_default(),
                            })
                        })
                        .collect(),
                );
                Ok(item)
            }
            ForgeKind::Plain => Err(ApiError::status(400, "Issues require a forge host.")),
        }
    }

    pub fn issue_create(
        &self,
        title: &str,
        body: &str,
        labels: &[String],
    ) -> Result<Value, ApiError> {
        match self.kind {
            ForgeKind::Github => {
                let slug = self.repo_slug();
                let created = self.send_json(
                    "POST",
                    &format!("repos/{slug}/issues"),
                    Some(&json!({ "title": title, "body": body, "labels": labels })),
                )?;
                Ok(normalize_github_issue(&created))
            }
            ForgeKind::Gitlab => {
                let project = self.gitlab_project();
                let created = self.send_json(
                    "POST",
                    &format!("projects/{project}/issues"),
                    Some(&json!({
                        "title": title,
                        "description": body,
                        "labels": labels.join(","),
                    })),
                )?;
                Ok(normalize_gitlab_issue(&created))
            }
            ForgeKind::Gitea => {
                let slug = self.repo_slug();
                let created = self.send_json(
                    "POST",
                    &format!("repos/{slug}/issues"),
                    Some(&json!({ "title": title, "body": body })),
                )?;
                Ok(normalize_gitea_issue(&created))
            }
            ForgeKind::Plain => Err(ApiError::status(400, "Issues require a forge host.")),
        }
    }

    pub fn issue_comment(&self, number: u64, body: &str) -> Result<Value, ApiError> {
        match self.kind {
            ForgeKind::Github | ForgeKind::Gitea => {
                let slug = self.repo_slug();
                self.send_json(
                    "POST",
                    &format!("repos/{slug}/issues/{number}/comments"),
                    Some(&json!({ "body": body })),
                )
            }
            ForgeKind::Gitlab => {
                let project = self.gitlab_project();
                self.send_json(
                    "POST",
                    &format!("projects/{project}/issues/{number}/notes"),
                    Some(&json!({ "body": body })),
                )
            }
            ForgeKind::Plain => Err(ApiError::status(400, "Unsupported on plain Git.")),
        }
    }

    pub fn issue_set_state(&self, number: u64, close: bool) -> Result<Value, ApiError> {
        match self.kind {
            ForgeKind::Github | ForgeKind::Gitea => {
                let slug = self.repo_slug();
                let state = if close { "closed" } else { "open" };
                self.send_json(
                    "PATCH",
                    &format!("repos/{slug}/issues/{number}"),
                    Some(&json!({ "state": state })),
                )
            }
            ForgeKind::Gitlab => {
                let project = self.gitlab_project();
                let event = if close { "close" } else { "reopen" };
                self.send_json(
                    "PUT",
                    &format!("projects/{project}/issues/{number}"),
                    Some(&json!({ "state_event": event })),
                )
            }
            ForgeKind::Plain => Err(ApiError::status(400, "Unsupported on plain Git.")),
        }
    }

    pub fn issue_update_labels(
        &self,
        number: u64,
        labels: &[String],
        state: Option<&str>,
    ) -> Result<Value, ApiError> {
        match self.kind {
            ForgeKind::Github => {
                let slug = self.repo_slug();
                let mut payload = json!({ "labels": labels });
                if let Some(state) = state {
                    payload["state"] = state.into();
                }
                self.send_json(
                    "PATCH",
                    &format!("repos/{slug}/issues/{number}"),
                    Some(&payload),
                )
            }
            ForgeKind::Gitlab => {
                let project = self.gitlab_project();
                let mut payload = json!({ "labels": labels.join(",") });
                if let Some(state) = state {
                    payload["state_event"] =
                        if state == "closed" { "close" } else { "reopen" }.into();
                }
                self.send_json(
                    "PUT",
                    &format!("projects/{project}/issues/{number}"),
                    Some(&payload),
                )
            }
            ForgeKind::Gitea => {
                let slug = self.repo_slug();
                if let Some(state) = state {
                    let _ = self.send_json(
                        "PATCH",
                        &format!("repos/{slug}/issues/{number}"),
                        Some(&json!({ "state": state })),
                    )?;
                }
                // Resolve label names to IDs on Gitea, creating missing labels if needed.
                let existing = self
                    .get_json(&format!("repos/{slug}/labels?limit=100"))
                    .ok()
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default();
                let mut ids = Vec::new();
                for name in labels {
                    if let Some(found) = existing.iter().find(|l| {
                        l["name"]
                            .as_str()
                            .is_some_and(|n| n.eq_ignore_ascii_case(name))
                    }) && let Some(id) = found["id"].as_u64()
                    {
                        ids.push(id);
                        continue;
                    }
                    if let Ok(created) = self.send_json(
                        "POST",
                        &format!("repos/{slug}/labels"),
                        Some(&json!({ "name": name, "color": "#51a2ff" })),
                    ) && let Some(id) = created["id"].as_u64()
                    {
                        ids.push(id);
                    }
                }
                self.send_json(
                    "PUT",
                    &format!("repos/{slug}/issues/{number}/labels"),
                    Some(&json!({ "labels": ids })),
                )
            }
            ForgeKind::Plain => Err(ApiError::status(400, "Unsupported on plain Git.")),
        }
    }

    // -----------------------------------------------------------------------
    // Repo Settings (general, branch protection, CI variables & secrets)
    // -----------------------------------------------------------------------

    pub fn fetch_settings(&self) -> Result<Value, ApiError> {
        match self.kind {
            ForgeKind::Github => {
                let slug = self.repo_slug();
                let repo_raw = self.get_json(&format!("repos/{slug}"))?;
                let repo = normalize_github_repo(&repo_raw);
                let branch = repo["defaultBranch"].as_str().unwrap_or("main");
                let protection_raw = self
                    .get_json(&format!(
                        "repos/{slug}/branches/{}/protection",
                        encode_component(branch)
                    ))
                    .ok();
                let protection = protection_raw.as_ref().map(|p| {
                    json!({
                        "enabled": true,
                        "requirePr": !p["required_pull_request_reviews"].is_null(),
                        "requireChecks": !p["required_status_checks"].is_null(),
                        "blockForcePush": p["allow_force_pushes"]["enabled"] != true,
                    })
                });
                let secrets = self
                    .get_json(&format!("repos/{slug}/actions/secrets?per_page=50"))
                    .ok()
                    .and_then(|v| v["secrets"].as_array().cloned())
                    .unwrap_or_default()
                    .into_iter()
                    .map(|s| {
                        json!({
                            "name": s["name"].as_str().unwrap_or_default(),
                            "updatedAt": s["updated_at"].as_str().unwrap_or_default(),
                        })
                    })
                    .collect::<Vec<_>>();
                let variables = self
                    .get_json(&format!("repos/{slug}/actions/variables?per_page=50"))
                    .ok()
                    .and_then(|v| v["variables"].as_array().cloned())
                    .unwrap_or_default()
                    .into_iter()
                    .map(|v| {
                        json!({
                            "name": v["name"].as_str().unwrap_or_default(),
                            "value": v["value"].as_str().unwrap_or_default(),
                            "masked": false,
                        })
                    })
                    .collect::<Vec<_>>();
                Ok(json!({
                    "repo": repo,
                    "protection": protection.unwrap_or_else(|| json!({
                        "enabled": false,
                        "requirePr": false,
                        "requireChecks": false,
                        "blockForcePush": false,
                    })),
                    "secrets": secrets,
                    "variables": variables,
                    "canSetSecrets": false,
                }))
            }
            ForgeKind::Gitlab => {
                let project = self.gitlab_project();
                let repo_raw = self.get_json(&format!("projects/{project}"))?;
                let repo = normalize_gitlab_repo(&repo_raw);
                let branch = repo["defaultBranch"].as_str().unwrap_or("main");
                let protection_raw = self
                    .get_json(&format!(
                        "projects/{project}/protected_branches/{}",
                        encode_component(branch)
                    ))
                    .ok();
                let protection = match protection_raw {
                    Some(p) => json!({
                        "enabled": true,
                        "requirePr": true,
                        "requireChecks": repo_raw["only_allow_merge_if_pipeline_succeeds"] == true,
                        "blockForcePush": p["allow_force_push"] != true,
                    }),
                    None => json!({
                        "enabled": false,
                        "requirePr": false,
                        "requireChecks": repo_raw["only_allow_merge_if_pipeline_succeeds"] == true,
                        "blockForcePush": false,
                    }),
                };
                let vars_raw = self
                    .get_json(&format!("projects/{project}/variables?per_page=50"))
                    .ok()
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default();
                let variables = vars_raw
                    .into_iter()
                    .map(|v| {
                        let masked = v["masked"] == true;
                        json!({
                            "name": v["key"].as_str().unwrap_or_default(),
                            "value": if masked { "" } else { v["value"].as_str().unwrap_or_default() },
                            "masked": masked,
                        })
                    })
                    .collect::<Vec<_>>();
                Ok(json!({
                    "repo": repo,
                    "protection": protection,
                    "secrets": [],
                    "variables": variables,
                    "canSetSecrets": true,
                }))
            }
            ForgeKind::Gitea => {
                let slug = self.repo_slug();
                let repo_raw = self.get_json(&format!("repos/{slug}"))?;
                let repo = normalize_gitea_repo(&repo_raw);
                let branch = repo["defaultBranch"].as_str().unwrap_or("main");
                let protection_raw = self
                    .get_json(&format!(
                        "repos/{slug}/branch_protections/{}",
                        encode_component(branch)
                    ))
                    .ok();
                let protection = match protection_raw {
                    Some(p) => json!({
                        "enabled": true,
                        "requirePr": p["enable_push"] != true || p["required_approvals"].as_u64().unwrap_or(0) > 0,
                        "requireChecks": p["enable_status_check"] == true,
                        "blockForcePush": p["enable_force_push"] != true,
                    }),
                    None => json!({
                        "enabled": false,
                        "requirePr": false,
                        "requireChecks": false,
                        "blockForcePush": false,
                    }),
                };
                let secrets = self
                    .get_json(&format!("repos/{slug}/actions/secrets?limit=50"))
                    .ok()
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default()
                    .into_iter()
                    .map(|s| {
                        json!({
                            "name": s["name"].as_str().unwrap_or_default(),
                            "updatedAt": s["created_at"].as_str().unwrap_or_default(),
                        })
                    })
                    .collect::<Vec<_>>();
                let variables = self
                    .get_json(&format!("repos/{slug}/actions/variables?limit=50"))
                    .ok()
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default()
                    .into_iter()
                    .map(|v| {
                        json!({
                            "name": v["name"].as_str().unwrap_or_default(),
                            "value": v["data"].as_str().unwrap_or_default(),
                            "masked": false,
                        })
                    })
                    .collect::<Vec<_>>();
                Ok(json!({
                    "repo": repo,
                    "protection": protection,
                    "secrets": secrets,
                    "variables": variables,
                    "canSetSecrets": true,
                }))
            }
            ForgeKind::Plain => Ok(json!({
                "repo": { "name": self.remote.repo, "defaultBranch": "main" },
                "protection": { "enabled": false, "requirePr": false, "requireChecks": false, "blockForcePush": false },
                "secrets": [],
                "variables": [],
                "canSetSecrets": false,
                "plain": true,
            })),
        }
    }

    pub fn update_settings(&self, payload: &Value) -> Result<Value, ApiError> {
        let op = payload["op"].as_str().unwrap_or_default();
        match (self.kind, op) {
            (ForgeKind::Github, "general") => {
                let slug = self.repo_slug();
                self.send_json(
                    "PATCH",
                    &format!("repos/{slug}"),
                    Some(&json!({
                        "description": payload["description"].as_str().unwrap_or_default(),
                        "default_branch": payload["defaultBranch"].as_str().unwrap_or("main"),
                        "private": payload["private"] == true,
                        "allow_squash_merge": payload["allowSquashMerge"] == true,
                        "allow_merge_commit": payload["allowMergeCommit"] == true,
                        "allow_rebase_merge": payload["allowRebaseMerge"] == true,
                        "delete_branch_on_merge": payload["deleteBranchOnMerge"] == true,
                    })),
                )
            }
            (ForgeKind::Gitlab, "general") => {
                let project = self.gitlab_project();
                let visibility = if payload["private"] == true {
                    "private"
                } else {
                    "public"
                };
                self.send_json(
                    "PUT",
                    &format!("projects/{project}"),
                    Some(&json!({
                        "description": payload["description"].as_str().unwrap_or_default(),
                        "default_branch": payload["defaultBranch"].as_str().unwrap_or("main"),
                        "visibility": visibility,
                        "remove_source_branch_after_merge": payload["deleteBranchOnMerge"] == true,
                    })),
                )
            }
            (ForgeKind::Gitea, "general") => {
                let slug = self.repo_slug();
                self.send_json(
                    "PATCH",
                    &format!("repos/{slug}"),
                    Some(&json!({
                        "description": payload["description"].as_str().unwrap_or_default(),
                        "default_branch": payload["defaultBranch"].as_str().unwrap_or("main"),
                        "private": payload["private"] == true,
                        "allow_squash_merge": payload["allowSquashMerge"] == true,
                        "allow_merge_commits": payload["allowMergeCommit"] == true,
                        "allow_rebase": payload["allowRebaseMerge"] == true,
                        "default_delete_branch_after_merge": payload["deleteBranchOnMerge"] == true,
                    })),
                )
            }
            (ForgeKind::Github, "protection") => {
                let slug = self.repo_slug();
                let branch = encode_component(payload["branch"].as_str().unwrap_or("main"));
                let enabled = payload["enabled"] == true;
                if !enabled {
                    return self.send_json(
                        "DELETE",
                        &format!("repos/{slug}/branches/{branch}/protection"),
                        None,
                    );
                }
                let pr_reviews = if payload["requirePr"] == true {
                    json!({ "required_approving_review_count": 1 })
                } else {
                    Value::Null
                };
                let checks = if payload["requireChecks"] == true {
                    json!({ "strict": false, "contexts": [] })
                } else {
                    Value::Null
                };
                self.send_json(
                    "PUT",
                    &format!("repos/{slug}/branches/{branch}/protection"),
                    Some(&json!({
                        "required_status_checks": checks,
                        "enforce_admins": false,
                        "required_pull_request_reviews": pr_reviews,
                        "restrictions": Value::Null,
                        "allow_force_pushes": payload["blockForcePush"] != true,
                    })),
                )
            }
            (ForgeKind::Gitlab, "protection") => {
                let project = self.gitlab_project();
                let branch = payload["branch"].as_str().unwrap_or("main");
                let encoded = encode_component(branch);
                let _ = self.send_json(
                    "DELETE",
                    &format!("projects/{project}/protected_branches/{encoded}"),
                    None,
                );
                if payload["enabled"] == true {
                    self.send_json(
                        "POST",
                        &format!("projects/{project}/protected_branches"),
                        Some(&json!({
                            "name": branch,
                            "allow_force_push": payload["blockForcePush"] != true,
                        })),
                    )
                } else {
                    Ok(json!({ "ok": true }))
                }
            }
            (ForgeKind::Gitea, "protection") => {
                let slug = self.repo_slug();
                let branch = payload["branch"].as_str().unwrap_or("main");
                let encoded = encode_component(branch);
                if payload["enabled"] != true {
                    return self.send_json(
                        "DELETE",
                        &format!("repos/{slug}/branch_protections/{encoded}"),
                        None,
                    );
                }
                let body = json!({
                    "branch_name": branch,
                    "enable_push": payload["requirePr"] != true,
                    "enable_force_push": payload["blockForcePush"] != true,
                    "enable_status_check": payload["requireChecks"] == true,
                });
                let patched = self.send_json(
                    "PATCH",
                    &format!("repos/{slug}/branch_protections/{encoded}"),
                    Some(&body),
                );
                if patched.is_ok() {
                    patched
                } else {
                    self.send_json(
                        "POST",
                        &format!("repos/{slug}/branch_protections"),
                        Some(&body),
                    )
                }
            }
            (ForgeKind::Github, "setVariable") => {
                let slug = self.repo_slug();
                let name = payload["name"].as_str().unwrap_or_default().trim();
                let value = payload["value"].as_str().unwrap_or_default();
                let body = json!({ "name": name, "value": value });
                let updated = self.send_json(
                    "PATCH",
                    &format!("repos/{slug}/actions/variables/{}", encode_component(name)),
                    Some(&body),
                );
                if updated.is_ok() {
                    updated
                } else {
                    self.send_json(
                        "POST",
                        &format!("repos/{slug}/actions/variables"),
                        Some(&body),
                    )
                }
            }
            (ForgeKind::Github, "deleteVariable") => {
                let slug = self.repo_slug();
                let name = encode_component(payload["name"].as_str().unwrap_or_default().trim());
                self.send_json(
                    "DELETE",
                    &format!("repos/{slug}/actions/variables/{name}"),
                    None,
                )
            }
            (ForgeKind::Github, "deleteSecret") => {
                let slug = self.repo_slug();
                let name = encode_component(payload["name"].as_str().unwrap_or_default().trim());
                self.send_json(
                    "DELETE",
                    &format!("repos/{slug}/actions/secrets/{name}"),
                    None,
                )
            }
            (ForgeKind::Gitlab, "setVariable") | (ForgeKind::Gitlab, "setSecret") => {
                let project = self.gitlab_project();
                let name = payload["name"].as_str().unwrap_or_default().trim();
                let value = payload["value"].as_str().unwrap_or_default();
                let masked = op == "setSecret" || payload["masked"] == true;
                let body = json!({ "key": name, "value": value, "masked": masked });
                let updated = self.send_json(
                    "PUT",
                    &format!("projects/{project}/variables/{}", encode_component(name)),
                    Some(&body),
                );
                if updated.is_ok() {
                    updated
                } else {
                    self.send_json(
                        "POST",
                        &format!("projects/{project}/variables"),
                        Some(&body),
                    )
                }
            }
            (ForgeKind::Gitlab, "deleteVariable") | (ForgeKind::Gitlab, "deleteSecret") => {
                let project = self.gitlab_project();
                let name = encode_component(payload["name"].as_str().unwrap_or_default().trim());
                self.send_json(
                    "DELETE",
                    &format!("projects/{project}/variables/{name}"),
                    None,
                )
            }
            (ForgeKind::Gitea, "setVariable") => {
                let slug = self.repo_slug();
                let name = encode_component(payload["name"].as_str().unwrap_or_default().trim());
                let value = payload["value"].as_str().unwrap_or_default();
                let body = json!({ "value": value });
                let updated = self.send_json(
                    "PUT",
                    &format!("repos/{slug}/actions/variables/{name}"),
                    Some(&body),
                );
                if updated.is_ok() {
                    updated
                } else {
                    self.send_json(
                        "POST",
                        &format!("repos/{slug}/actions/variables/{name}"),
                        Some(&body),
                    )
                }
            }
            (ForgeKind::Gitea, "deleteVariable") => {
                let slug = self.repo_slug();
                let name = encode_component(payload["name"].as_str().unwrap_or_default().trim());
                self.send_json(
                    "DELETE",
                    &format!("repos/{slug}/actions/variables/{name}"),
                    None,
                )
            }
            (ForgeKind::Gitea, "setSecret") => {
                let slug = self.repo_slug();
                let name = encode_component(payload["name"].as_str().unwrap_or_default().trim());
                let value = payload["value"].as_str().unwrap_or_default();
                self.send_json(
                    "PUT",
                    &format!("repos/{slug}/actions/secrets/{name}"),
                    Some(&json!({ "data": value })),
                )
            }
            (ForgeKind::Gitea, "deleteSecret") => {
                let slug = self.repo_slug();
                let name = encode_component(payload["name"].as_str().unwrap_or_default().trim());
                self.send_json(
                    "DELETE",
                    &format!("repos/{slug}/actions/secrets/{name}"),
                    None,
                )
            }
            _ => Err(ApiError::status(
                400,
                "Setting update is not supported on this forge.",
            )),
        }
    }
}

pub fn resolve_api_base(remote: &RemoteInfo, kind: ForgeKind, override_base: &str) -> String {
    let custom = override_base.trim().trim_end_matches('/');
    if !custom.is_empty() {
        return custom.to_owned();
    }
    let host_port = match remote.port {
        Some(port) => format!("{}:{port}", remote.host),
        None => remote.host.clone(),
    };
    match kind {
        ForgeKind::Github if remote.host == "github.com" => "https://api.github.com".to_owned(),
        ForgeKind::Github => format!("{}://{host_port}/api/v3", remote.scheme),
        ForgeKind::Gitlab => format!("{}://{host_port}/api/v4", remote.scheme),
        ForgeKind::Gitea => format!("{}://{host_port}/api/v1", remote.scheme),
        ForgeKind::Plain => format!("{}://{host_port}", remote.scheme),
    }
}

fn parse_json_response(mut response: ureq::http::Response<ureq::Body>) -> Result<Value, ApiError> {
    let code = response.status().as_u16();
    let bytes = response
        .body_mut()
        .with_config()
        .limit(MAX_JSON_BODY)
        .read_to_vec()
        .map_err(|err| ApiError::network(format!("Reading response failed: {err}")))?;
    let text = String::from_utf8_lossy(&bytes);
    if !(200..300).contains(&code) {
        return Err(ApiError::status(code, extract_error_text(code, &text)));
    }
    if text.trim().is_empty() {
        return Ok(json!({ "ok": true }));
    }
    serde_json::from_str(&text)
        .map_err(|err| ApiError::network(format!("Invalid JSON response: {err}")))
}

fn extract_error_text(code: u16, body: &str) -> String {
    if let Ok(json) = serde_json::from_str::<Value>(body) {
        for key in ["message", "error", "error_description"] {
            if let Some(msg) = json[key].as_str()
                && !msg.trim().is_empty()
            {
                return format!("HTTP {code}: {}", msg.trim());
            }
        }
    }
    let snippet: String = body.trim().chars().take(180).collect();
    if snippet.is_empty() {
        format!("HTTP {code}")
    } else {
        format!("HTTP {code}: {snippet}")
    }
}

fn gitlab_conclusion(status: &str) -> &'static str {
    match status {
        "success" => "success",
        "failed" => "failure",
        "canceled" | "cancelled" => "cancelled",
        "skipped" => "skipped",
        _ => "",
    }
}

// ---------------------------------------------------------------------------
// Response Normalizers
// ---------------------------------------------------------------------------

pub fn normalize_github_repo(v: &Value) -> Value {
    json!({
        "name": v["name"].as_str().unwrap_or_default(),
        "fullName": v["full_name"].as_str().unwrap_or_default(),
        "description": v["description"].as_str().unwrap_or_default(),
        "defaultBranch": v["default_branch"].as_str().unwrap_or("main"),
        "private": v["private"] == true,
        "archived": v["archived"] == true,
        "allowSquashMerge": v["allow_squash_merge"].as_bool().unwrap_or(true),
        "allowMergeCommit": v["allow_merge_commit"].as_bool().unwrap_or(true),
        "allowRebaseMerge": v["allow_rebase_merge"].as_bool().unwrap_or(true),
        "deleteBranchOnMerge": v["delete_branch_on_merge"].as_bool().unwrap_or(false),
        "openIssuesCount": v["open_issues_count"].as_u64().unwrap_or(0),
        "webUrl": v["html_url"].as_str().unwrap_or_default(),
    })
}

pub fn normalize_gitlab_repo(v: &Value) -> Value {
    json!({
        "name": v["name"].as_str().unwrap_or_default(),
        "fullName": v["path_with_namespace"].as_str().unwrap_or_default(),
        "description": v["description"].as_str().unwrap_or_default(),
        "defaultBranch": v["default_branch"].as_str().unwrap_or("main"),
        "private": v["visibility"].as_str().unwrap_or("private") != "public",
        "archived": v["archived"] == true,
        "allowSquashMerge": true,
        "allowMergeCommit": true,
        "allowRebaseMerge": true,
        "deleteBranchOnMerge": v["remove_source_branch_after_merge"].as_bool().unwrap_or(false),
        "openIssuesCount": v["open_issues_count"].as_u64().unwrap_or(0),
        "webUrl": v["web_url"].as_str().unwrap_or_default(),
    })
}

pub fn normalize_gitea_repo(v: &Value) -> Value {
    json!({
        "name": v["name"].as_str().unwrap_or_default(),
        "fullName": v["full_name"].as_str().unwrap_or_default(),
        "description": v["description"].as_str().unwrap_or_default(),
        "defaultBranch": v["default_branch"].as_str().unwrap_or("main"),
        "private": v["private"] == true,
        "archived": v["archived"] == true,
        "allowSquashMerge": v["allow_squash_merge"].as_bool().unwrap_or(true),
        "allowMergeCommit": v["allow_merge_commits"].as_bool().unwrap_or(true),
        "allowRebaseMerge": v["allow_rebase"].as_bool().unwrap_or(true),
        "deleteBranchOnMerge": v["default_delete_branch_after_merge"].as_bool().unwrap_or(false),
        "openIssuesCount": v["open_issues_count"].as_u64().unwrap_or(0),
        "webUrl": v["html_url"].as_str().unwrap_or_default(),
    })
}

pub fn normalize_github_pr(v: &Value) -> Value {
    json!({
        "number": v["number"].as_u64().unwrap_or(0),
        "title": v["title"].as_str().unwrap_or_default(),
        "state": v["state"].as_str().unwrap_or("open"),
        "draft": v["draft"] == true,
        "author": v["user"]["login"].as_str().unwrap_or_default(),
        "sourceBranch": v["head"]["ref"].as_str().unwrap_or_default(),
        "targetBranch": v["base"]["ref"].as_str().unwrap_or_default(),
        "webUrl": v["html_url"].as_str().unwrap_or_default(),
        "updatedAt": v["updated_at"].as_str().unwrap_or_default(),
        "labels": label_names(&v["labels"]),
    })
}

pub fn normalize_gitlab_mr(v: &Value) -> Value {
    let title = v["title"].as_str().unwrap_or_default();
    let draft = v["draft"] == true
        || v["work_in_progress"] == true
        || title.starts_with("Draft:")
        || title.starts_with("WIP:");
    json!({
        "number": v["iid"].as_u64().unwrap_or(0),
        "title": title,
        "state": if v["state"] == "opened" { "open" } else { v["state"].as_str().unwrap_or("open") },
        "draft": draft,
        "author": v["author"]["username"].as_str().unwrap_or_default(),
        "sourceBranch": v["source_branch"].as_str().unwrap_or_default(),
        "targetBranch": v["target_branch"].as_str().unwrap_or_default(),
        "webUrl": v["web_url"].as_str().unwrap_or_default(),
        "updatedAt": v["updated_at"].as_str().unwrap_or_default(),
        "labels": label_names(&v["labels"]),
    })
}

pub fn normalize_gitea_pr(v: &Value) -> Value {
    let title = v["title"].as_str().unwrap_or_default();
    let draft = v["draft"] == true || title.starts_with("WIP:") || title.starts_with("Draft:");
    json!({
        "number": v["number"].as_u64().unwrap_or(0),
        "title": title,
        "state": v["state"].as_str().unwrap_or("open"),
        "draft": draft,
        "author": v["user"]["login"].as_str().unwrap_or_default(),
        "sourceBranch": v["head"]["ref"].as_str().unwrap_or_default(),
        "targetBranch": v["base"]["ref"].as_str().unwrap_or_default(),
        "webUrl": v["html_url"].as_str().unwrap_or_default(),
        "updatedAt": v["updated_at"].as_str().unwrap_or_default(),
        "labels": label_names(&v["labels"]),
    })
}

pub fn normalize_github_run(v: &Value) -> Value {
    json!({
        "id": v["id"].to_string(),
        "name": v["name"].as_str().unwrap_or("Workflow"),
        "branch": v["head_branch"].as_str().unwrap_or_default(),
        "status": v["status"].as_str().unwrap_or_default(),
        "conclusion": v["conclusion"].as_str().unwrap_or_default(),
        "webUrl": v["html_url"].as_str().unwrap_or_default(),
        "createdAt": v["created_at"].as_str().unwrap_or_default(),
    })
}

pub fn normalize_gitlab_pipeline(v: &Value) -> Value {
    let status = v["status"].as_str().unwrap_or_default();
    json!({
        "id": v["id"].to_string(),
        "name": format!("Pipeline #{}", v["id"]),
        "branch": v["ref"].as_str().unwrap_or_default(),
        "status": status,
        "conclusion": gitlab_conclusion(status),
        "webUrl": v["web_url"].as_str().unwrap_or_default(),
        "createdAt": v["created_at"].as_str().unwrap_or_default(),
    })
}

pub fn normalize_gitea_run(v: &Value) -> Value {
    let status = v["status"].as_str().unwrap_or_default();
    json!({
        "id": v["id"].to_string(),
        "name": v["name"].as_str().or_else(|| v["display_title"].as_str()).unwrap_or("Action"),
        "branch": v["head_branch"].as_str().unwrap_or_default(),
        "status": status,
        "conclusion": gitlab_conclusion(status),
        "webUrl": v["url"].as_str().or_else(|| v["html_url"].as_str()).unwrap_or_default(),
        "createdAt": v["created_at"].as_str().unwrap_or_default(),
    })
}

pub fn normalize_github_issue(v: &Value) -> Value {
    json!({
        "number": v["number"].as_u64().unwrap_or(0),
        "title": v["title"].as_str().unwrap_or_default(),
        "state": v["state"].as_str().unwrap_or("open"),
        "author": v["user"]["login"].as_str().unwrap_or_default(),
        "body": v["body"].as_str().unwrap_or_default(),
        "labels": label_names(&v["labels"]),
        "commentsCount": v["comments"].as_u64().unwrap_or(0),
        "webUrl": v["html_url"].as_str().unwrap_or_default(),
        "updatedAt": v["updated_at"].as_str().unwrap_or_default(),
    })
}

pub fn normalize_gitlab_issue(v: &Value) -> Value {
    json!({
        "number": v["iid"].as_u64().unwrap_or(0),
        "title": v["title"].as_str().unwrap_or_default(),
        "state": if v["state"] == "opened" { "open" } else { v["state"].as_str().unwrap_or("open") },
        "author": v["author"]["username"].as_str().unwrap_or_default(),
        "body": v["description"].as_str().unwrap_or_default(),
        "labels": label_names(&v["labels"]),
        "commentsCount": v["user_notes_count"].as_u64().unwrap_or(0),
        "webUrl": v["web_url"].as_str().unwrap_or_default(),
        "updatedAt": v["updated_at"].as_str().unwrap_or_default(),
    })
}

pub fn normalize_gitea_issue(v: &Value) -> Value {
    json!({
        "number": v["number"].as_u64().unwrap_or(0),
        "title": v["title"].as_str().unwrap_or_default(),
        "state": v["state"].as_str().unwrap_or("open"),
        "author": v["user"]["login"].as_str().unwrap_or_default(),
        "body": v["body"].as_str().unwrap_or_default(),
        "labels": label_names(&v["labels"]),
        "commentsCount": v["comments"].as_u64().unwrap_or(0),
        "webUrl": v["html_url"].as_str().unwrap_or_default(),
        "updatedAt": v["updated_at"].as_str().unwrap_or_default(),
    })
}

pub fn label_names(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            item.as_str()
                .or_else(|| item["name"].as_str())
                .map(str::to_owned)
        })
        .collect()
}
