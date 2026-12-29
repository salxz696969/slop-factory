//! Persistent per-host forge configuration (tokens, forge kind overrides, self-hosted API base,
//! TLS toggle) and local Kanban board storage under `<data_dir>/forge/`.

use crate::forge::remote::ForgeKind;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const HOSTS_FILE: &str = "hosts.json";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HostConfig {
    pub kind: Option<ForgeKind>,
    pub token: String,
    pub api_base: String,
    pub insecure_tls: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct HostsFile {
    hosts: BTreeMap<String, HostConfig>,
}

fn forge_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("forge")
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let partial = path.with_extension("partial");
    let mut file = std::fs::File::create(&partial)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(partial, path)
}

pub fn load_host(data_dir: &Path, host: &str) -> HostConfig {
    let key = host.trim().to_ascii_lowercase();
    let path = forge_dir(data_dir).join(HOSTS_FILE);
    let Ok(bytes) = std::fs::read(path) else {
        return HostConfig::default();
    };
    let Ok(file) = serde_json::from_slice::<HostsFile>(&bytes) else {
        return HostConfig::default();
    };
    file.hosts.get(&key).cloned().unwrap_or_default()
}

pub fn save_host(
    data_dir: &Path,
    host: &str,
    kind: Option<ForgeKind>,
    token: Option<String>,
    clear_token: bool,
    api_base: Option<String>,
    insecure_tls: Option<bool>,
) -> std::io::Result<HostConfig> {
    let key = host.trim().to_ascii_lowercase();
    let path = forge_dir(data_dir).join(HOSTS_FILE);
    let mut file = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<HostsFile>(&bytes).ok())
        .unwrap_or_default();

    let entry = file.hosts.entry(key).or_default();
    if let Some(kind) = kind {
        entry.kind = Some(kind);
    }
    if clear_token {
        entry.token.clear();
    } else if let Some(token) = token {
        let trimmed = token.trim().to_owned();
        if !trimmed.is_empty() {
            entry.token = trimmed;
        }
    }
    if let Some(api_base) = api_base {
        entry.api_base = api_base.trim().trim_end_matches('/').to_owned();
    }
    if let Some(insecure_tls) = insecure_tls {
        entry.insecure_tls = insecure_tls;
    }

    let saved = entry.clone();
    let serialized = serde_json::to_string_pretty(&file).map_err(std::io::Error::other)?;
    write_atomic(&path, &serialized)?;
    Ok(saved)
}

/// Resolves the token for a host: saved host token first, then standard environment variables,
/// and finally `gh auth token` for GitHub hosts.
pub fn resolve_token(host: &str, kind: ForgeKind, config: &HostConfig) -> String {
    if !config.token.trim().is_empty() {
        return config.token.trim().to_owned();
    }
    let host_lower = host.to_ascii_lowercase();
    let env_vars: &[&str] = match kind {
        ForgeKind::Github if host_lower == "github.com" => &["GH_TOKEN", "GITHUB_TOKEN"],
        ForgeKind::Github => &["GH_ENTERPRISE_TOKEN", "GITHUB_TOKEN"],
        ForgeKind::Gitlab => &["GITLAB_TOKEN", "GL_TOKEN"],
        ForgeKind::Gitea => &["GITEA_TOKEN", "FORGEJO_TOKEN"],
        ForgeKind::Plain => &[],
    };
    for name in env_vars {
        if let Ok(value) = std::env::var(name)
            && !value.trim().is_empty()
        {
            return value.trim().to_owned();
        }
    }
    if kind == ForgeKind::Github {
        return gh_cli_token(&host_lower);
    }
    String::new()
}

#[cfg(test)]
fn gh_cli_token(_host: &str) -> String {
    String::new()
}

#[cfg(not(test))]
fn gh_cli_token(host: &str) -> String {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    const TTL: Duration = Duration::from_secs(300);
    static CACHE: OnceLock<Mutex<BTreeMap<String, (Instant, String)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(BTreeMap::new()));
    if let Ok(map) = cache.lock()
        && let Some((at, token)) = map.get(host)
        && at.elapsed() < TTL
    {
        return token.clone();
    }
    let mut cmd = std::process::Command::new("gh");
    cmd.args(["auth", "token", "--hostname", host])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let token = cmd
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_default();
    if let Ok(mut map) = cache.lock() {
        map.insert(host.to_owned(), (Instant::now(), token.clone()));
    }
    token
}

// ---------------------------------------------------------------------------
// Local Kanban Board persistence (works for every repo, even plain Git)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalCard {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalColumn {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub cards: Vec<LocalCard>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalBoard {
    pub id: String,
    pub name: String,
    pub columns: Vec<LocalColumn>,
}

impl LocalBoard {
    pub fn default_board() -> Self {
        Self {
            id: "local".to_owned(),
            name: "Local Board".to_owned(),
            columns: vec![
                LocalColumn {
                    id: "backlog".to_owned(),
                    name: "Backlog".to_owned(),
                    color: "#8c91aa".to_owned(),
                    cards: Vec::new(),
                },
                LocalColumn {
                    id: "todo".to_owned(),
                    name: "To Do".to_owned(),
                    color: "#51a2ff".to_owned(),
                    cards: Vec::new(),
                },
                LocalColumn {
                    id: "in-progress".to_owned(),
                    name: "In Progress".to_owned(),
                    color: "#ffb900".to_owned(),
                    cards: Vec::new(),
                },
                LocalColumn {
                    id: "review".to_owned(),
                    name: "Review".to_owned(),
                    color: "#a684ff".to_owned(),
                    cards: Vec::new(),
                },
                LocalColumn {
                    id: "done".to_owned(),
                    name: "Done".to_owned(),
                    color: "#00bc7d".to_owned(),
                    cards: Vec::new(),
                },
            ],
        }
    }
}

fn board_path(data_dir: &Path, repo_key: &str) -> PathBuf {
    let mut hasher = Sha256::new();
    hasher.update(repo_key.as_bytes());
    let hex: String = hasher
        .finalize()
        .iter()
        .take(12)
        .map(|b| format!("{b:02x}"))
        .collect();
    forge_dir(data_dir)
        .join("boards")
        .join(format!("{hex}.json"))
}

pub fn load_local_board(data_dir: &Path, repo_key: &str) -> LocalBoard {
    let path = board_path(data_dir, repo_key);
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<LocalBoard>(&bytes).ok())
        .filter(|board| !board.columns.is_empty())
        .unwrap_or_else(LocalBoard::default_board)
}

pub fn save_local_board(
    data_dir: &Path,
    repo_key: &str,
    board: &LocalBoard,
) -> std::io::Result<()> {
    let path = board_path(data_dir, repo_key);
    let text = serde_json::to_string_pretty(board).map_err(std::io::Error::other)?;
    write_atomic(&path, &text)
}
