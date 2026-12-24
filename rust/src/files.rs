//! Folders, files, the current branch and this computer's memory. Read-only.

use crate::db::Failure;
use crate::registry::Registry;
use crate::rpc::failed;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const MAX_FILE_BYTES: u64 = 1024 * 1024;
const MAX_ENTRIES: usize = 10_000;

pub fn register(registry: &mut Registry) {
    registry.method("projects.listEntries", "filesystem:read", |call| async move {
        Ok(list_entries(&call.text("cwd"), &call.text("directoryPath")).await)
    });
    registry.method("projects.readFile", "filesystem:read", |call| async move {
        let missing_is_fine = call.payload["allowMissing"] == true;
        let (cwd, path) = (call.text("cwd"), call.text("relativePath"));
        Ok(read_file(&call.app.identity.data_dir, &cwd, &path, missing_is_fine).await)
    });
    registry.method(
        "server.getHostResources",
        "orchestration:read",
        |_| async move { Ok(Ok(host_resources().await?.to_string())) },
    );
}

/// Git without a console window, a pager, or a prompt that nobody would see.
pub fn git(cwd: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(cwd)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        // A project's own settings must not start a program just because its files are read.
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
        ])
        .stdin(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    command
}

pub async fn branch(cwd: &str) -> Value {
    let output = git(Path::new(cwd))
        .args(["symbolic-ref", "--short", "-q", "HEAD"])
        .output()
        .await;
    let name = output
        .as_ref()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default();
    // Exit code 1 is a commit without a branch; 128 is a folder without Git.
    let is_repo = output.is_ok_and(|output| output.status.code() != Some(128));
    json!({ "refName": if name.is_empty() { None } else { Some(name) }, "isRepo": is_repo })
}

pub async fn host_resources() -> Result<Value, Failure> {
    let (total, available, cpus, used) = tokio::task::spawn_blocking(|| {
        let mut system = sysinfo::System::new();
        system.refresh_memory();
        system.refresh_cpu_usage();
        // Use is the change between two readings.
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.max(Duration::from_millis(200)));
        system.refresh_cpu_usage();
        let cpus = system.cpus().len();
        (
            system.total_memory(),
            system.available_memory(),
            cpus,
            system.global_cpu_usage(),
        )
    })
    .await?;
    let sampled_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis() as u64;
    Ok(json!({
        "sampledAt": sampled_at,
        "cpuUtilization": f64::from(used) / 100.0,
        "cpuCount": cpus,
        "availableMemoryBytes": available,
        "totalMemoryBytes": total,
    }))
}

/// A folder inside the project, after links are followed, or nothing.
fn inside(root: &Path, relative: &str) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    let found = root.join(relative).canonicalize().ok()?;
    found.starts_with(&root).then_some(found)
}

/// A path inside the project that is not in this app's own data folder.
pub fn readable(data_dir: &Path, root: &Path, relative: &str) -> Option<PathBuf> {
    let path = inside(root, relative)?;
    let data = data_dir.canonicalize();
    (!data.is_ok_and(|data| path.starts_with(data))).then_some(path)
}

/// Which of these names Git ignores. Without Git, none.
async fn ignored(folder: &Path, names: &[String]) -> Vec<String> {
    let child = git(folder)
        .args(["check-ignore", "-z", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return Vec::new();
    };
    let Some(mut stdin) = child.stdin.take() else {
        return Vec::new();
    };
    let input = names.join("\0") + "\0";
    // Written beside the read: Git answers while it still reads, and either pipe can fill.
    let (_, output) = tokio::join!(
        async move {
            let _ = stdin.write_all(input.as_bytes()).await;
        },
        child.wait_with_output()
    );
    output
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .split('\0')
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

pub async fn list_entries(cwd: &str, relative: &str) -> Result<String, Value> {
    let error = || {
        failed(json!({
            "_tag": "ProjectListEntriesError",
            "cwd": cwd,
            "message": "This folder could not be read.",
        }))
    };
    let folder = inside(Path::new(cwd), relative).ok_or_else(error)?;
    let mut found = tokio::fs::read_dir(&folder).await.map_err(|_| error())?;
    let mut entries: Vec<(String, bool)> = Vec::new();
    while let Ok(Some(entry)) = found.next_entry().await {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" || entries.len() >= MAX_ENTRIES {
            continue;
        }
        let is_folder = tokio::fs::metadata(entry.path())
            .await
            .is_ok_and(|info| info.is_dir());
        entries.push((name, is_folder));
    }
    entries.sort();
    let names: Vec<_> = entries.iter().map(|(name, _)| name.clone()).collect();
    let ignored = ignored(&folder, &names).await;
    let prefix = relative.trim_matches('/');
    let list: Vec<_> = entries
        .iter()
        .map(|(name, is_folder)| {
            let path = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let mut entry = json!({
                "path": path,
                "kind": if *is_folder { "directory" } else { "file" },
            });
            if ignored.contains(name) {
                entry["ignored"] = true.into();
            }
            entry
        })
        .collect();
    Ok(json!({ "entries": list, "truncated": entries.len() >= MAX_ENTRIES }).to_string())
}

/// Reads a text file from a project. Stricter than the original, which also serves other files
/// on this computer: only the project, and never this app's own data folder.
pub async fn read_file(
    data_dir: &Path,
    cwd: &str,
    relative: &str,
    missing_is_fine: bool,
) -> Result<String, Value> {
    let error = |failure: &str| {
        failed(json!({
            "_tag": "ProjectReadFileError",
            "cwd": cwd,
            "relativePath": relative,
            "failure": failure,
            "message": "This file could not be read.",
        }))
    };
    let root = Path::new(cwd);
    if missing_is_fine && !root.join(relative).exists() {
        let empty = json!({
            "relativePath": relative, "contents": "", "byteLength": 0,
            "truncated": false, "exists": false,
        });
        return Ok(empty.to_string());
    }
    let path =
        readable(data_dir, root, relative).ok_or_else(|| error("resolved_path_outside_root"))?;
    let info = tokio::fs::metadata(&path)
        .await
        .map_err(|_| error("operation_failed"))?;
    if !info.is_file() {
        return Err(error("path_not_file"));
    }
    let mut bytes = Vec::new();
    let file = tokio::fs::File::open(&path)
        .await
        .map_err(|_| error("operation_failed"))?;
    tokio::io::AsyncReadExt::read_to_end(
        &mut tokio::io::AsyncReadExt::take(file, MAX_FILE_BYTES),
        &mut bytes,
    )
    .await
    .map_err(|_| error("operation_failed"))?;
    if bytes.contains(&0) {
        return Err(error("binary_file"));
    }
    let truncated = info.len() > MAX_FILE_BYTES;
    Ok(json!({
        "relativePath": relative,
        "contents": String::from_utf8_lossy(&bytes),
        "byteLength": info.len(),
        "truncated": truncated,
        "exists": true,
    })
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stays_inside_the_project_and_out_of_the_data_folder() {
        let base = std::env::temp_dir().join(format!("slop-files-{}", std::process::id()));
        let (project, data) = (base.join("project"), base.join("project/data"));
        std::fs::create_dir_all(&data).unwrap();
        for (file, text) in [
            ("project/a.txt", "a"),
            ("project/data/key", "k"),
            ("out.txt", "o"),
        ] {
            std::fs::write(base.join(file), text).unwrap();
        }
        let read = |path: &'static str| {
            let (project, data) = (project.clone(), data.clone());
            async move { read_file(&data, project.to_str().unwrap(), path, false).await }
        };
        assert!(read("a.txt").await.unwrap().contains(r#""contents":"a""#));
        assert!(read("../out.txt").await.is_err());
        assert!(
            read(base.join("out.txt").to_str().unwrap().to_owned().leak())
                .await
                .is_err()
        );
        assert!(read("data/key").await.is_err());
        std::fs::remove_dir_all(base).unwrap();
    }
}
