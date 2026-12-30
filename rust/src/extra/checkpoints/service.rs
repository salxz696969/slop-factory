//! Names of snapshots, the records that describe them, and one turn at a time per folder.

use super::capture::{Captured, capture};
use super::diff::{ChangedFile, Comparison, changed_files};
use super::git::{Git, commit_of, delete_refs, is_repository};
use super::restore::restore;
use crate::db::Failure;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

const PREFIX: &str = "refs/t3/orchestration-v2/checkpoints";
/// The turn waits for this snapshot, so a folder that is too slow starts without one.
const BASELINE_TIME: Duration = Duration::from_secs(5);

fn scope_ref(scope_id: &str, name: &str) -> String {
    let digest = Sha256::digest(scope_id.as_bytes());
    let mut key = String::with_capacity(32);
    for byte in &digest[..16] {
        let _ = write!(key, "{byte:02x}");
    }
    format!("{PREFIX}/{}/{name}", URL_SAFE_NO_PAD.encode(key))
}

pub fn reference(scope_id: &str, ordinal: i64) -> String {
    scope_ref(scope_id, &format!("ordinal/{ordinal}"))
}

/// Encodes a part of an id as `encodeURIComponent` does.
fn part(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte.into());
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

pub fn scope_id(thread_id: &str) -> String {
    format!("checkpoint-scope:thread:{}:name:root", part(thread_id))
}

fn checkpoint_id(scope_id: &str, ordinal: i64) -> String {
    format!("checkpoint:scope:{}:name:{ordinal}", part(scope_id))
}

/// For each folder, the other folders inside it that have snapshots of their own, `/` between
/// their names. A submodule is not one: its commit belongs to the outer repository's changes.
pub async fn nested(folders: &[(String, String)]) -> HashMap<String, Vec<String>> {
    let real: Vec<(&str, String)> = folders
        .iter()
        .map(|(id, cwd)| (id.as_str(), super::super::paths::real(cwd)))
        .collect();
    let mut found = HashMap::new();
    for (id, outer) in &real {
        let mut inside: Vec<String> = real
            .iter()
            .filter_map(|(_, inner)| {
                let rest = Path::new(inner).strip_prefix(outer).ok()?;
                let parts: Vec<_> = rest.iter().map(|part| part.to_string_lossy()).collect();
                (!parts.is_empty()).then(|| parts.join("/"))
            })
            .collect();
        if inside.is_empty() {
            continue;
        }
        inside.sort();
        inside.dedup();
        let declared = Git::new(Path::new(outer))
            .args(["config", "--file", ".gitmodules", "--null"])
            .args(["--get-regexp", r"^submodule\..*\.path$"])
            .any()
            .await
            .map(|config| config.text())
            .unwrap_or_default();
        let submodules: Vec<&str> = declared
            .split('\0')
            .filter_map(|entry| entry.split_once('\n'))
            .map(|(_, path)| path)
            .collect();
        let own: Vec<String> = inside
            .iter()
            .filter(|path| !submodules.contains(&path.as_str()))
            // Git does not look inside these, and refuses the name of anything in a submodule.
            .filter(|path| {
                let others = inside.iter().map(String::as_str);
                !others
                    .chain(submodules.iter().copied())
                    .any(|other| path.starts_with(&format!("{other}/")))
            })
            .cloned()
            .collect();
        if !own.is_empty() {
            found.insert((*id).to_owned(), own);
        }
    }
    found
}

/// The run whose end a snapshot records.
pub struct Turn<'a> {
    pub thread_id: &'a str,
    pub run_id: &'a str,
    pub node_id: &'a str,
    pub ordinal: i64,
    pub cwd: &'a Path,
    /// A side chat works in its parent's folder, so it takes no snapshots of its own.
    pub side_chat: bool,
}

/// One use of a folder at a time: snapshots, going back and their preparation never overlap.
#[derive(Default)]
pub struct Checkpoints {
    folders: std::sync::Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

impl Checkpoints {
    fn folder(&self, cwd: &Path) -> Arc<Mutex<()>> {
        let mut folders = self.folders.lock().unwrap_or_else(|held| held.into_inner());
        folders.retain(|_, lock| Arc::strong_count(lock) > 1);
        let name = super::super::paths::real(&cwd.to_string_lossy());
        folders.entry(name).or_default().clone()
    }

    /// Before a turn starts: how the files are now, unless a snapshot already says so. The turn
    /// goes on without one when this takes too long, and then nobody can go back to this point.
    pub async fn before_turn(&self, thread_id: &str, cwd: &Path, ordinal: i64) {
        let reference = reference(&scope_id(thread_id), ordinal);
        let folder = self.folder(cwd);
        let take = async {
            let _turn = folder.lock().await;
            let (repo, existing) = tokio::join!(is_repository(cwd), commit_of(cwd, &reference));
            if repo? && existing?.is_none() {
                capture(cwd, &reference, None, &[]).await?;
            }
            Ok::<_, Failure>(())
        };
        match tokio::time::timeout(BASELINE_TIME, take).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => eprintln!("No snapshot from before a turn: {error}"),
            Err(_) => eprintln!("No snapshot from before a turn: it took too long"),
        }
    }

    /// The record of the snapshot from before a turn, which has no turn of its own.
    pub async fn baseline(&self, turn: &Turn<'_>, ordinal: i64, requested_at: &str) -> Value {
        let scope = scope_id(turn.thread_id);
        let folder = self.folder(turn.cwd);
        let _turn = folder.lock().await;
        let status = async {
            if turn.side_chat || !is_repository(turn.cwd).await? {
                return Ok("missing");
            }
            let found = commit_of(turn.cwd, &reference(&scope, ordinal)).await?;
            Ok::<_, Failure>(if found.is_some() { "ready" } else { "missing" })
        };
        let status = status.await.unwrap_or_else(|error| {
            eprintln!("The snapshot from before a turn could not be read: {error}");
            "error"
        });
        record(turn, ordinal, false, status, Vec::new(), requested_at)
    }

    /// After a turn: takes the snapshot and lists the files the turn changed. A snapshot that
    /// fails is recorded as such, because the turn itself is finished either way.
    pub async fn after_turn(&self, turn: &Turn<'_>, now: &str) -> Value {
        let folder = self.folder(turn.cwd);
        let _turn = folder.lock().await;
        let taken = async {
            if turn.side_chat || !is_repository(turn.cwd).await? {
                return Ok(("missing", Vec::new()));
            }
            let scope = scope_id(turn.thread_id);
            let to = reference(&scope, turn.ordinal);
            let from = reference(&scope, (turn.ordinal - 1).max(0));
            let before = (turn.ordinal > 0).then_some(from.as_str());
            let range = match capture(turn.cwd, &to, before, &[]).await? {
                Captured::Unsupported => return Ok(("missing", Vec::new())),
                Captured::Ready(range) => range,
            };
            let files = match range {
                Some(range) if !range.unchanged => {
                    let comparison = Comparison::captured(turn.cwd, range, &[]);
                    changed_files(&comparison).await.unwrap_or_else(|error| {
                        eprintln!("The files a turn changed could not be listed: {error}");
                        Vec::new()
                    })
                }
                _ => Vec::new(),
            };
            let files = files.iter().map(ChangedFile::summary).collect();
            Ok::<_, Failure>(("ready", files))
        };
        let (status, files) = taken.await.unwrap_or_else(|error| {
            eprintln!("No snapshot after a turn: {error}");
            ("error", Vec::new())
        });
        record(turn, turn.ordinal, true, status, files, now)
    }

    /// Puts the files of a thread's folder back. All of them, or on a failure none. With `again`,
    /// a stop of the server cut it short before, and what is there now is kept as well.
    pub async fn go_back(
        &self,
        thread_id: &str,
        cwd: &Path,
        ordinal: i64,
        again: bool,
    ) -> Result<(), Failure> {
        let scope = scope_id(thread_id);
        let later = scope_ref(&scope, &format!("after-stop/{}", crate::time::uuid()));
        let later = again.then_some(later);
        let (to, keep) = (reference(&scope, ordinal), scope_ref(&scope, "pre-rewind"));
        let (cwd, folder) = (cwd.to_owned(), self.folder(cwd));
        // On a task of its own, so that a caller that goes away does not stop it halfway.
        let work = tokio::spawn(async move {
            let _turn = folder.lock().await;
            restore(&cwd, &to, &keep, later.as_deref(), &[]).await
        });
        work.await?
    }

    /// Forgets the snapshots of turns that were taken back, whose numbers new turns will use.
    pub async fn forget(&self, thread_id: &str, cwd: &Path, ordinals: &[i64]) {
        let scope = scope_id(thread_id);
        let references: Vec<_> = ordinals
            .iter()
            .map(|ordinal| reference(&scope, *ordinal))
            .collect();
        let folder = self.folder(cwd);
        let _turn = folder.lock().await;
        if let Err(error) = delete_refs(cwd, &references).await {
            eprintln!("Snapshots of turns that were taken back are still there: {error}");
        }
    }
}

fn record(
    turn: &Turn<'_>,
    ordinal: i64,
    of_turn: bool,
    status: &str,
    files: Vec<Value>,
    captured_at: &str,
) -> Value {
    let scope = scope_id(turn.thread_id);
    let parent = (of_turn && ordinal > 0).then(|| checkpoint_id(&scope, ordinal - 1));
    json!({
        "id": checkpoint_id(&scope, ordinal),
        "threadId": turn.thread_id,
        "scopeId": scope,
        "runId": of_turn.then_some(turn.run_id),
        "nodeId": turn.node_id,
        "parentCheckpointId": parent,
        "ordinalWithinScope": ordinal,
        "appRunOrdinal": of_turn.then_some(ordinal),
        "ref": reference(&scope, ordinal),
        "status": status,
        "files": files,
        "capturedAt": captured_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl Folder {
        async fn git(&self, args: &[&str]) -> String {
            let git = Git::new(&self.0).args(["-c", "user.name=T", "-c", "user.email=t"]);
            git.args(args).run().await.unwrap().text()
        }

        async fn repository() -> Self {
            let name = format!("slop-checkpoint-{}", crate::time::uuid());
            let folder = Folder(std::env::temp_dir().join(name));
            std::fs::create_dir(&folder.0).unwrap();
            folder.git(&["init", "-q", "-b", "main"]).await;
            folder.write("a.txt", "one\n");
            folder.write(".gitignore", "*.env\n");
            folder.git(&["add", "."]).await;
            folder.git(&["commit", "-qm", "first"]).await;
            folder
        }

        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.0.join(name), text).unwrap();
        }

        fn read(&self, name: &str) -> Option<String> {
            std::fs::read_to_string(self.0.join(name)).ok()
        }

        fn turn(&self, ordinal: i64) -> Turn<'_> {
            Turn {
                thread_id: "t:1",
                run_id: "run",
                node_id: "node",
                ordinal,
                cwd: &self.0,
                side_chat: false,
            }
        }
    }

    #[tokio::test]
    async fn records_a_turn_and_goes_back() {
        let folder = Folder::repository().await;
        let checkpoints = Checkpoints::default();
        checkpoints.before_turn("t:1", &folder.0, 0).await;
        folder.write("a.txt", "one\ntwo\n");
        folder.write("new.txt", "new\n");
        folder.write("secret.env", "kept\n");
        let first = checkpoints.baseline(&folder.turn(1), 0, "then").await;
        assert_eq!(
            (&first["status"], &first["runId"]),
            (&json!("ready"), &Value::Null)
        );
        let done = checkpoints.after_turn(&folder.turn(1), "now").await;
        assert_eq!(
            done["id"],
            "checkpoint:scope:checkpoint-scope%3Athread%3At%253A1%3Aname%3Aroot:name:1"
        );
        assert_eq!(done["parentCheckpointId"], first["id"]);
        assert_eq!(
            done["files"],
            json!([
                { "path": "a.txt", "kind": "modified", "additions": 1, "deletions": 0 },
                { "path": "new.txt", "kind": "modified", "additions": 1, "deletions": 0 },
            ])
        );
        checkpoints
            .go_back("t:1", &folder.0, 0, false)
            .await
            .unwrap();
        assert_eq!(folder.read("a.txt").unwrap(), "one\n");
        assert_eq!(folder.read("new.txt"), None);
        assert_eq!(folder.read("secret.env").unwrap(), "kept\n");
        assert_eq!(folder.git(&["log", "--format=%s"]).await, "first\n");
        checkpoints.forget("t:1", &folder.0, &[1]).await;
        let refs = folder.git(&["for-each-ref", "--format=%(refname)"]).await;
        assert_eq!(
            refs,
            format!("refs/heads/main\n{}\n", reference(&scope_id("t:1"), 0))
        );
    }

    #[tokio::test]
    async fn a_failure_leaves_everything_as_it_was() {
        let folder = Folder::repository().await;
        let checkpoints = Checkpoints::default();
        checkpoints.before_turn("t:1", &folder.0, 0).await;
        folder.write("a.txt", "staged\n");
        folder.git(&["add", "a.txt"]).await;
        folder.write("a.txt", "staged and more\n");
        folder.write("new.txt", "new\n");
        let status = folder.git(&["status", "--porcelain"]).await;

        // There is no such snapshot.
        assert!(
            checkpoints
                .go_back("t:1", &folder.0, 7, false)
                .await
                .is_err()
        );
        // Another Git command holds the index.
        let lock = folder.0.join(".git/index.lock");
        std::fs::write(&lock, "").unwrap();
        let error = checkpoints
            .go_back("t:1", &folder.0, 0, false)
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), super::super::git::LOCKED);
        std::fs::remove_file(&lock).unwrap();

        assert_eq!(folder.read("a.txt").unwrap(), "staged and more\n");
        assert_eq!(folder.read("new.txt").unwrap(), "new\n");
        assert_eq!(folder.git(&["status", "--porcelain"]).await, status);
        assert_eq!(folder.git(&["show", ":a.txt"]).await, "staged\n");
    }

    #[tokio::test]
    async fn a_second_attempt_keeps_what_was_done_since() {
        let folder = Folder::repository().await;
        let checkpoints = Checkpoints::default();
        checkpoints.before_turn("t:1", &folder.0, 0).await;
        folder.write("a.txt", "written since\n");
        checkpoints
            .go_back("t:1", &folder.0, 0, true)
            .await
            .unwrap();
        assert_eq!(folder.read("a.txt").unwrap(), "one\n");
        let refs = folder.git(&["for-each-ref", "--format=%(refname)"]).await;
        let later = refs.lines().find(|name| name.contains("/after-stop/"));
        let kept = format!("{}:a.txt", later.unwrap());
        assert_eq!(folder.git(&["show", &kept]).await, "written since\n");
    }

    #[tokio::test]
    async fn never_replaces_the_only_copy_of_earlier_work() {
        let folder = Folder::repository().await;
        let checkpoints = Checkpoints::default();
        checkpoints.before_turn("t:1", &folder.0, 0).await;
        folder.write("a.txt", "work\n");
        let keep = scope_ref(&scope_id("t:1"), "pre-rewind");
        capture(&folder.0, &keep, None, &[]).await.unwrap();
        // An earlier attempt left the folder like this and could not put the work back.
        folder.write("a.txt", "half\n");
        let missing = reference(&scope_id("t:1"), 0) + "/not-there";
        let broken = restore(&folder.0, &missing, &keep, None, &[]).await;
        assert!(broken.is_err());
        let kept = folder.git(&["show", &format!("{keep}:a.txt")]).await;
        assert_eq!(kept, "work\n");
    }

    #[tokio::test]
    async fn a_folder_without_git_and_a_side_chat_have_no_snapshot() {
        let folder = Folder::repository().await;
        let checkpoints = Checkpoints::default();
        let mut turn = folder.turn(1);
        turn.side_chat = true;
        let record = checkpoints.after_turn(&turn, "now").await;
        assert_eq!(
            (&record["status"], &record["files"]),
            (&json!("missing"), &json!([]))
        );
        std::fs::remove_dir_all(folder.0.join(".git")).unwrap();
        let record = checkpoints.after_turn(&folder.turn(1), "now").await;
        assert_eq!(record["status"], "missing");
    }
}
