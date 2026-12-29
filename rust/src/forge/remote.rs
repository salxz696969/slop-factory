//! Inspecting a Git repository's remote URL, current branch, and ahead/behind state.

use crate::extra::run_git;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ForgeKind {
    Github,
    Gitlab,
    Gitea,
    Plain,
}

impl ForgeKind {
    pub fn from_str_opt(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "github" | "ghe" | "github-enterprise" => Some(Self::Github),
            "gitlab" => Some(Self::Gitlab),
            "gitea" | "forgejo" => Some(Self::Gitea),
            "plain" | "git" => Some(Self::Plain),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Github => "github",
            Self::Gitlab => "gitlab",
            Self::Gitea => "gitea",
            Self::Plain => "plain",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteInfo {
    pub name: String,
    pub url: String,
    pub web_url: String,
    pub scheme: String,
    pub host: String,
    pub port: Option<u16>,
    pub owner: String,
    pub repo: String,
    /// Full repository path (`owner/repo`, or `group/subgroup/repo` on GitLab).
    pub path: String,
    pub detected_kind: ForgeKind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalGitState {
    pub has_remote: bool,
    pub remote: Option<RemoteInfo>,
    pub remotes: Vec<String>,
    pub branch: String,
    pub default_branch: String,
    pub ahead: u32,
    pub behind: u32,
}

/// Parses an HTTPS, HTTP, SSH, or SCP-style Git remote URL into structured fields.
pub fn parse_remote_url(remote_name: &str, raw: &str) -> Option<RemoteInfo> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let (scheme, authority_and_path) = if let Some((scheme, rest)) = trimmed.split_once("://") {
        let lower = scheme.to_ascii_lowercase();
        if !matches!(lower.as_str(), "http" | "https" | "ssh" | "git") {
            return None;
        }
        (lower, rest)
    } else if let Some((left, path)) = trimmed.split_once(':') {
        // SCP-like syntax: `git@github.com:owner/repo.git` (avoid Windows drive paths like `C:\...`).
        if left.len() <= 1 || left.contains('/') || left.contains('\\') || path.starts_with('\\') {
            return None;
        }
        let host = left.rsplit_once('@').map_or(left, |(_, host)| host);
        return build_remote(remote_name, "ssh", host, None, path);
    } else {
        return None;
    };

    let (authority, path) = authority_and_path.split_once('/')?;
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
    let (host, port) = split_host_port(host_port)?;
    build_remote(remote_name, &scheme, host, port, path)
}

fn split_host_port(host_port: &str) -> Option<(&str, Option<u16>)> {
    if host_port.is_empty() {
        return None;
    }
    if let Some(rest) = host_port.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        let port = after.strip_prefix(':').and_then(|p| p.parse::<u16>().ok());
        return (!host.is_empty()).then_some((host, port));
    }
    if let Some((host, port_str)) = host_port.rsplit_once(':')
        && let Ok(port) = port_str.parse::<u16>()
    {
        return (!host.is_empty()).then_some((host, Some(port)));
    }
    Some((host_port, None))
}

fn build_remote(
    remote_name: &str,
    scheme: &str,
    host: &str,
    port: Option<u16>,
    raw_path: &str,
) -> Option<RemoteInfo> {
    let host_lower = host.trim().to_ascii_lowercase();
    if host_lower.is_empty() || host_lower.contains(char::is_whitespace) {
        return None;
    }
    let clean_path = raw_path
        .trim()
        .trim_start_matches('/')
        .trim_end_matches('/')
        .strip_suffix(".git")
        .unwrap_or_else(|| {
            raw_path
                .trim()
                .trim_start_matches('/')
                .trim_end_matches('/')
        });
    let (owner, repo) = clean_path.rsplit_once('/')?;
    if owner.is_empty() || repo.is_empty() {
        return None;
    }

    let web_scheme = if scheme == "http" { "http" } else { "https" };
    let web_port = match (scheme, port) {
        ("http", Some(80)) | ("https", Some(443)) | ("ssh", _) | ("git", _) => None,
        (_, p) => p,
    };
    let host_with_port = match web_port {
        Some(p) => format!("{host_lower}:{p}"),
        None => host_lower.clone(),
    };
    let web_url = format!("{web_scheme}://{host_with_port}/{clean_path}");
    let sanitized_url = match port {
        Some(p) => format!("{scheme}://{host_lower}:{p}/{clean_path}"),
        None => format!("{scheme}://{host_lower}/{clean_path}"),
    };
    let detected_kind = detect_kind(&host_lower);

    Some(RemoteInfo {
        name: remote_name.to_owned(),
        url: sanitized_url,
        web_url,
        scheme: web_scheme.to_owned(),
        host: host_lower,
        port: web_port,
        owner: owner.to_owned(),
        repo: repo.to_owned(),
        path: clean_path.to_owned(),
        detected_kind,
    })
}

pub fn detect_kind(host: &str) -> ForgeKind {
    let host = host.to_ascii_lowercase();
    if host == "github.com" || host.ends_with(".github.com") || host.contains("github") {
        ForgeKind::Github
    } else if host == "gitlab.com" || host.ends_with(".gitlab.com") || host.contains("gitlab") {
        ForgeKind::Gitlab
    } else if host == "codeberg.org"
        || host.contains("gitea")
        || host.contains("forgejo")
        || host.contains("gogs")
    {
        ForgeKind::Gitea
    } else {
        ForgeKind::Plain
    }
}

/// Inspects the local repository for remote URL, active branch, default branch, and sync state.
pub async fn inspect_local(cwd: &Path) -> LocalGitState {
    if !cwd.is_dir() {
        return LocalGitState::default();
    }
    let inside = run_git(cwd, &["rev-parse", "--is-inside-work-tree"]).await;
    if inside.as_deref() != Ok("true") {
        return LocalGitState::default();
    }

    let remotes_raw = run_git(cwd, &["remote"]).await.unwrap_or_default();
    let remotes: Vec<String> = remotes_raw
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();

    let preferred = if remotes.iter().any(|r| r == "origin") {
        Some("origin".to_owned())
    } else {
        remotes.first().cloned()
    };

    let mut remote = None;
    if let Some(name) = preferred
        && let Ok(url) = run_git(cwd, &["remote", "get-url", &name]).await
    {
        remote = parse_remote_url(&name, &url);
    }

    let branch = run_git(cwd, &["symbolic-ref", "--short", "-q", "HEAD"])
        .await
        .unwrap_or_default();

    let default_branch = remote
        .as_ref()
        .map(|r| format!("refs/remotes/{}/HEAD", r.name))
        .unwrap_or_else(|| "refs/remotes/origin/HEAD".to_owned());
    let default_branch = run_git(cwd, &["symbolic-ref", "--short", &default_branch])
        .await
        .ok()
        .and_then(|s| s.split_once('/').map(|(_, b)| b.to_owned()))
        .unwrap_or_else(|| "main".to_owned());

    let (ahead, behind) = parse_ahead_behind(
        &run_git(cwd, &["rev-list", "--left-right", "--count", "@{u}...HEAD"])
            .await
            .unwrap_or_default(),
    );

    LocalGitState {
        has_remote: remote.is_some(),
        remote,
        remotes,
        branch,
        default_branch,
        ahead,
        behind,
    }
}

fn parse_ahead_behind(output: &str) -> (u32, u32) {
    let mut parts = output.split_whitespace();
    let behind = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let ahead = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    (ahead, behind)
}
