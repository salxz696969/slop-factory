//! The Git repositories in a folder that holds several projects, and what an agent edited there, with or without Git.

use crate::db::Failure;
use crate::registry::{Outcome, Registry};
use crate::{App, outside, review, workspaces};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use tokio::task::JoinSet;

/// So many folders down a repository is looked for.
const DEEP: usize = 4;
const MOST_FOLDERS: usize = 20_000;
const MOST: usize = 60;
/// So many repositories are looked at together.
const TOGETHER: usize = 6;
/// The text of the edits of one file.
const MOST_TEXT: usize = 200_000;
/// What tools fill by themselves.
const SKIPPED: &[&str] = &[
    "node_modules",
    "target",
    "dist",
    "build",
    "vendor",
    "venv",
    "__pycache__",
    "Pods",
    "DerivedData",
    "Library",
];
/// Folders of the person that the system guards. They are not looked into from the home folder.
const PERSONAL: &[&str] = &[
    "Desktop",
    "Documents",
    "Downloads",
    "Movies",
    "Music",
    "Pictures",
    "Videos",
];

pub fn register(registry: &mut Registry) {
    registry.method(
        "review.getRepositories",
        "filesystem:read",
        |call| async move {
            let cwd = call.text("cwd");
            if !workspaces::knows(&call.app, &cwd).await {
                return Ok(Ok(json!({ "repositories": [] }).to_string()));
            }
            let found = all(Path::new(&cwd), &call.payload).await?;
            Ok(Ok(json!({ "repositories": found }).to_string()))
        },
    );
    registry.method(
        "review.getThreadEdits",
        "orchestration:read",
        |call| async move { thread_edits(&call.app, &call.text("threadId"), &call.text("cwd")).await },
    );
}

/// The folders below this one that have a repository of their own, from this one on.
fn below(root: &Path) -> Vec<String> {
    let at_home = std::env::home_dir().is_some_and(|home| home == root);
    let mut found = Vec::new();
    let mut left = VecDeque::from([(root.to_owned(), String::new(), 0)]);
    let mut looked = 0;
    while let Some((folder, path, deep)) = left.pop_front() {
        looked += 1;
        if looked > MOST_FOLDERS || found.len() >= MOST {
            break;
        }
        if deep > 0 && folder.join(".git").exists() {
            found.push(path.clone());
        }
        if deep == DEEP {
            continue;
        }
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            // A link can lead back to where it is, so it is not followed.
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let personal = at_home && deep == 0 && PERSONAL.contains(&&*name);
            if name.starts_with('.') || SKIPPED.contains(&&*name) || personal {
                continue;
            }
            let path = if path.is_empty() {
                name
            } else {
                format!("{path}/{name}")
            };
            left.push_back((entry.path(), path, deep + 1));
        }
    }
    found.sort_by_key(|path| path.to_lowercase());
    found
}

/// The repository of the folder itself, if it has one, and those below it. Each with its branch and with what is not
/// committed: the numbers, and the text too when that is asked for.
async fn all(root: &Path, asked: &Value) -> Result<Vec<Value>, Failure> {
    let folder = root.to_owned();
    let mut paths = tokio::task::spawn_blocking(move || below(&folder)).await?;
    if review::line(root, &["rev-parse", "--show-toplevel"])
        .await
        .is_some()
    {
        paths.insert(0, String::new());
    }
    let mut left = paths.into_iter().enumerate();
    let mut working = JoinSet::new();
    let mut found = Vec::new();
    loop {
        while working.len() < TOGETHER
            && let Some((place, path)) = left.next()
        {
            let (folder, asked) = (root.join(&path), asked.clone());
            working.spawn(async move { (place, state(folder, &path, &asked).await) });
        }
        let Some(one) = working.join_next().await else {
            break;
        };
        found.push(one?);
    }
    found.sort_by_key(|(place, _)| *place);
    Ok(found.into_iter().map(|(_, state)| state).collect())
}

async fn state(folder: PathBuf, path: &str, asked: &Value) -> Value {
    let prefix = if path.is_empty() {
        String::new()
    } else {
        format!("{path}/")
    };
    let input = json!({
        "sourceKind": "working-tree", "metadataOnly": asked["diffs"] != true,
        "ignoreWhitespace": asked["ignoreWhitespace"], "prefix": prefix,
    });
    let branch = review::line(&folder, &["symbolic-ref", "--short", "-q", "HEAD"]).await;
    let mut state =
        json!({ "path": path, "branch": branch, "files": 0, "additions": 0, "deletions": 0 });
    let top = review::line(&folder, &["rev-parse", "--show-toplevel"]).await;
    let Some(top) = top.map(PathBuf::from) else {
        // A copy of a repository points to it with a small file, and then one of the two was moved.
        let moved = folder.join(".git").is_file();
        state["problem"] = if moved { "moved" } else { "broken" }.into();
        return state;
    };
    match review::sources(&top, &input).await {
        Ok(sources) => {
            let source = sources.into_iter().next().unwrap_or_default();
            let (added, removed) = review::totals(&source["files"]);
            state["files"] = source["files"].as_array().map_or(0, Vec::len).into();
            (state["additions"], state["deletions"]) = (added.into(), removed.into());
            if asked["diffs"] == true {
                state["diff"] = source["diff"].clone();
            }
        }
        Err(error) => state["problem"] = error.to_string().into(),
    }
    state
}

/// What an agent edited in a chat with its own tools. This needs no Git.
async fn thread_edits(app: &App, thread: &str, cwd: &str) -> Outcome {
    let items = if outside::is_outside(thread) {
        outside::edits(app, thread).await?
    } else {
        let thread = thread.to_owned();
        app.db
            .read(move |connection| stored(connection, &thread))
            .await?
    };
    Ok(Ok(json!({ "edits": edits(&items, cwd) }).to_string()))
}

/// The edits of a thread and of the agents that it started, the first one first. What was taken back is left out.
fn stored(connection: &Connection, thread: &str) -> Result<Vec<Value>, Failure> {
    let mut query = connection.prepare_cached(
        "SELECT i.payload_json FROM orchestration_v2_projection_turn_items i
         LEFT JOIN orchestration_v2_projection_runs r ON r.run_id = i.run_id
         WHERE i.type = 'file_change' AND i.status = 'completed'
           AND (r.status IS NULL OR r.status <> 'rolled_back')
           AND (i.thread_id = ?1 OR i.thread_id IN (
             SELECT thread_id FROM orchestration_v2_projection_threads
             WHERE json_valid(payload_json)
               AND json_extract(payload_json, '$.lineage.relationshipToParent') = 'subagent'
               AND json_extract(payload_json, '$.lineage.parentThreadId') = ?1))
         ORDER BY i.updated_at, i.ordinal",
    )?;
    let rows = query.query_map([thread], |row| row.get::<_, String>(0))?;
    let mut items = Vec::new();
    for row in rows {
        items.push(serde_json::from_str(&row?)?);
    }
    Ok(items)
}

#[derive(Default)]
struct Edited {
    path: String,
    /// What Git would say about the whole file: that it is new or gone.
    mode: &'static str,
    hunks: String,
}

/// The edits by file, each file as one text that reads like a change from Git.
fn edits(items: &[Value], cwd: &str) -> Vec<Value> {
    let mut files: Vec<Edited> = Vec::new();
    for item in items {
        let text = |name: &str| item[name].as_str().unwrap_or_default();
        for mut part in parts(text("diffStr"), text("fileName")) {
            part.path = within(&part.path, cwd);
            if part.mode.is_empty() && text("operation") == "create" {
                part.mode = "new file";
            }
            match files.iter_mut().find(|file| file.path == part.path) {
                Some(file) => {
                    if part.mode == "deleted file" {
                        file.mode = part.mode;
                    }
                    if file.hunks.len() + part.hunks.len() <= MOST_TEXT {
                        file.hunks += &part.hunks;
                    }
                }
                None if part.path.is_empty() => {}
                None => {
                    if part.hunks.len() > MOST_TEXT {
                        part.hunks.clear();
                    }
                    files.push(part);
                }
            }
        }
    }
    let text = |file: &Edited| {
        let path = &file.path;
        let mut text = format!("diff --git a/{path} b/{path}\n");
        if !file.mode.is_empty() {
            text += &format!("{} mode 100644\n", file.mode);
        }
        if !file.hunks.is_empty() {
            text += &format!("--- a/{path}\n+++ b/{path}\n{}", file.hunks);
        }
        text
    };
    let files = files.iter();
    files
        .map(|file| json!({ "path": file.path, "diff": text(file) }))
        .collect()
}

/// Takes the change of one call apart into its files.
fn parts(diff: &str, name: &str) -> Vec<Edited> {
    let named = || Edited {
        path: name.to_owned(),
        ..Edited::default()
    };
    let mut parts = vec![named()];
    let mut in_hunk = false;
    for line in diff.lines() {
        let Some(part) = parts.last_mut() else { break };
        if line.starts_with("diff --git ") {
            in_hunk = false;
            parts.push(named());
        } else if line.starts_with("@@ ") || in_hunk {
            in_hunk = true;
            part.hunks += line;
            part.hunks.push('\n');
        } else if line.starts_with("new file") {
            part.mode = "new file";
        } else if line.starts_with("deleted file") {
            part.mode = "deleted file";
        } else if let Some(path) = line.strip_prefix("--- ").or(line.strip_prefix("+++ "))
            && path != "/dev/null"
        {
            let path = path.trim_matches('"');
            let side = path.strip_prefix("a/").or(path.strip_prefix("b/"));
            part.path = side.unwrap_or(path).to_owned();
        }
    }
    if parts.len() > 1 {
        // Nothing stood before the first heading.
        parts.remove(0);
    }
    parts
}

/// A path as it is seen from the folder, or in full when it is elsewhere.
fn within(path: &str, cwd: &str) -> String {
    let (path, cwd) = (path.replace('\\', "/"), cwd.replace('\\', "/"));
    let inside = path
        .strip_prefix(cwd.trim_end_matches('/'))
        .and_then(|rest| rest.strip_prefix('/'));
    inside
        .filter(|_| !cwd.is_empty())
        .unwrap_or(&path)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn finds_the_repositories_in_a_folder_without_git() {
        let root = std::env::temp_dir().join(format!("slop-repos-{}", std::process::id()));
        let git = async |folder: &Path, args: &[&str]| {
            std::fs::create_dir_all(folder).unwrap();
            let identity = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
            let args = [&identity, args].concat();
            assert!(
                review::run(folder, None, &args, None, 10_000)
                    .await
                    .unwrap()
                    .ok
            );
        };
        for name in [
            "one",
            "group/two",
            "one/inside",
            "node_modules/three",
            ".four",
        ] {
            git(&root.join(name), &["init", "-q", "-b", "main"]).await;
        }
        std::fs::write(root.join("group/two/a.txt"), "hello\n").unwrap();
        git(&root.join("group/two"), &["add", "."]).await;
        git(&root.join("group/two"), &["commit", "-qm", "first"]).await;
        git(&root.join("group/two"), &["mv", "a.txt", "b.txt"]).await;
        std::fs::create_dir_all(root.join("lost")).unwrap();
        std::fs::write(root.join("lost/.git"), "gitdir: /nowhere/at/all\n").unwrap();
        std::fs::write(root.join("one/new.txt"), "x\ny\n").unwrap();

        let found = all(&root, &json!({ "diffs": true })).await.unwrap();
        let _ = std::fs::remove_dir_all(&root);
        let paths: Vec<_> = found
            .iter()
            .map(|one| one["path"].as_str().unwrap())
            .collect();
        assert_eq!(paths, ["group/two", "lost", "one", "one/inside"]);
        assert_eq!(
            (&found[2]["files"], &found[2]["additions"]),
            (&json!(1), &json!(2))
        );
        assert_eq!(
            (&found[2]["branch"], &found[3]["files"]),
            (&json!("main"), &json!(0))
        );
        assert_eq!(found[1]["problem"], "moved");
        // The paths are those from the folder, also of a file that only has another name.
        assert!(
            found[2]["diff"]
                .as_str()
                .unwrap()
                .contains("+++ b/one/new.txt")
        );
        let renamed = found[0]["diff"].as_str().unwrap();
        assert!(
            renamed.contains("rename from group/two/a.txt\nrename to group/two/b.txt"),
            "{renamed}"
        );
    }

    #[test]
    fn edits_of_one_file_come_together() {
        let change = |name: &str, operation: &str, diff: &str| json!({ "fileName": name, "operation": operation, "diffStr": diff });
        let items = [
            change(
                "/w/a.txt",
                "create",
                "diff --git a//w/a.txt b//w/a.txt\nnew file mode 100644\n--- /dev/null\n+++ /w/a.txt\n@@ -0,0 +1,1 @@\n+one\n",
            ),
            change(
                "/w/a.txt",
                "edit",
                "--- /w/a.txt\n+++ /w/a.txt\n@@ -1,1 +1,1 @@\n-one\n+two\n",
            ),
            change(
                "2 files",
                "edit",
                "diff --git a/b.txt b/b.txt\n--- a/b.txt\n+++ b/b.txt\n@@ -1 +1 @@\n--- old\n+new\ndiff --git a//else/c b//else/c\ndeleted file mode 100644\n--- a//else/c\n+++ /dev/null\n@@ -1,1 +0,0 @@\n-c\n",
            ),
        ];
        let found = edits(&items, "/w");
        let paths: Vec<_> = found
            .iter()
            .map(|one| one["path"].as_str().unwrap())
            .collect();
        assert_eq!(paths, ["a.txt", "b.txt", "/else/c"]);
        assert_eq!(
            found[0]["diff"],
            "diff --git a/a.txt b/a.txt\nnew file mode 100644\n--- a/a.txt\n+++ b/a.txt\n@@ -0,0 +1,1 @@\n+one\n@@ -1,1 +1,1 @@\n-one\n+two\n"
        );
        assert!(found[1]["diff"].as_str().unwrap().contains("\n--- old\n"));
        assert!(
            found[2]["diff"]
                .as_str()
                .unwrap()
                .contains("deleted file mode")
        );
    }
}
